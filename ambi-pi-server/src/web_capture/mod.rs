//! Inputs: where edge samples come from, and the shared plumbing that hands
//! them to the LED loop.
//!
//! - `camera` (feature "camera"): a USB camera or capture card, sampled here.
//! - [`link`]: the desktop companion over USB, which samples the screen itself.
//!
//! Both feed a [`pipeline::SamplePipeline`] and are driven through a
//! [`CaptureSlot`].

#[cfg(feature = "camera")]
mod camera;
#[cfg(not(feature = "camera"))]
#[path = "no_camera.rs"]
mod camera;
pub mod link;
mod pipeline;
pub mod signal;

pub use camera::{WebCapture, detect_cameras, probe_formats};

use crate::config::{Fingerprint, ProcessorConfig, SignalDetection};
use ambi_core::SampleLayout;
use ambi_core::link::LinkDisplay;
use image::Rgb;
use serde::Serialize;
use signal::{SignalReason, SignalState, SignalStatus};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How often to try reopening an input that failed or is missing.
const REOPEN_INTERVAL: Duration = Duration::from_secs(5);
/// Frames are "stale" after this long without one (or 3 frame intervals at low fps).
const MIN_STALE_AFTER: Duration = Duration::from_millis(1000);

/// Wakes the LED loop as soon as any capture publishes a frame, so a new
/// frame doesn't wait for the next timer tick.
#[derive(Clone, Default)]
pub struct FrameSignal(Arc<(Mutex<u64>, Condvar)>);

impl FrameSignal {
    pub fn notify(&self) {
        let (count, wake) = &*self.0;
        if let Ok(mut count) = count.lock() {
            *count = count.wrapping_add(1);
        }
        wake.notify_all();
    }

    /// Wait until a frame newer than `*seen` is published (returns true and
    /// updates `seen`) or `deadline` passes (returns false).
    pub fn wait_until(&self, seen: &mut u64, deadline: Instant) -> bool {
        let (count, wake) = &*self.0;
        let Ok(mut current) = count.lock() else {
            return false;
        };
        loop {
            if *current != *seen {
                *seen = *current;
                return true;
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            current = match wake.wait_timeout(current, deadline - now) {
                Ok((guard, _)) => guard,
                Err(_) => return false,
            };
        }
    }
}

pub fn stale_after_for_fps(fps: u32) -> Duration {
    let three_frames = Duration::from_millis(3000 / fps.max(1) as u64);
    three_frames.max(MIN_STALE_AFTER)
}

/// One processed frame: the flat Top, Bottom, Left, Right sample row plus the
/// layout that produced it. Keeping them together means mappings always resolve
/// against the right edge ranges, even right after the processor settings change.
#[derive(Debug, Clone)]
pub struct CaptureFrame {
    pub layout: SampleLayout,
    /// After the deadzone step (what LEDs should show).
    pub samples: Vec<Rgb<u8>>,
    /// When the camera delivered this frame.
    pub captured_at: Instant,
}

/// One format a camera offers (or is using).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CaptureFormat {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// e.g. "MJPEG", "YUYV", "NV12".
    pub format: String,
}

struct Shared {
    frame: Option<Arc<CaptureFrame>>,
    /// What the open camera delivers, and everything it offers.
    format: Option<CaptureFormat>,
    formats: Vec<CaptureFormat>,
    status: SignalStatus,
    /// USB link only: the computer's displays, from its last status.
    link_displays: Vec<LinkDisplay>,
    /// Last time the camera delivered any frame, decoded or not.
    heartbeat: Instant,
    camera_open: bool,
}

/// Latest-frame slot plus signal status, shared between the capture thread
/// and readers (device tick, HTTP).
#[derive(Clone)]
pub struct CaptureResults {
    inner: Arc<Mutex<Shared>>,
    stale_after: Duration,
}

impl CaptureResults {
    pub fn new(stale_after: Duration) -> Self {
        let now = Instant::now();
        Self {
            inner: Arc::new(Mutex::new(Shared {
                frame: None,
                format: None,
                formats: Vec::new(),
                status: SignalStatus::live(now),
                link_displays: Vec::new(),
                heartbeat: now,
                camera_open: false,
            })),
            stale_after,
        }
    }

