//! Finding and talking to the Pi's USB serial port.

use ambi_core::link::{Decoder, Message, USB_PRODUCT, encode};
use serialport::{SerialPort, SerialPortType};
use std::io::{self, Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

/// Linux's serial gadget (`g_serial` in CDC-ACM mode) uses this USB ID.
/// The product name is checked first; the ID is the fallback for Windows,
/// which often reports its own driver name instead.
const GADGET_VID: u16 = 0x0525;
const GADGET_PID: u16 = 0xA4A7;

const READ_TIMEOUT: Duration = Duration::from_millis(100);
/// Windows: how often the reader checks for bytes from the Pi.
#[cfg(windows)]
const POLL_INTERVAL: Duration = Duration::from_millis(5);

/// A serial port that is (probably) a Pi running ambi-pi.
#[derive(Debug, Clone)]
pub struct Candidate {
    pub path: String,
    #[allow(dead_code)] // shown by --list-ports via all_ports; kept for logs
    pub description: String,
}

/// Serial ports that look like an Ambi-Pi gadget, best match first.
pub fn find_pi_ports() -> Vec<Candidate> {
    let Ok(ports) = serialport::available_ports() else {
        return Vec::new();
    };
    let mut found: Vec<(u8, Candidate)> = ports
        .into_iter()
        .filter_map(|port| {
            let SerialPortType::UsbPort(usb) = &port.port_type else {
                return None;
            };
            let named = usb
                .product
                .as_deref()
                .is_some_and(|p| p.contains(USB_PRODUCT));
            let gadget = usb.vid == GADGET_VID && usb.pid == GADGET_PID;
            if !named && !gadget {
                return None;
            }
            // macOS lists each device twice; the cu.* node opens without
            // waiting for a carrier signal, tty.* would block.
            if cfg!(target_os = "macos") && port.port_name.starts_with("/dev/tty.") {
                return None;
            }
            let rank = if named { 0 } else { 1 };
            let description = usb
                .product
                .clone()
                .unwrap_or_else(|| format!("USB {:04x}:{:04x}", usb.vid, usb.pid));
            Some((
                rank,
                Candidate {
                    path: port.port_name,
                    description,
                },
            ))
        })
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.path.cmp(&b.1.path)));
    found.into_iter().map(|(_, c)| c).collect()
}

/// Every serial port the OS reports, for `--list-ports`.
pub fn all_ports() -> Vec<String> {
    serialport::available_ports()
        .map(|ports| {
            ports
                .into_iter()
                .map(|p| match p.port_type {
                    SerialPortType::UsbPort(usb) => format!(
                        "{}  USB {:04x}:{:04x} {}",
                        p.port_name,
                        usb.vid,
                        usb.pid,
                        usb.product.unwrap_or_default()
                    ),
                    _ => p.port_name,
                })
                .collect()
        })
        .unwrap_or_default()
}

/// What the reader thread hands the send loop.
pub enum Incoming {
    Message(Message),
    Closed(String),
}

/// An open link: write messages here; incoming ones arrive on `incoming`.
pub struct Link {
    writer: Box<dyn SerialPort>,
    pub incoming: mpsc::Receiver<Incoming>,
    stop: Arc<AtomicBool>,
}

impl Link {
    pub fn open(path: &str) -> io::Result<Self> {
        // Baud rate means nothing over USB CDC; any value works.
        let port = serialport::new(path, 115_200)
            .timeout(READ_TIMEOUT)
            .open()
            .map_err(io::Error::from)?;
        let mut reader = port.try_clone().map_err(io::Error::from)?;
        let (tx, incoming) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let reader_stop = Arc::clone(&stop);
        std::thread::Builder::new()
            .name("pi-link-reader".into())
            .spawn(move || {
                let mut decoder = Decoder::new();
                let mut buf = [0u8; 4096];
                while !reader_stop.load(Ordering::Relaxed) {
                    // Windows runs synchronous I/O on one port one call at a
                    // time, so a read left waiting for the (mostly quiet) Pi
                    // would hold up every frame we write for up to
                    // READ_TIMEOUT. Only read once bytes have arrived.
                    #[cfg(windows)]
                    match reader.bytes_to_read() {
                        Ok(0) => {
                            std::thread::sleep(POLL_INTERVAL);
                            continue;
                        }
                        Ok(_) => {}
                        Err(e) => {
                            let _ = tx.send(Incoming::Closed(e.to_string()));
                            return;
                        }
                    }
                    match reader.read(&mut buf) {
                        Ok(0) => {}
                        Ok(n) => {
                            decoder.push(&buf[..n]);
                            while let Some(result) = decoder.next_message() {
                                // Errors are skipped frames; carry on.
                                if let Ok(message) = result
                                    && tx.send(Incoming::Message(message)).is_err()
                                {
                                    return;
                                }
                            }
                        }
                        Err(e)
                            if matches!(
                                e.kind(),
                                io::ErrorKind::TimedOut
                                    | io::ErrorKind::WouldBlock
                                    | io::ErrorKind::Interrupted
                            ) => {}
                        Err(e) => {
                            let _ = tx.send(Incoming::Closed(e.to_string()));
                            return;
                        }
                    }
                }
            })?;
        Ok(Self {
            writer: port,
            incoming,
            stop,
        })
    }

    pub fn send(&mut self, message: &Message) -> io::Result<()> {
        let frame = encode(message).map_err(io::Error::other)?;
        self.writer.write_all(&frame)?;
        // On Windows flush is FlushFileBuffers, which waits until the Pi has
        // taken every byte; the write above already handed them to the driver.
        if cfg!(windows) {
            Ok(())
        } else {
            self.writer.flush()
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
