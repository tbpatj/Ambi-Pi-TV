use ambi_pi_backend::app::load_state;
use ambi_pi_backend::config::config_path;
use ambi_pi_backend::shutdown::{self, Shutdown};
use ambi_pi_backend::{http, update};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A freshly installed update counts as good once it has run this long; see
/// [`update::mark_healthy`].
const HEALTHY_AFTER: Duration = Duration::from_secs(60);

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Used by the updater to check a downloaded binary runs on this device
    // before installing it, so it must not touch any state.
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("{}", update::version_line());
        return Ok(());
    }

    println!("{}", update::version_line());
    if update::on_startup() == update::Startup::Reexec {
        // A failed update was rolled back; start the restored binary.
        return Err(update::reexec().into());
    }

    let path = config_path();
    let state = Arc::new(load_state(&path)?);
    let http_state = state.clone();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        runtime.block_on(http::serve(http_state));
    });

    // Starts captures when something needs them and stops idle ones. Its
    // own thread, since opening a camera can take seconds.
    let capture_state = state.clone();
    std::thread::Builder::new()
        .name("capture-reconciler".into())
        .spawn(move || {
            loop {
                if let Err(err) = capture_state.reconcile_captures() {
                    eprintln!("capture reconcile failed: {err}");
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        })?;

    let started = Instant::now();
    let mut marked_healthy = false;
    // Exactly 60 Hz, on a fixed schedule: each tick is due one interval
    // after the previous one was due (not after it finished), so late ticks
    // don't make the loop drift.
    let frame_time = Duration::from_nanos(1_000_000_000 / 60);
    let mut next_tick = Instant::now();
    // Frames published by the captures, as last seen by this loop.
    let mut frames_seen = 0;
    let reason = loop {
        if let Some(reason) = shutdown::requested() {
            break reason;
        }
        state.tick()?;
        if !marked_healthy && started.elapsed() >= HEALTHY_AFTER {
            update::mark_healthy();
            marked_healthy = true;
        }
        // A tick woken early by a camera frame leaves the schedule alone.
        let now = Instant::now();
        if now >= next_tick {
            next_tick += frame_time;
            if next_tick <= now {
                // Fell more than a tick behind: restart from now instead of
                // running a burst of catch-up ticks.
                next_tick = now + frame_time;
            }
        }
        // Sleep until the next timer tick (animations, fades), but wake as
        // soon as a capture has a new frame so the LEDs show it right away.
        state.wait_for_frame(&mut frames_seen, next_tick);
    };

    state.shutdown();
    match reason {
        Shutdown::Exit => {
            println!("stopped");
            Ok(())
        }
        // Same PID, so this works under systemd and when run by hand.
        Shutdown::Restart => Err(update::reexec().into()),
    }
}