    pub fn latest(&self) -> Option<Arc<CaptureFrame>> {
        self.inner.lock().ok()?.frame.clone()
    }

    /// The format the camera is delivering (`None` until it has opened).
    pub fn active_format(&self) -> Option<CaptureFormat> {
        self.inner.lock().ok()?.format.clone()
    }

    /// Formats the camera offers (empty until it has opened).
    pub fn formats(&self) -> Vec<CaptureFormat> {
        self.inner
            .lock()
            .map(|s| s.formats.clone())
            .unwrap_or_default()
    }

    fn set_formats(&self, active: CaptureFormat, all: Vec<CaptureFormat>) {
        if let Ok(mut shared) = self.inner.lock() {
            shared.format = Some(active);
            shared.formats = all;
        }
    }

    /// USB link only: the displays the computer offers (empty otherwise).
    pub fn link_displays(&self) -> Vec<LinkDisplay> {
        self.inner
            .lock()
            .map(|s| s.link_displays.clone())
            .unwrap_or_default()
    }

    fn set_link_displays(&self, displays: Vec<LinkDisplay>) {
        if let Ok(mut shared) = self.inner.lock() {
            shared.link_displays = displays;
        }
    }

    pub fn camera_open(&self) -> bool {
        self.inner.lock().map(|s| s.camera_open).unwrap_or(false)
    }

    pub fn signal(&self) -> SignalStatus {
        self.signal_at(Instant::now())
    }

    /// The detector's status, overridden by `stale` when the camera has not
    /// delivered a frame for `stale_after` (works even if the capture thread
    /// is stuck inside the camera driver).
    pub fn signal_at(&self, now: Instant) -> SignalStatus {
        let Ok(shared) = self.inner.lock() else {
            return SignalStatus {
                state: SignalState::NoSignal,
                reason: Some(SignalReason::Stale),
                since: now,
            };
        };
        if now.saturating_duration_since(shared.heartbeat) > self.stale_after {
            return SignalStatus {
                state: SignalState::NoSignal,
                reason: Some(SignalReason::Stale),
                since: shared.heartbeat + self.stale_after,
            };
        }
        shared.status
    }

    /// Record that the camera delivered a frame (even one we skip decoding).
    pub fn heartbeat(&self, now: Instant) {
        if let Ok(mut shared) = self.inner.lock() {
            if now.saturating_duration_since(shared.heartbeat) > self.stale_after {
                // Coming back from stale: the detector's state starts now.
                shared.status.since = now;
            }
            shared.heartbeat = now;
        }
    }

    pub fn publish(&self, frame: Arc<CaptureFrame>, status: SignalStatus) {
        if let Ok(mut shared) = self.inner.lock() {
            // Same state: keep the later `since` (e.g. reset by coming back
            // from stale in `heartbeat`).
            let since = if shared.status.state == status.state {
                shared.status.since.max(status.since)
            } else {
                status.since
            };
            shared.frame = Some(frame);
            shared.status = SignalStatus { since, ..status };
        }
    }

    fn set_camera_open(&self, open: bool) {
        if let Ok(mut shared) = self.inner.lock() {
            shared.camera_open = open;
        }
    }
}

/// Ask the capture thread to average ~`frames` raw (pre-deadzone) frames into
/// a fingerprint. The reply carries an unnamed [`Fingerprint`].
pub struct LearnRequest {
    pub frames: u32,
    pub timeout: Duration,
    pub reply: mpsc::Sender<Result<Fingerprint, String>>,
}

pub enum CaptureCommand {
    UpdateProcessor(ProcessorConfig),
    UpdateSignal(SignalDetection),
    LearnFingerprint(LearnRequest),
    Stop,
}

pub struct CaptureSlot {
    pub results: CaptureResults,
    pub commands: mpsc::Sender<CaptureCommand>,
    handle: Option<JoinHandle<()>>,
}

