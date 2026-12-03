//! The USB link input: samples come from the desktop companion (ambi-desk)
//! over the Pi's USB serial gadget (`/dev/ttyGS0`), using the protocol in
//! [`ambi_core::link`].
//!
//! The Pi stays in charge of settings: on connect, and whenever the
//! processor settings change, it sends a [`LinkConfig`]; the companion
//! captures the screen at `resolution`, samples it and answers with raw edge
//! [`Samples`]. Those go through the same [`SamplePipeline`] as a camera's,
//! so no-signal detection, fingerprints and the deadzone behave the same.
//! If the companion stops sending, the input goes stale like an unplugged
//! camera and the strip's no-video action takes over.

use super::pipeline::SamplePipeline;
use super::{
    CaptureCommand, CaptureFormat, CaptureResults, CaptureSlot, FrameSignal, REOPEN_INTERVAL,
    stale_after_for_fps,
};
use crate::config::{CaptureResolution, ProcessorConfig, SignalDetection};
use ambi_core::FrameProcessor;
use ambi_core::link::{Decoder, DeskStatus, Hello, LinkConfig, Message, PROTOCOL_VERSION, Samples};
use image::Rgb;
use std::io::{self, Read, Write};
use std::sync::mpsc::{self, RecvTimeoutError, TryRecvError};
use std::time::{Duration, Instant};

/// How long a read waits for bytes before the loop checks for commands.
const READ_TIMEOUT: Duration = Duration::from_millis(20);
/// While no samples arrive, re-send hello and config this often, so a
/// companion started after the Pi (or one that missed them) gets settings.
const RESEND_INTERVAL: Duration = Duration::from_secs(2);

/// What the link reads and writes: the serial port, or a fake in tests.
pub trait LinkPort: Read + Write + Send {}
impl<T: Read + Write + Send + ?Sized> LinkPort for T {}

type Opener = Box<dyn FnMut() -> io::Result<Box<dyn LinkPort>> + Send>;

/// Everything a USB link input needs from its [`CaptureConfig`](crate::config::CaptureConfig).
pub struct LinkSettings {
    pub id: String,
    /// Serial device, e.g. `/dev/ttyGS0`.
    pub port: String,
    /// Display id to ask the companion for; `None` = its main display.
    pub display: Option<String>,
    pub fps: u32,
    pub resolution: Option<CaptureResolution>,
    pub processor: ProcessorConfig,
    pub detection: SignalDetection,
}

/// Spawn the link thread on the serial port. If the port can't be opened,
/// returns the error, unless `keep_retrying` is set, in which case the
/// thread starts anyway and retries every few seconds.
pub fn start(
    settings: LinkSettings,
    keep_retrying: bool,
    frames: FrameSignal,
) -> Result<CaptureSlot, String> {
    let path = settings.port.clone();
    let opener: Opener = Box::new(move || open_serial(&path));
    start_with(settings, opener, keep_retrying, frames)
}

fn open_serial(path: &str) -> io::Result<Box<dyn LinkPort>> {
    // Baud rate means nothing to a USB gadget; the port just needs a value.
    let port = serialport::new(path, 115_200)
        .timeout(READ_TIMEOUT)
        .open()
        .map_err(io::Error::from)?;
    Ok(Box::new(port))
}

fn start_with(
    settings: LinkSettings,
    mut opener: Opener,
    keep_retrying: bool,
    frames: FrameSignal,
) -> Result<CaptureSlot, String> {
    let (init_tx, init_rx) = mpsc::sync_channel(1);
    let (cmd_tx, cmd_rx) = mpsc::channel();
    let results = CaptureResults::new(stale_after_for_fps(settings.fps));
    let thread_results = results.clone();
    let thread_name = format!("usb-link-{}", settings.id);

    let handle = std::thread::Builder::new()
        .name(thread_name)
        .spawn(move || {
            let mut link = UsbLink::new(settings, thread_results, frames);
            match link.open(&mut opener) {
                Ok(()) => {
                    let _ = init_tx.send(Ok(()));
                }
                Err(e) if keep_retrying => {
                    eprintln!("{e}; retrying every {}s", REOPEN_INTERVAL.as_secs());
                    let _ = init_tx.send(Ok(()));
                }
                Err(e) => {
                    let _ = init_tx.send(Err(e));
                    return;
                }
            }
            link.run(&mut opener, cmd_rx);
        })
        .expect("failed to spawn usb-link thread");

    init_rx
        .recv()
        .map_err(|_| "USB link thread exited before init".to_string())??;
    Ok(CaptureSlot {
        results,
        commands: cmd_tx,
        handle: Some(handle),
    })
}

