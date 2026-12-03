pub mod signal;

use crate::config::{
    CapturePixelFormat, CaptureResolution, EdgeType, Fingerprint, ProcessorConfig, SignalDetection,
};
use crate::frame_processing::{FrameProcessor, SampleLayout};
use crate::utils::buffer_reader::BufferReader;
use image::Rgb;
use nokhwa::pixel_format::RgbFormat;
use nokhwa::utils::{CameraFormat, CameraIndex, FrameFormat, RequestedFormat, RequestedFormatType};
use nokhwa::{Camera, FormatDecoder, NokhwaError};
use serde::Serialize;
use signal::{SignalDetector, SignalReason, SignalState, SignalStatus};
use std::sync::mpsc::{RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// While in NoSignal, decode and check a frame only this often.
const NO_SIGNAL_CHECK_INTERVAL: Duration = Duration::from_millis(1000);
/// How often to try reopening a camera that failed or is missing.
const REOPEN_INTERVAL: Duration = Duration::from_secs(5);
/// `camera.frame()` failures in a row before the camera is closed and retried.
const MAX_CONSECUTIVE_FRAME_ERRORS: u32 = 3;
/// MJPEG frames are decoded at 1/2, 1/4 or 1/8 size, picking the smallest
/// that is still at least this wide. Edge boxes only average colours, so
/// the detail lost doesn't matter, and decoding gets several times cheaper.
const MJPEG_TARGET_WIDTH: u32 = 480;
/// A grab that returns faster than this didn't wait for the camera: the
/// frame was already sitting in the driver's queue.
const QUEUED_GRAB_MAX: Duration = Duration::from_millis(2);
/// At most this many queued frames are skipped per grab (the V4L2 queue
/// nokhwa sets up holds 4).
const MAX_STALE_SKIPS: u32 = 4;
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

/// How long ago the camera captured `frame`, from the backend's timestamp
/// (V4L2 and AVFoundation both provide one). `None` if there isn't one.
fn frame_age(frame: &nokhwa::Buffer) -> Option<Duration> {
    let captured = frame.capture_timestamp()?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    Some(now.saturating_sub(captured))
}

/// Whether a grabbed frame was stale in the queue rather than fresh from the
/// camera: the grab didn't wait, and the frame is most of a frame interval
/// old. Needing both keeps a fresh frame that happened to arrive just as we
/// asked from being thrown away.
fn was_queued(waited: Duration, age: Option<Duration>, interval: Duration) -> bool {
    waited < QUEUED_GRAB_MAX && age.is_some_and(|age| age > interval.mul_f32(0.75))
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

impl CaptureFormat {
    fn from_nokhwa(format: &CameraFormat) -> Self {
        Self {
            width: format.resolution().width(),
            height: format.resolution().height(),
            fps: format.frame_rate(),
            format: format.format().to_string(),
        }
    }
}

struct Shared {
    frame: Option<Arc<CaptureFrame>>,
    /// What the open camera delivers, and everything it offers.
    format: Option<CaptureFormat>,
    formats: Vec<CaptureFormat>,
    status: SignalStatus,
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

struct LearnJob {
    target: u32,
    count: u32,
    deadline: Instant,
    layout: Option<SampleLayout>,
    sums: Vec<[u32; 3]>,
    reply: mpsc::Sender<Result<Fingerprint, String>>,
}

impl LearnJob {
    fn add(&mut self, samples: &[Rgb<u8>], layout: &SampleLayout) {
        if self.layout != Some(*layout) || self.sums.len() != samples.len() {
            // Processor settings changed mid-learn: start over.
            self.layout = Some(*layout);
            self.sums.clear();
            self.sums.resize(samples.len(), [0; 3]);
            self.count = 0;
        }
        for (sum, sample) in self.sums.iter_mut().zip(samples) {
            for c in 0..3 {
                sum[c] += sample[c] as u32;
            }
        }
        self.count += 1;
    }

    fn result(&self) -> Result<Fingerprint, String> {
        let (Some(layout), true) = (self.layout, self.count > 0) else {
            return Err("no frames were captured while learning".into());
        };
        let n = self.count;
        let edge = |edge: EdgeType| -> Vec<[u8; 3]> {
            let range = layout.edge_range(edge);
            let end = range.end.min(self.sums.len());
            let start = range.start.min(end);
            self.sums[start..end]
                .iter()
                .map(|s| [(s[0] / n) as u8, (s[1] / n) as u8, (s[2] / n) as u8])
                .collect()
        };
        Ok(Fingerprint {
            name: String::new(),
            top: edge(EdgeType::Top),
            bottom: edge(EdgeType::Bottom),
            left: edge(EdgeType::Left),
            right: edge(EdgeType::Right),
        })
    }
}

/// Owns a webcam and its [`FrameProcessor`].
///
/// `nokhwa::Camera` is not `Send`, so construct this on the thread that will
/// call [`process_next_frame`](Self::process_next_frame) / [`run`](Self::run),
/// or use [`WebCapture::start`] to spawn that thread for you.
pub struct WebCapture {
    name: String,
    camera: Option<Camera>,
    /// Saved camera number; updated to where `camera_name` was found.
    camera_index: u32,
    camera_name: Option<String>,
    fps: u32,
    resolution: Option<CaptureResolution>,
    format: Option<CapturePixelFormat>,
    processor: FrameProcessor,
    detector: SignalDetector,
    results: CaptureResults,
    frames: FrameSignal,
    rgb_buffer: Vec<u8>,
    learn: Option<LearnJob>,
    last_processed: Option<Instant>,
    last_decode_error_log: Option<Instant>,
    logged_format: bool,
    frame_count: u32,
    fps_timer: Instant,
    total_capture_time: Duration,
    total_process_time: Duration,
    /// Queued frames skipped, and camera-to-published age, since the last log.
    skipped_frames: u32,
    total_age: Duration,
    aged_frames: u32,
}

/// A camera the OS reports, whether or not a capture uses it.
#[derive(Debug, Clone, serde::Serialize)]
pub struct DetectedCamera {
    pub index: u32,
    pub name: String,
    pub description: String,
}

/// Names of the Pi's internal V4L2 nodes (codecs, ISP), which show up as
/// `/dev/videoN` but aren't cameras.
const INTERNAL_V4L_PREFIXES: [&str; 6] = [
    "bcm2835-codec",
    "bcm2835-isp",
    "rpi-hevc",
    "pispbe",
    "rp1-cfe",
    "rpivid",
];

/// Lists the cameras the OS can see. Can take a moment (it probes devices),
/// so call it off the async runtime and without the state lock.
pub fn detect_cameras() -> Result<Vec<DetectedCamera>, NokhwaError> {
    let mut cameras: Vec<DetectedCamera> = nokhwa::query(nokhwa::utils::ApiBackend::Auto)?
        .into_iter()
        .filter_map(|info| {
            let CameraIndex::Index(index) = info.index() else {
                return None;
            };
            let name = info.human_name();
            let lower = name.to_ascii_lowercase();
            if INTERNAL_V4L_PREFIXES.iter().any(|p| lower.starts_with(p)) {
                return None;
            }
            Some(DetectedCamera {
                index: *index,
                name,
                description: info.description().to_string(),
            })
        })
        .collect();
    cameras.sort_by_key(|c| c.index);
    cameras.dedup_by_key(|c| c.index);
    Ok(cameras)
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

/// The camera number to open now: found by name when one is saved, else the
/// saved number (older configs).
fn resolve_camera_index(name: Option<&str>, saved_index: u32) -> Result<u32, NokhwaError> {
    let Some(name) = name else {
        return Ok(saved_index);
    };
    let cameras = detect_cameras()?;
    pick_camera(&cameras, name, saved_index)
        .ok_or_else(|| NokhwaError::GeneralError(format!("camera '{name}' not connected")))
}

/// Formats we can decode, as offered by the camera, sorted largest first.
fn decodable_formats(camera: &mut Camera) -> Vec<CameraFormat> {
    let mut formats: Vec<CameraFormat> = camera
        .compatible_camera_formats()
        .unwrap_or_default()
        .into_iter()
        .filter(|f| RgbFormat::FORMATS.contains(&f.format()))
        .collect();
    // Some backends (macOS AVFoundation in nokhwa 0.10) list nothing; offer
    // at least the format the camera opened with.
    if formats.is_empty() {
        let current = camera.camera_format();
        if RgbFormat::FORMATS.contains(&current.format()) {
            formats.push(current);
        }
    }
    formats.sort_by_key(|f| {
        (
            std::cmp::Reverse(f.resolution().width() * f.resolution().height()),
            std::cmp::Reverse(f.frame_rate()),
            format_rank(f.format()),
        )
    });
    formats.dedup();
    formats
}

/// Preference among formats with the same size and frame rate: MJPEG gets
/// the reduced-scale decode; YUYV/NV12 are cheap to convert too.
fn format_rank(format: FrameFormat) -> u8 {
    match format {
        FrameFormat::MJPEG => 0,
        FrameFormat::YUYV => 1,
        FrameFormat::NV12 => 2,
        _ => 3,
    }
}

fn frame_format(format: CapturePixelFormat) -> FrameFormat {
    match format {
        CapturePixelFormat::Mjpeg => FrameFormat::MJPEG,
        CapturePixelFormat::Yuyv => FrameFormat::YUYV,
    }
}

/// The offered format that best fits the request: at exactly `resolution`
/// and in `format` when given; then the lowest frame rate at or above `fps`
/// (else the highest below it); with no size given, the largest size.
pub fn pick_format(
    formats: &[CameraFormat],
    resolution: Option<CaptureResolution>,
    format: Option<FrameFormat>,
    fps: u32,
) -> Option<CameraFormat> {
    formats
        .iter()
        .filter(|f| {
            resolution.is_none_or(|r| {
                f.resolution().width() == r.width && f.resolution().height() == r.height
            })
        })
        .filter(|f| format.is_none_or(|wanted| f.format() == wanted))
        .min_by_key(|f| {
            let rate = f.frame_rate();
            let (below, distance) = if rate >= fps {
                (false, rate - fps)
            } else {
                (true, fps - rate)
            };
            let area = f.resolution().width() * f.resolution().height();
            (
                below,
                std::cmp::Reverse(area),
                distance,
                format_rank(f.format()),
            )
        })
        .copied()
}

/// Open the camera. With a `resolution` and/or `format`, that is tried
/// once, whether or not the camera lists it; if the camera rejects it (or
/// delivers something else) it is reopened in its default (fastest) format.
/// Returns what it's delivering and the formats it offers.
fn open_camera(
    camera_index: u32,
    fps: u32,
    resolution: Option<CaptureResolution>,
    format: Option<CapturePixelFormat>,
) -> Result<(Camera, CaptureFormat, Vec<CaptureFormat>), NokhwaError> {
    if resolution.is_some() || format.is_some() {
        match open_camera_at(camera_index, fps, resolution, format.map(frame_format)) {
            Ok(opened) => return Ok(opened),
            Err(err) => {
                let size = resolution.map_or("default size".to_string(), |r| {
                    format!("{}x{}", r.width, r.height)
                });
                let kind = format.map_or("any format".to_string(), |f| format!("{f:?}"));
                eprintln!(
                    "camera {camera_index}: {size} {kind} @ {fps} fps not accepted ({err}); using its default format"
                );
            }
        }
    }
    let (mut camera, formats) = new_camera(camera_index)?;
    camera.set_frame_rate(fps)?;
    camera.open_stream()?;
    Ok(opened(camera, &formats))
}

/// The camera in its default format (not streaming yet) and what it offers.
fn new_camera(camera_index: u32) -> Result<(Camera, Vec<CameraFormat>), NokhwaError> {
    let requested =
        RequestedFormat::new::<RgbFormat>(RequestedFormatType::AbsoluteHighestFrameRate);
    let mut camera = Camera::new(CameraIndex::Index(camera_index), requested)?;
    let formats = decodable_formats(&mut camera);
    Ok((camera, formats))
}

/// One attempt at the requested size/format: the listed format that fits
/// best, or (not listed) exactly what was asked for, filling the missing
/// half from the camera's default format.
fn open_camera_at(
    camera_index: u32,
    fps: u32,
    resolution: Option<CaptureResolution>,
    format: Option<FrameFormat>,
) -> Result<(Camera, CaptureFormat, Vec<CaptureFormat>), NokhwaError> {
    let (mut camera, formats) = new_camera(camera_index)?;
    let wanted = pick_format(&formats, resolution, format, fps).unwrap_or_else(|| {
        let default = camera.camera_format();
        CameraFormat::new(
            resolution.map_or(default.resolution(), |r| {
                nokhwa::utils::Resolution::new(r.width, r.height)
            }),
            format.unwrap_or(default.format()),
            fps,
        )
    });
    // Goes straight to the driver, so formats the camera doesn't list can
    // be tried too. macOS errors on one it has no match for; on Linux the
    // driver may pick something nearby, which nokhwa reports as an error.
    #[allow(deprecated)]
    camera.set_camera_format(wanted)?;
    camera.open_stream()?;
    let got = camera.camera_format();
    if got.resolution() != wanted.resolution() || got.format() != wanted.format() {
        return Err(NokhwaError::GeneralError(format!(
            "camera delivered {} {}",
            got.resolution(),
            got.format()
        )));
    }
    Ok(opened(camera, &formats))
}

fn opened(camera: Camera, formats: &[CameraFormat]) -> (Camera, CaptureFormat, Vec<CaptureFormat>) {
    let active = CaptureFormat::from_nokhwa(&camera.camera_format());
    let offered = formats.iter().map(CaptureFormat::from_nokhwa).collect();
    (camera, active, offered)
}

/// Open a camera just long enough to list its formats (for an input that
/// isn't running). Slow; call without the state lock.
pub fn probe_formats(
    camera_index: u32,
    camera_name: Option<&str>,
) -> Result<Vec<CaptureFormat>, NokhwaError> {
    let index = resolve_camera_index(camera_name, camera_index)?;
    let (_camera, formats) = new_camera(index)?;
    Ok(formats.iter().map(CaptureFormat::from_nokhwa).collect())
}

/// Largest power-of-two divisor (1, 2, 4 or 8) that keeps `width / d` at or
/// above [`MJPEG_TARGET_WIDTH`].
fn mjpeg_scale_divisor(width: u32) -> u32 {
    let mut d = 1;
    while d < 8 && width / (d * 2) >= MJPEG_TARGET_WIDTH {
        d *= 2;
    }
    d
}

/// Decode an MJPEG frame at reduced scale into `out` (RGB888). Returns the
/// decoded width, height and the divisor used.
fn decode_mjpeg_scaled(data: &[u8], out: &mut Vec<u8>) -> std::io::Result<(u32, u32, u32)> {
    let mut decompress = mozjpeg::Decompress::new_mem(data)?;
    let divisor = mjpeg_scale_divisor(decompress.width() as u32);
    decompress.scale((8 / divisor) as u8);
    // Colours are averaged over boxes, so the cheaper paths are fine.
    decompress.do_fancy_upsampling(false);
    decompress.dct_method(mozjpeg::DctMethod::IntegerFast);
    let mut started = decompress.rgb()?;
    let (width, height) = (started.width(), started.height());
    out.resize(width * height * BufferReader::BYTES_PER_PIXEL, 0);
    started.read_scanlines_into::<u8>(out)?;
    started.finish()?;
    Ok((width as u32, height as u32, divisor))
}

impl WebCapture {
    /// Open the camera now; fails if it can't be opened.
    pub fn new(
        camera_index: u32,
        fps: u32,
        processor: FrameProcessor,
        detection: SignalDetection,
    ) -> Result<Self, NokhwaError> {
        let mut capture = Self::unopened(
            "capture",
            camera_index,
            None,
            fps,
            None,
            None,
            processor,
            detection,
            CaptureResults::new(stale_after_for_fps(fps)),
            FrameSignal::default(),
        );
        capture.open()?;
        Ok(capture)
    }

    /// Spawn the capture thread. If the camera can't be opened, returns the
    /// error, unless `keep_retrying` is set, in which case the thread starts
    /// anyway and retries every few seconds (signal reads as `stale` meanwhile).
    pub fn start(
        id: &str,
        camera_index: u32,
        camera_name: Option<String>,
        fps: u32,
        resolution: Option<CaptureResolution>,
        format: Option<CapturePixelFormat>,
        processor: FrameProcessor,
        detection: SignalDetection,
        keep_retrying: bool,
        frames: FrameSignal,
    ) -> Result<CaptureSlot, NokhwaError> {
        let (init_tx, init_rx) = mpsc::sync_channel(1);
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let results = CaptureResults::new(stale_after_for_fps(fps));
        let thread_results = results.clone();
        let thread_name = format!("webcam-capture-{id}");
        let name = id.to_string();

        let handle = std::thread::Builder::new()
            .name(thread_name)
            .spawn(move || {
                let label = camera_name
                    .clone()
                    .unwrap_or_else(|| camera_index.to_string());
                let mut capture = WebCapture::unopened(
                    &name,
                    camera_index,
                    camera_name,
                    fps,
                    resolution,
                    format,
                    processor,
                    detection,
                    thread_results,
                    frames,
                );
                match capture.open() {
                    Ok(()) => {
                        let _ = init_tx.send(Ok(()));
                    }
                    Err(e) if keep_retrying => {
                        eprintln!(
                            "capture '{name}': camera {label} unavailable ({e}); retrying every {}s",
                            REOPEN_INTERVAL.as_secs()
                        );
                        let _ = init_tx.send(Ok(()));
                    }
                    Err(e) => {
                        let _ = init_tx.send(Err(e));
                        return;
                    }
                }
                capture.run(cmd_rx);
            })
            .expect("failed to spawn webcam-capture thread");

        init_rx
            .recv()
            .expect("webcam-capture thread exited before init")?;

        Ok(CaptureSlot {
            results,
            commands: cmd_tx,
            handle: Some(handle),
        })
    }

    fn unopened(
        name: &str,
        camera_index: u32,
        camera_name: Option<String>,
        fps: u32,
        resolution: Option<CaptureResolution>,
        format: Option<CapturePixelFormat>,
        processor: FrameProcessor,
        detection: SignalDetection,
        results: CaptureResults,
        frames: FrameSignal,
    ) -> Self {
        Self {
            name: name.to_string(),
            camera: None,
            camera_index,
            camera_name,
            fps,
            resolution,
            format,
            processor,
            detector: SignalDetector::new(detection, Instant::now()),
            results,
            frames,
            rgb_buffer: Vec::new(),
            learn: None,
            last_processed: None,
            last_decode_error_log: None,
            logged_format: false,
            frame_count: 0,
            fps_timer: Instant::now(),
            total_capture_time: Duration::ZERO,
            total_process_time: Duration::ZERO,
            skipped_frames: 0,
            total_age: Duration::ZERO,
            aged_frames: 0,
        }
    }

    fn open(&mut self) -> Result<(), NokhwaError> {
        let index = resolve_camera_index(self.camera_name.as_deref(), self.camera_index)?;
        let (camera, active, offered) = open_camera(index, self.fps, self.resolution, self.format)?;
        println!(
            "capture '{}': camera {index} delivering {}x{} {} @ {} fps",
            self.name, active.width, active.height, active.format, active.fps
        );
        self.results.set_formats(active, offered);
        self.camera_index = index;
        self.camera = Some(camera);
        self.last_processed = None;
        self.logged_format = false;
        self.results.heartbeat(Instant::now());
        self.results.set_camera_open(true);
        Ok(())
    }

    fn close_camera(&mut self) {
        if let Some(mut camera) = self.camera.take() {
            let _ = camera.stop_stream();
        }
        self.results.set_camera_open(false);
        if let Some(job) = self.learn.take() {
            let _ = job.reply.send(Err("camera closed while learning".into()));
        }
    }

    pub fn results(&self) -> CaptureResults {
        self.results.clone()
    }

    /// Grab the next frame. Returns `Ok(None)` when the frame was skipped
    /// (settled in NoSignal, so only ~1 frame/s is decoded) or failed to
    /// decode. `Err` means the camera itself failed.
    pub fn process_next_frame(&mut self) -> Result<Option<Arc<CaptureFrame>>, NokhwaError> {
        let Some(camera) = self.camera.as_mut() else {
            return Err(NokhwaError::GeneralError("camera is not open".into()));
        };
        let capture_start = Instant::now();
        // Always grab, so the camera's queue never goes stale. If processing
        // fell behind, frames wait in the driver's queue and the oldest comes
        // back first; skip those (no decode, so it's cheap) until a fresh one.
        let interval = Duration::from_secs_f64(1.0 / self.fps.max(1) as f64);
        let mut skipped = 0;
        let frame = loop {
            let grab_start = Instant::now();
            let frame = camera.frame()?;
            let waited = grab_start.elapsed();
            if skipped < MAX_STALE_SKIPS && was_queued(waited, frame_age(&frame), interval) {
                skipped += 1;
                continue;
            }
            break frame;
        };
        let now = Instant::now();
        let capture_duration = now - capture_start;
        self.skipped_frames += skipped;
        self.results.heartbeat(now);

        // Low-CPU mode: while settled in NoSignal, only decode about once a second.
        if self.learn.is_none()
            && !self.detector.wants_full_rate()
            && let Some(last) = self.last_processed
            && now.saturating_duration_since(last) < NO_SIGNAL_CHECK_INTERVAL
        {
            return Ok(None);
        }
        self.last_processed = Some(now);

        self.frame_count += 1;
        let source_format = frame.source_frame_format();

        // `frame.buffer()` is the camera's native format (MJPEG, YUYV, NV12, ...),
        // not RGB. Decode into a reused RGB888 buffer before sampling. MJPEG
        // is decoded at reduced scale; other formats at full size.
        let decoded = if source_format == FrameFormat::MJPEG {
            decode_mjpeg_scaled(frame.buffer(), &mut self.rgb_buffer).map_err(|e| e.to_string())
        } else {
            let width = frame.resolution().width();
            let height = frame.resolution().height();
            let rgb_len = width as usize * height as usize * BufferReader::BYTES_PER_PIXEL;
            if self.rgb_buffer.len() != rgb_len {
                self.rgb_buffer.resize(rgb_len, 0);
            }
            frame
                .decode_image_to_buffer::<RgbFormat>(&mut self.rgb_buffer)
                .map(|()| (width, height, 1))
                .map_err(|e| e.to_string())
        };
        let (width, height, scale) = match decoded {
            Ok(dims) => dims,
            Err(err) => {
                // One corrupt frame shouldn't close the camera; log at most every 5 s.
                let quiet = self
                    .last_decode_error_log
                    .is_some_and(|at| now.saturating_duration_since(at) < Duration::from_secs(5));
                if !quiet {
                    eprintln!("capture '{}': frame decode failed: {err}", self.name);
                    self.last_decode_error_log = Some(now);
                }
                return Ok(None);
            }
        };
        if !self.logged_format {
            println!(
                "capture '{}': {:?} {}x{} decoded at {}x{} (1/{scale})",
                self.name,
                source_format,
                frame.resolution().width(),
                frame.resolution().height(),
                width,
                height
            );
            self.logged_format = true;
        }
        let rgb_len = width as usize * height as usize * BufferReader::BYTES_PER_PIXEL;
        let buffer = BufferReader::new(&self.rgb_buffer, width, height).with_scale(scale);

        let process_start = Instant::now();
        let layout = self.processor.layout();
        let mut samples = self.processor.edge_samples(&buffer);
        // Detection and learning see the raw samples, so fingerprints don't
        // depend on the deadzone tuning.
        let status = self.detector.observe(&samples, &layout, now);
        if let Some(job) = self.learn.as_mut() {
            job.add(&samples, &layout);
            if job.count >= job.target {
                self.finish_learn();
            }
        }
        self.processor.apply_deadzone(&mut samples);
        let frame_out = Arc::new(CaptureFrame {
            layout,
            samples,
            captured_at: now,
        });
        let process_duration = process_start.elapsed();

        self.results.publish(Arc::clone(&frame_out), status);
        self.frames.notify();
        if let Some(age) = frame_age(&frame) {
            self.total_age += age;
            self.aged_frames += 1;
        }

        self.total_capture_time += capture_duration;
        self.total_process_time += process_duration;
        self.log_fps_if_needed(rgb_len);

        Ok(Some(frame_out))
    }

    fn finish_learn(&mut self) {
        if let Some(job) = self.learn.take() {
            let _ = job.reply.send(job.result());
        }
    }

    /// Apply a command; returns true to stop.
    fn handle(&mut self, command: CaptureCommand) -> bool {
        match command {
            CaptureCommand::Stop => return true,
            CaptureCommand::UpdateProcessor(config) => self.processor.apply_config(&config),
            CaptureCommand::UpdateSignal(config) => self.detector.set_config(config),
            CaptureCommand::LearnFingerprint(request) => {
                if self.camera.is_none() {
                    let _ = request.reply.send(Err("camera is not available".into()));
                } else {
                    if let Some(old) = self.learn.take() {
                        let _ = old.reply.send(Err("superseded by a newer request".into()));
                    }
                    self.learn = Some(LearnJob {
                        target: request.frames.max(1),
                        count: 0,
                        deadline: Instant::now() + request.timeout,
                        layout: None,
                        sums: Vec::new(),
                        reply: request.reply,
                    });
                }
            }
        }
        false
    }

    /// Capture loop. Never gives up on the camera: after repeated frame
    /// errors it closes it and retries every [`REOPEN_INTERVAL`], waiting on
    /// the command channel in between so `Stop` is handled promptly.
    pub fn run(&mut self, commands: mpsc::Receiver<CaptureCommand>) {
        let mut consecutive_errors = 0u32;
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
            if self
                .learn
                .as_ref()
                .is_some_and(|job| Instant::now() >= job.deadline)
            {
                self.finish_learn();
            }

            if self.camera.is_none() {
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
                if self.open().is_ok() {
                    println!(
                        "capture '{}': camera {} opened",
                        self.name, self.camera_index
                    );
                }
                continue;
            }

            match self.process_next_frame() {
                Ok(_) => consecutive_errors = 0,
                Err(err) => {
                    consecutive_errors += 1;
                    if consecutive_errors >= MAX_CONSECUTIVE_FRAME_ERRORS {
                        eprintln!(
                            "capture '{}': camera failed ({err}); retrying every {}s",
                            self.name,
                            REOPEN_INTERVAL.as_secs()
                        );
                        self.close_camera();
                        consecutive_errors = 0;
                        next_reopen = Instant::now() + REOPEN_INTERVAL;
                    } else {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
            }
        }
    }

    fn log_fps_if_needed(&mut self, buffer_len: usize) {
        let elapsed = self.fps_timer.elapsed().as_secs_f64();
        if elapsed < 1.0 || self.frame_count == 0 {
            return;
        }

        let fps = self.frame_count as f64 / elapsed;
        let avg_capture_ms =
            (self.total_capture_time.as_secs_f64() / self.frame_count as f64) * 1000.0;
        let avg_process_ms =
            (self.total_process_time.as_secs_f64() / self.frame_count as f64) * 1000.0;
        let total_frame_ms = avg_capture_ms + avg_process_ms;
        // Camera capture to samples published (what the LEDs wait on).
        let age = if self.aged_frames > 0 {
            format!(
                "{:.1}ms",
                self.total_age.as_secs_f64() * 1000.0 / self.aged_frames as f64
            )
        } else {
            "n/a".into()
        };

        println!(
            "FPS: {:.2} | Capture: {:.2}ms | Process: {:.2}ms | Total: {:.2}ms | Age: {} | Skipped: {} | Size: {}",
            fps,
            avg_capture_ms,
            avg_process_ms,
            total_frame_ms,
            age,
            self.skipped_frames,
            buffer_len
        );

        self.frame_count = 0;
        self.skipped_frames = 0;
        self.total_age = Duration::ZERO;
        self.aged_frames = 0;
        self.total_capture_time = Duration::ZERO;
        self.total_process_time = Duration::ZERO;
        self.fps_timer = Instant::now();
    }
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
    fn learn_job_averages_per_edge_and_restarts_on_layout_change() {
        let (tx, _rx) = mpsc::channel();
        let mut job = LearnJob {
            target: 2,
            count: 0,
            deadline: Instant::now(),
            layout: None,
            sums: Vec::new(),
            reply: tx,
        };
        let small = SampleLayout::from_iterations(1, 1);
        job.add(&[Rgb([9, 9, 9]); 4], &small);
        let layout = SampleLayout::from_iterations(2, 1);
        let a = [
            Rgb([10, 0, 0]),
            Rgb([20, 0, 0]),
            Rgb([0, 10, 0]),
            Rgb([0, 20, 0]),
            Rgb([1, 1, 1]),
            Rgb([2, 2, 2]),
        ];
        let b = [
            Rgb([30, 0, 0]),
            Rgb([40, 0, 0]),
            Rgb([0, 30, 0]),
            Rgb([0, 40, 0]),
            Rgb([3, 3, 3]),
            Rgb([4, 4, 4]),
        ];
        job.add(&a, &layout);
        job.add(&b, &layout);
        assert_eq!(job.count, 2);
        let fp = job.result().unwrap();
        assert_eq!(fp.top, vec![[20, 0, 0], [30, 0, 0]]);
        assert_eq!(fp.bottom, vec![[0, 20, 0], [0, 30, 0]]);
        assert_eq!(fp.left, vec![[2, 2, 2]]);
        assert_eq!(fp.right, vec![[3, 3, 3]]);
    }

    #[test]
    fn only_instant_and_old_grabs_count_as_queued() {
        let interval = Duration::from_millis(33);
        let ms = Duration::from_millis;
        // Returned instantly and a frame old: it sat in the queue.
        assert!(was_queued(ms(0), Some(ms(40)), interval));
        // Fresh frame that arrived just as we asked: keep it.
        assert!(!was_queued(ms(0), Some(ms(3)), interval));
        // We waited for it, so it's the newest even if its timestamp is old.
        assert!(!was_queued(ms(20), Some(ms(40)), interval));
        // No timestamp from the backend: never skip.
        assert!(!was_queued(ms(0), None, interval));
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

    fn fmt(w: u32, h: u32, fps: u32, f: FrameFormat) -> CameraFormat {
        CameraFormat::new(nokhwa::utils::Resolution::new(w, h), f, fps)
    }

    #[test]
    fn picks_the_closest_frame_rate_at_the_requested_size() {
        let formats = [
            fmt(1920, 1080, 30, FrameFormat::MJPEG),
            fmt(1280, 720, 60, FrameFormat::MJPEG),
            fmt(1280, 720, 10, FrameFormat::YUYV),
            fmt(1280, 720, 30, FrameFormat::YUYV),
            fmt(1280, 720, 30, FrameFormat::MJPEG),
        ];
        let r = |width, height| CaptureResolution { width, height };
        // Exact fps; MJPEG wins the tie.
        assert_eq!(
            pick_format(&formats, Some(r(1280, 720)), None, 30),
            Some(fmt(1280, 720, 30, FrameFormat::MJPEG))
        );
        // Nothing at 45: the next rate up beats the one below.
        assert_eq!(
            pick_format(&formats, Some(r(1280, 720)), None, 45).map(|f| f.frame_rate()),
            Some(60)
        );
        // Above everything offered: the highest below.
        assert_eq!(
            pick_format(&formats, Some(r(1920, 1080)), None, 60).map(|f| f.frame_rate()),
            Some(30)
        );
        assert_eq!(pick_format(&formats, Some(r(640, 480)), None, 30), None);
        // Format only: the largest size in that format meeting the fps.
        assert_eq!(
            pick_format(&formats, None, Some(FrameFormat::YUYV), 30),
            Some(fmt(1280, 720, 30, FrameFormat::YUYV))
        );
        // Both: exact size in that format.
        assert_eq!(
            pick_format(&formats, Some(r(1280, 720)), Some(FrameFormat::YUYV), 60)
                .map(|f| f.frame_rate()),
            Some(30)
        );
        assert_eq!(
            pick_format(&formats, Some(r(1920, 1080)), Some(FrameFormat::YUYV), 30),
            None
        );
    }

    #[test]
    fn mjpeg_divisor_keeps_frames_at_least_target_wide() {
        assert_eq!(mjpeg_scale_divisor(3840), 8);
        assert_eq!(mjpeg_scale_divisor(1920), 4);
        assert_eq!(mjpeg_scale_divisor(1280), 2);
        assert_eq!(mjpeg_scale_divisor(960), 2);
        assert_eq!(mjpeg_scale_divisor(640), 1);
    }

    #[test]
    fn scaled_mjpeg_decode_keeps_colours() {
        // 1920x1080: left half red, right half blue.
        let (w, h) = (1920u32, 1080u32);
        let img = image::RgbImage::from_fn(w, h, |x, _| {
            if x < w / 2 {
                image::Rgb([220, 20, 20])
            } else {
                image::Rgb([20, 20, 220])
            }
        });
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 90)
            .encode(img.as_raw(), w, h, image::ColorType::Rgb8)
            .unwrap();
        let mut out = Vec::new();
        let (dw, dh, divisor) = decode_mjpeg_scaled(&jpeg, &mut out).unwrap();
        assert_eq!((dw, dh, divisor), (480, 270, 4));
        assert_eq!(out.len(), 480 * 270 * 3);
        let px = |x: usize, y: usize| &out[(y * 480 + x) * 3..(y * 480 + x) * 3 + 3];
        let close = |a: &[u8], b: [u8; 3]| a.iter().zip(b).all(|(&a, b)| a.abs_diff(b) <= 12);
        assert!(close(px(100, 135), [220, 20, 20]), "{:?}", px(100, 135));
        assert!(close(px(380, 135), [20, 20, 220]), "{:?}", px(380, 135));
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
