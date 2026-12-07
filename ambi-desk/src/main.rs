//! ambi-desk: the desktop companion for ambi-pi.
//!
//! Plug the Pi (set up with scripts/setup-usb-gadget.sh, input set to "USB
//! link") into this computer and run `ambi-desk`. It finds the Pi's serial
//! port, waits for the Pi's settings, captures the screen at the resolution
//! the Pi asks for (scaled on the GPU), samples the edges with the same code
//! the Pi would use on a camera, and sends the colours back every frame.
//! Unplugging and replugging the Pi just reconnects.

mod capture;
mod port;

use ambi_core::link::{DeskStatus, Hello, LinkConfig, Message, PROTOCOL_VERSION, Samples};
use ambi_core::{BufferReader, FrameProcessor};
use capture::Capturer;
use port::{Incoming, Link};
use std::process::ExitCode;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// How often to look for the Pi while it isn't connected.
const SEARCH_INTERVAL: Duration = Duration::from_secs(2);
/// Re-send hello this often until the Pi sends its settings.
const HELLO_INTERVAL: Duration = Duration::from_secs(2);
/// After capture fails to start (no permission, display unplugged), retry
/// this often.
const CAPTURE_RETRY: Duration = Duration::from_secs(5);

const USAGE: &str = "\
usage: ambi-desk [options]

  --port PATH        serial port of the Pi (default: find it automatically)
  --display N        display to capture, from --list-displays (default: main)
  --list-displays    list displays and exit
  --list-ports       list serial ports and exit
  -h, --help         show this help";

#[derive(Default)]
struct Args {
    port: Option<String>,
    display: Option<usize>,
    list_displays: bool,
    list_ports: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args::default();
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--port" => args.port = Some(it.next().ok_or("--port needs a path")?),
            "--display" => {
                let n = it.next().ok_or("--display needs a number")?;
                args.display = Some(n.parse().map_err(|_| format!("bad display number: {n}"))?);
            }
            "--list-displays" => args.list_displays = true,
            "--list-ports" => args.list_ports = true,
            "-h" | "--help" => return Err(String::new()),
            other => return Err(format!("unknown option: {other}")),
        }
    }
    Ok(args)
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(args) => args,
        Err(e) => {
            if !e.is_empty() {
                eprintln!("{e}\n");
            }
            eprintln!("{USAGE}");
            return if e.is_empty() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            };
        }
    };

    if args.list_ports {
        let ports = port::all_ports();
        if ports.is_empty() {
            println!("no serial ports");
        }
        for p in ports {
            println!("{p}");
        }
        return ExitCode::SUCCESS;
    }
    if args.list_displays {
        return match capture::list_displays() {
            Ok(displays) => {
                for d in displays {
                    let main = if d.primary { "  (main)" } else { "" };
                    println!("{}: {}{main}", d.index, d.name);
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        };
    }

    // Windows wakes sleeping threads on a ~15.6 ms tick by default, which
    // turns the 16.7 ms frame wait into 31 ms (30 fps, uneven). Ask for 1 ms
    // for as long as we run.
    #[cfg(windows)]
    unsafe {
        windows::Win32::Media::timeBeginPeriod(1);
    }

    println!("ambi-desk {VERSION}: looking for an Ambi-Pi on USB...");
    let mut last_problem = String::new();
    loop {
        let path = args.port.clone().or_else(|| {
            port::find_pi_ports()
                .into_iter()
                .next()
                .map(|candidate| candidate.path)
        });
        let problem = match path {
            None => "no Ambi-Pi found on USB yet (is it plugged into its data port?)".to_string(),
            Some(path) => match Link::open(&path) {
                // Ports are opened exclusively, so "busy" almost always
                // means another ambi-desk (or a serial monitor) has it.
                Err(e) if e.to_string().to_lowercase().contains("busy") => format!(
                    "can't open {path}: another program is using it (is ambi-desk \
                     already running in another window?)"
                ),
                Err(e) => format!("can't open {path}: {e}"),
                Ok(link) => {
                    println!("connected to {path}");
                    last_problem.clear();
                    let reason = run_session(link, &args);
                    format!("disconnected from {path}: {reason}")
                }
            },
        };
        // Say each problem once, not every couple of seconds.
        if problem != last_problem {
            eprintln!("{problem}");
            last_problem = problem;
        }
        std::thread::sleep(SEARCH_INTERVAL);
    }
}

/// Everything for one connection. Returns why it ended.
struct Session<'a> {
    link: Link,
    args: &'a Args,
    config: Option<LinkConfig>,
    processor: Option<FrameProcessor>,
    capturer: Option<Capturer>,
    capture_retry_at: Instant,
    frame_seq: u32,
}

fn run_session(link: Link, args: &Args) -> String {
    let mut session = Session {
        link,
        args,
        config: None,
        processor: None,
        capturer: None,
        capture_retry_at: Instant::now(),
        frame_seq: 0,
    };
    match session.run() {
        Ok(()) => "stopped".into(),
        Err(reason) => reason,
    }
}