struct UsbLink {
    name: String,
    port_path: String,
    port: Option<Box<dyn LinkPort>>,
    decoder: Decoder,
    pipeline: SamplePipeline,
    results: CaptureResults,
    /// What we last told the companion; `seq` changes with the settings.
    config: LinkConfig,
    peer: Option<Hello>,
    last_samples: Option<Instant>,
    last_sent: Option<Instant>,
    last_status: Option<DeskStatus>,
    /// Log a wrong sample count once per config, not once per frame.
    logged_bad_count: bool,
    logged_write_error: bool,
}

impl UsbLink {
    fn new(settings: LinkSettings, results: CaptureResults, frames: FrameSignal) -> Self {
        let processor = FrameProcessor::from_config(&settings.processor);
        Self {
            name: settings.id,
            port_path: settings.port,
            port: None,
            decoder: Decoder::new(),
            pipeline: SamplePipeline::new(processor, settings.detection, results.clone(), frames),
            results,
            config: LinkConfig {
                seq: 0,
                fps: settings.fps,
                resolution: settings.resolution,
                processor: settings.processor,
                display: settings.display,
            },
            peer: None,
            last_samples: None,
            last_sent: None,
            last_status: None,
            logged_bad_count: false,
            logged_write_error: false,
        }
    }

    fn open(&mut self, opener: &mut Opener) -> Result<(), String> {
        let port = opener().map_err(|e| {
            format!(
                "capture '{}': could not open USB link {} ({e}); is USB gadget mode set up? \
                 (scripts/setup-usb-gadget.sh)",
                self.name, self.port_path
            )
        })?;
        println!("capture '{}': USB link open on {}", self.name, self.port_path);
        self.port = Some(port);
        self.decoder.clear();
        self.logged_write_error = false;
        self.results.set_camera_open(true);
        self.say_hello(Instant::now());
        Ok(())
    }

    fn close(&mut self, reason: &str) {
        if self.port.take().is_some() {
            eprintln!(
                "capture '{}': USB link {} closed ({reason}); retrying every {}s",
                self.name,
                self.port_path,
                REOPEN_INTERVAL.as_secs()
            );
        }
        self.peer = None;
        self.results.set_camera_open(false);
        self.pipeline.abort_learn("USB link closed while learning");
    }

    fn send(&mut self, message: &Message) {
        let Some(port) = self.port.as_mut() else {
            return;
        };
        let frame = match ambi_core::link::encode(message) {
            Ok(frame) => frame,
            Err(e) => {
                eprintln!("capture '{}': can't send to companion: {e}", self.name);
                return;
            }
        };
        // With no computer attached the gadget can't take bytes and writes
        // time out. That isn't fatal: reads decide whether the port is gone.
        if let Err(e) = port.write_all(&frame).and_then(|()| port.flush()) {
            if !self.logged_write_error {
                eprintln!(
                    "capture '{}': USB link write failed ({e}); is the computer connected?",
                    self.name
                );
                self.logged_write_error = true;
            }
        } else {
            self.logged_write_error = false;
        }
    }

    fn say_hello(&mut self, now: Instant) {
        self.send(&Message::Hello(Hello::new(
            "ambi-pi",
            env!("CARGO_PKG_VERSION"),
        )));
        self.send(&Message::Config(self.config.clone()));
        self.last_sent = Some(now);
    }

    fn handle(&mut self, command: CaptureCommand) -> bool {
        if let CaptureCommand::UpdateProcessor(processor) = &command {
            self.config.processor = processor.clone();
            self.config.seq = self.config.seq.wrapping_add(1);
            self.logged_bad_count = false;
            self.send(&Message::Config(self.config.clone()));
            self.last_sent = Some(Instant::now());
        }
        let open = self.port.is_some();
        self.pipeline.handle(command, open)
    }