impl CaptureSlot {
    pub fn stop(&mut self) {
        let _ = self.commands.send(CaptureCommand::Stop);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for CaptureSlot {
    fn drop(&mut self) {
        self.stop();
    }
}

/// A camera the OS reports, whether or not a capture uses it.
#[derive(Debug, Clone, serde::Serialize)]
pub struct DetectedCamera {
    pub index: u32,
    pub name: String,
    pub description: String,
}

/// Which detected camera a saved name refers to. OS camera numbers can change
/// when cameras connect or disconnect (especially on macOS), so inputs are
/// opened by name. Several cameras can share a name (identical capture cards,
/// or a card's extra V4L2 nodes): prefer the saved number, else the lowest.
pub fn pick_camera(cameras: &[DetectedCamera], name: &str, saved_index: u32) -> Option<u32> {
    let mut matches = cameras.iter().filter(|c| c.name == name);
    let first = matches.next()?;
    if first.index == saved_index {
        return Some(first.index);
    }
    Some(
        matches
            .find(|c| c.index == saved_index)
            .map_or(first.index, |c| c.index),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readers_see_stale_without_new_frames() {
        let results = CaptureResults::new(Duration::from_millis(1000));
        let t0 = Instant::now();
        results.heartbeat(t0);
        assert!(results.signal_at(t0 + Duration::from_millis(900)).is_live());
        let s = results.signal_at(t0 + Duration::from_millis(1500));
        assert_eq!(s.reason, Some(SignalReason::Stale));
        assert_eq!(s.since, t0 + Duration::from_millis(1000));
        // Frames resume.
        results.heartbeat(t0 + Duration::from_millis(2000));
        let s = results.signal_at(t0 + Duration::from_millis(2010));
        assert!(s.is_live());
        assert_eq!(s.since, t0 + Duration::from_millis(2000));
    }

    #[test]
    fn stale_threshold_grows_for_low_fps() {
        assert_eq!(stale_after_for_fps(30), Duration::from_millis(1000));
        assert_eq!(stale_after_for_fps(1), Duration::from_millis(3000));
        assert_eq!(stale_after_for_fps(0), Duration::from_millis(3000));
    }

    #[test]
    fn frame_signal_wakes_a_waiter_and_times_out_otherwise() {
        let signal = FrameSignal::default();
        let mut seen = 0;
        let start = Instant::now();
        assert!(!signal.wait_until(&mut seen, start + Duration::from_millis(20)));
        assert!(start.elapsed() >= Duration::from_millis(20));

        let notifier = signal.clone();
        let handle = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(10));
            notifier.notify();
        });
        let start = Instant::now();
        assert!(signal.wait_until(&mut seen, start + Duration::from_secs(5)));
        assert!(start.elapsed() < Duration::from_secs(1));
        handle.join().unwrap();
        // Already seen: waits for the next one.
        assert!(!signal.wait_until(&mut seen, Instant::now() + Duration::from_millis(5)));
    }

    fn cam(index: u32, name: &str) -> DetectedCamera {
        DetectedCamera {
            index,
            name: name.into(),
            description: String::new(),
        }
    }

    #[test]
    fn picks_camera_by_name_when_numbers_shift() {
        // Saved as camera 0, but the OS now lists it second.
        let cameras = [cam(0, "iPhone Camera"), cam(1, "USB Capture HDMI")];
        assert_eq!(pick_camera(&cameras, "USB Capture HDMI", 0), Some(1));
        assert_eq!(pick_camera(&cameras, "Unplugged Card", 0), None);
    }

    #[test]
    fn same_named_cameras_prefer_the_saved_number_then_the_lowest() {
        let cameras = [
            cam(0, "USB Capture"),
            cam(2, "USB Capture"),
            cam(3, "USB Capture"),
        ];
        assert_eq!(pick_camera(&cameras, "USB Capture", 2), Some(2));
        assert_eq!(pick_camera(&cameras, "USB Capture", 0), Some(0));
        assert_eq!(pick_camera(&cameras, "USB Capture", 7), Some(0));
    }
}
