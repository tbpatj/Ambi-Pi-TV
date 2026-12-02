use ambi_pi_backend::app::load_state;
use ambi_pi_backend::config::config_path;
use ambi_pi_backend::http;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn main() -> Result<(), Box<dyn std::error::Error>> {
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

    let frame_time = Duration::from_millis(16);
    loop {
        let start = Instant::now();
        state.tick()?;
        let elapsed = start.elapsed();
        if elapsed < frame_time {
            std::thread::sleep(frame_time - elapsed);
        }
    }
}