    /// Read what's waiting (up to [`READ_TIMEOUT`]) and act on each message.
    fn poll(&mut self) {
        let Some(port) = self.port.as_mut() else {
            return;
        };
        let mut buf = [0u8; 4096];
        match port.read(&mut buf) {
            Ok(n) => self.decoder.push(&buf[..n]),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) => {}
            Err(e) => {
                self.close(&e.to_string());
                return;
            }
        }
        let now = Instant::now();
        while let Some(result) = self.decoder.next_message() {
            // An Err is a skipped frame (garbage on the line, a reconnect
            // mid-frame): decoding carries on from the next good one.
            if let Ok(message) = result {
                self.on_message(message, now);
            }
        }
        let quiet = self
            .last_samples
            .is_none_or(|at| now.saturating_duration_since(at) >= RESEND_INTERVAL);
        let due = self
            .last_sent
            .is_none_or(|at| now.saturating_duration_since(at) >= RESEND_INTERVAL);
        if quiet && due {
            self.say_hello(now);
        }
    }

    fn on_message(&mut self, message: Message, now: Instant) {
        match message {
            Message::Hello(hello) => {
                if hello.protocol != PROTOCOL_VERSION {
                    eprintln!(
                        "capture '{}': {} {} speaks link protocol {}, we speak {}; update one of them",
                        self.name, hello.app, hello.version, hello.protocol, PROTOCOL_VERSION
                    );
                } else if self.peer.as_ref() != Some(&hello) {
                    println!(
                        "capture '{}': {} {} connected over USB",
                        self.name, hello.app, hello.version
                    );
                }
                self.peer = Some(hello);
                // A (re)started companion needs the settings.
                self.say_hello(now);
            }
            Message::Samples(samples) => self.on_samples(samples, now),
            Message::Status(status) => self.on_status(status),
            // Only the Pi sends config.
            Message::Config(_) => {}
        }
    }

    fn on_samples(&mut self, samples: Samples, now: Instant) {
        if samples.config_seq != self.config.seq {
            return; // made with settings we've since changed
        }
        let layout = self.pipeline.layout();
        if samples.samples.len() != layout.len() {
            if !self.logged_bad_count {
                eprintln!(
                    "capture '{}': companion sent {} samples, expected {}",
                    self.name,
                    samples.samples.len(),
                    layout.len()
                );
                self.logged_bad_count = true;
            }
            return;
        }
        self.last_samples = Some(now);
        self.results.heartbeat(now);
        let samples = samples.samples.into_iter().map(Rgb).collect();
        self.pipeline.ingest(samples, layout, now);
    }

    fn on_status(&mut self, status: DeskStatus) {
        if self.last_status.as_ref() == Some(&status) {
            return;
        }
        match &status.error {
            Some(error) => eprintln!("capture '{}': companion: {error}", self.name),
            None => println!(
                "capture '{}': companion capturing {} at {}x{} @ {} fps",
                self.name, status.display, status.width, status.height, status.fps
            ),
        }
        let format = CaptureFormat {
            width: status.width,
            height: status.height,
            fps: status.fps,
            format: format!("Screen: {}", status.display),
        };
        self.results.set_formats(format.clone(), vec![format]);
        self.results.set_link_displays(status.displays.clone());
        self.last_status = Some(status);
    }

    /// Link loop: like the camera's, it never gives up on the port; while
    /// it's closed it waits on the command channel and retries every
    /// [`REOPEN_INTERVAL`].
    fn run(&mut self, opener: &mut Opener, commands: mpsc::Receiver<CaptureCommand>) {
        let mut next_reopen = Instant::now() + REOPEN_INTERVAL;
        loop {
            loop {
                match commands.try_recv() {
                    Ok(command) => {
                        if self.handle(command) {
                            return;
                        }
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return,
                }
            }
            self.pipeline.check_learn_deadline(Instant::now());

            if self.port.is_none() {
                let wait = next_reopen.saturating_duration_since(Instant::now());
                if !wait.is_zero() {
                    match commands.recv_timeout(wait) {
                        Ok(command) => {
                            if self.handle(command) {
                                return;
                            }
                            continue;
                        }
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
                next_reopen = Instant::now() + REOPEN_INTERVAL;
                let _ = self.open(opener);
                continue;
            }

            self.poll();
            if self.port.is_none() {
                next_reopen = Instant::now() + REOPEN_INTERVAL;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ambi_core::link::encode;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    /// One end of an in-memory serial line: reads what the test pushes,
    /// records what the link writes.
    #[derive(Clone, Default)]
    struct FakePort {
        incoming: Arc<Mutex<VecDeque<u8>>>,
        outgoing: Arc<Mutex<Vec<u8>>>,
    }

    impl Read for FakePort {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let mut incoming = self.incoming.lock().unwrap();
            if incoming.is_empty() {
                drop(incoming);
                std::thread::sleep(Duration::from_millis(2));
                return Err(io::ErrorKind::TimedOut.into());
            }
            let n = buf.len().min(incoming.len());
            for (slot, byte) in buf.iter_mut().zip(incoming.drain(..n)) {
                *slot = byte;
            }
            Ok(n)
        }
    }

    impl Write for FakePort {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.outgoing.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl FakePort {
        fn push(&self, message: Message) {
            self.incoming
                .lock()
                .unwrap()
                .extend(encode(&message).unwrap());
        }

        /// Everything the link has sent so far, decoded.
        fn sent(&self) -> Vec<Message> {
            let mut decoder = Decoder::new();
            decoder.push(&self.outgoing.lock().unwrap());
            std::iter::from_fn(|| decoder.next_message())
                .map(Result::unwrap)
                .collect()
        }
    }

    fn settings() -> LinkSettings {
        let mut processor = ProcessorConfig::default_tv();
        processor.iterations = ambi_core::Xy { x: 3, y: 2 }; // 10 samples
        processor.deadzone.threshold = 0; // keep colours as sent
        LinkSettings {
            id: "desk".into(),
            port: "fake".into(),
            display: Some("2".into()),
            fps: 60,
            resolution: Some(CaptureResolution {
                width: 320,
                height: 180,
            }),
            processor,
            detection: SignalDetection {
                detect_black: false,
                builtin_color_bars: false,
                ..SignalDetection::default()
            },
        }
    }

    fn start_fake() -> (CaptureSlot, FakePort) {
        let port = FakePort::default();
        let handed_out = port.clone();
        let opener: Opener = Box::new(move || Ok(Box::new(handed_out.clone())));
        let slot = start_with(settings(), opener, false, FrameSignal::default()).unwrap();
        (slot, port)
    }

    fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(2);
        while !done() {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn samples(seq: u32, colour: [u8; 3], n: usize) -> Message {
        Message::Samples(Samples {
            config_seq: seq,
            frame_seq: 0,
            samples: vec![colour; n],
        })
    }

    fn latest_colour(slot: &CaptureSlot) -> Option<[u8; 3]> {
        slot.results.latest().map(|frame| frame.samples[0].0)
    }

    #[test]
    fn greets_with_hello_and_config_on_open() {
        let (slot, port) = start_fake();
        wait_for("hello and config", || port.sent().len() >= 2);
        let sent = port.sent();
        assert!(matches!(&sent[0], Message::Hello(h) if h.app == "ambi-pi"));
        let Message::Config(config) = &sent[1] else {
            panic!("expected config, got {:?}", sent[1]);
        };
        assert_eq!(config.seq, 0);
        assert_eq!(config.fps, 60);
        assert_eq!(config.resolution.map(|r| r.width), Some(320));
        assert_eq!(config.display.as_deref(), Some("2"));
        assert!(slot.results.camera_open());
    }

    #[test]
    fn samples_for_the_current_config_are_published() {
        let (slot, port) = start_fake();
        port.push(samples(0, [200, 10, 10], 10));
        wait_for("a published frame", || latest_colour(&slot).is_some());
        assert_eq!(latest_colour(&slot), Some([200, 10, 10]));
        assert_eq!(slot.results.latest().unwrap().samples.len(), 10);
    }

    #[test]
    fn stale_or_misshapen_samples_are_dropped() {
        let (slot, port) = start_fake();
        port.push(samples(0, [200, 10, 10], 10));
        wait_for("first frame", || latest_colour(&slot).is_some());

        slot.commands
            .send(CaptureCommand::UpdateProcessor(settings().processor))
            .unwrap();
        wait_for("config seq 1", || {
            port.sent()
                .iter()
                .any(|m| matches!(m, Message::Config(c) if c.seq == 1))
        });
        port.push(samples(0, [10, 200, 10], 10)); // old settings
        port.push(samples(1, [10, 10, 200], 4)); // wrong count
        port.push(samples(1, [90, 90, 90], 10)); // good
        wait_for("the good frame", || latest_colour(&slot) == Some([90, 90, 90]));
    }

    #[test]
    fn companion_status_shows_as_the_active_format() {
        let (slot, port) = start_fake();
        let studio = ambi_core::link::LinkDisplay {
            id: "2".into(),
            name: "Studio Display".into(),
            width: 5120,
            height: 2880,
            primary: false,
        };
        port.push(Message::Status(DeskStatus {
            display: "Studio Display".into(),
            display_id: "2".into(),
            displays: vec![studio.clone()],
            width: 320,
            height: 180,
            fps: 60,
            error: None,
        }));
        wait_for("status", || slot.results.active_format().is_some());
        let format = slot.results.active_format().unwrap();
        assert_eq!((format.width, format.height), (320, 180));
        assert_eq!(format.format, "Screen: Studio Display");
        assert_eq!(slot.results.link_displays(), vec![studio]);
    }

    #[test]
    fn a_companion_hello_gets_the_settings_again() {
        let (_slot, port) = start_fake();
        wait_for("greeting", || port.sent().len() >= 2);
        port.push(Message::Hello(Hello::new("ambi-desk", "0.1.0")));
        wait_for("second config", || {
            port.sent()
                .iter()
                .filter(|m| matches!(m, Message::Config(_)))
                .count()
                >= 2
        });
    }

    #[test]
    fn unopenable_port_fails_unless_retrying() {
        let opener = || -> Opener {
            Box::new(|| Err(io::Error::new(io::ErrorKind::NotFound, "no such device")))
        };
        let err = start_with(settings(), opener(), false, FrameSignal::default())
            .err()
            .expect("should fail");
        assert!(err.contains("USB gadget"), "{err}");
        let slot = start_with(settings(), opener(), true, FrameSignal::default()).unwrap();
        assert!(!slot.results.camera_open());
    }
}