impl Session<'_> {
    fn send(&mut self, message: &Message) -> Result<(), String> {
        self.link
            .send(message)
            .map_err(|e| format!("write failed ({e})"))
    }

    fn hello(&mut self) -> Result<(), String> {
        self.send(&Message::Hello(Hello::new("ambi-desk", VERSION)))
    }

    fn run(&mut self) -> Result<(), String> {
        self.hello()?;
        let mut last_hello = Instant::now();
        let mut next_frame = Instant::now();
        loop {
            // Wait for the Pi until the next frame is due.
            let wait = next_frame.saturating_duration_since(Instant::now());
            match self.link.incoming.recv_timeout(wait) {
                Ok(Incoming::Message(message)) => self.on_message(message)?,
                Ok(Incoming::Closed(reason)) => return Err(reason),
                Err(RecvTimeoutError::Disconnected) => return Err("reader stopped".into()),
                Err(RecvTimeoutError::Timeout) => {}
            }
            let now = Instant::now();
            let Some(fps) = self.config.as_ref().map(|c| c.fps.clamp(1, 240)) else {
                if now.duration_since(last_hello) >= HELLO_INTERVAL {
                    self.hello()?;
                    last_hello = now;
                }
                next_frame = now + Duration::from_millis(50);
                continue;
            };
            if now < next_frame {
                continue;
            }
            let interval = Duration::from_secs_f64(1.0 / fps as f64);
            next_frame += interval;
            if next_frame < now {
                next_frame = now + interval; // fell behind; don't burst
            }
            self.ensure_capturer(now)?;
            self.send_frame()?;
        }
    }

    fn on_message(&mut self, message: Message) -> Result<(), String> {
        match message {
            Message::Config(config) => {
                let restart = self.config.as_ref().is_none_or(|old| {
                    old.resolution != config.resolution
                        || old.fps != config.fps
                        || old.display != config.display
                });
                match self.processor.as_mut() {
                    Some(processor) => processor.apply_config(&config.processor),
                    None => self.processor = Some(FrameProcessor::from_config(&config.processor)),
                }
                if restart {
                    self.capturer = None;
                    self.capture_retry_at = Instant::now();
                }
                self.config = Some(config);
            }
            Message::Hello(hello) if hello.protocol != PROTOCOL_VERSION => {
                return Err(format!(
                    "the Pi runs {} {} (link protocol {}), this is ambi-desk {VERSION} \
                     (protocol {PROTOCOL_VERSION}); update the older one",
                    hello.app, hello.version, hello.protocol
                ));
            }
            // The Pi follows its hello with its settings; nothing to do.
            Message::Hello(_) | Message::Samples(_) | Message::Status(_) => {}
        }
        Ok(())
    }

    /// Start capturing if we aren't (and it's time to try again).
    fn ensure_capturer(&mut self, now: Instant) -> Result<(), String> {
        if self.capturer.is_some() || now < self.capture_retry_at {
            return Ok(());
        }
        let Some(config) = self.config.clone() else {
            return Ok(());
        };
        let size = config.resolution.map(|r| (r.width, r.height));
        // Listing can fail (no Screen Recording permission); the start below
        // then fails too and reports why.
        let displays = capture::list_displays().unwrap_or_default();
        // --display on the command line wins over the Pi's choice.
        let display = self.args.display.or_else(|| {
            let wanted = config.display.as_deref()?;
            let found = displays.iter().find(|d| d.id == wanted).map(|d| d.index);
            if found.is_none() {
                eprintln!("display {wanted} isn't connected; using the main display");
            }
            found
        });
        let displays = displays.iter().map(|d| d.to_link()).collect();
        let status = match Capturer::start(display, size, config.fps) {
            Ok(capturer) => {
                let (width, height) =
                    size.unwrap_or((capturer.display.width, capturer.display.height));
                println!(
                    "capturing {} at {width}x{height}, {} fps",
                    capturer.display.name, config.fps
                );
                let status = DeskStatus {
                    display: capturer.display.name.clone(),
                    display_id: capturer.display.id.clone(),
                    displays,
                    width,
                    height,
                    fps: config.fps,
                    error: None,
                };
                self.capturer = Some(capturer);
                status
            }
            Err(error) => {
                eprintln!("{error}");
                self.capture_retry_at = now + CAPTURE_RETRY;
                DeskStatus {
                    display: String::new(),
                    display_id: String::new(),
                    displays,
                    width: 0,
                    height: 0,
                    fps: 0,
                    error: Some(error),
                }
            }
        };
        self.send(&Message::Status(status))
    }

    fn send_frame(&mut self) -> Result<(), String> {
        let (Some(capturer), Some(processor), Some(config)) =
            (&self.capturer, &self.processor, &self.config)
        else {
            return Ok(());
        };
        // Until the first frame arrives there's nothing to send. After that,
        // an unchanged screen re-sends the last frame, which also tells the
        // Pi we're still here.
        let Some(frame) = capturer.latest() else {
            return Ok(());
        };
        let reader = BufferReader::new(&frame.rgb, frame.width, frame.height);
        let samples = processor
            .edge_samples(&reader)
            .into_iter()
            .map(|px| px.0)
            .collect();
        let message = Message::Samples(Samples {
            config_seq: config.seq,
            frame_seq: self.frame_seq,
            samples,
        });
        self.frame_seq = self.frame_seq.wrapping_add(1);
        self.send(&message)
    }
}
