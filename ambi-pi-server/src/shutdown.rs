//! Process-wide "please stop" flag, set by SIGTERM/SIGINT (see
//! `http::serve`) or by the updater. The main loop checks it, shuts the LED
//! outputs down cleanly (rpi_ws281x must be finalised, not just killed) and
//! then either exits or re-executes the binary.

use std::sync::atomic::{AtomicU8, Ordering};

const RUNNING: u8 = 0;
const EXIT: u8 = 1;
const RESTART: u8 = 2;

static STATE: AtomicU8 = AtomicU8::new(RUNNING);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shutdown {
    /// Stop the process (systemd stop, Ctrl-C).
    Exit,
    /// Stop, then start the binary at the install path again (after an
    /// update or rollback swapped it).
    Restart,
}

/// Ask the process to exit. Doesn't override a pending restart.
pub fn request_exit() {
    let _ = STATE.compare_exchange(RUNNING, EXIT, Ordering::SeqCst, Ordering::SeqCst);
}

pub fn request_restart() {
    STATE.store(RESTART, Ordering::SeqCst);
}

pub fn requested() -> Option<Shutdown> {
    match STATE.load(Ordering::SeqCst) {
        EXIT => Some(Shutdown::Exit),
        RESTART => Some(Shutdown::Restart),
        _ => None,
    }
}
