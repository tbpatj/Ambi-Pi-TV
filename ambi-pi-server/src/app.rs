use crate::animation_assets::{self, AssetCache, AssetInfo};
use crate::config::{
    AppConfig, CaptureConfig, CaptureInput, CapturePatch, CreateDeviceRequest, DeviceConfig, DeviceKind,
    DevicePatch, LedProtocol, MAX_FINGERPRINTS, NoVideoConfig, RgbPins, SourceConfig,
    check_peripheral_conflicts,
};
use crate::device::playback::PlaybackState;
use crate::device::strip::{ControlMode, LedStrip, TickContext};
use crate::error::{AppError, AppResult};
use ambi_core::{FrameProcessor, SampleLayout};
use crate::platform;
use crate::web_capture::signal::{SignalReason, SignalState, SignalStatus};
use ambi_core::link::LinkDisplay;
use crate::web_capture::{
    self as web_capture, CaptureCommand, CaptureFormat, CaptureResults, CaptureSlot, FrameSignal,
    LearnRequest, WebCapture,
};
use image::Rgb;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

/// Shared live state.
///
/// Locking rules (so the 60 Hz LED tick never waits on slow work):
/// - `inner` guards everything the tick reads. Hold it only for in-memory work.
///   Never do file I/O, open/close a camera, or join a thread while holding it.
/// - `capture_ops` serialises capture add/update/remove. It is held *without*
///   `inner` during the slow camera open/close, so two capture changes can't
///   race each other while the tick keeps running.
/// - `saver` serialises config writes. Saves happen after `inner` is released;
///   a version number makes sure the newest config always ends up on disk.
/// - `asset_ops` serialises animation asset uploads/deletes (file I/O happens
///   without `inner`; only the decoded-image cache update takes it).
pub struct AppState {
    inner: Mutex<Inner>,
    capture_ops: Mutex<()>,
    saver: Mutex<SaverState>,
    asset_ops: Mutex<()>,
    /// Captures ring this when they publish a frame; see [`Self::wait_for_frame`].
    frames: FrameSignal,
}

#[derive(Default)]
struct SaverState {
    saved_version: u64,
}

/// A config snapshot taken under the lock, written to disk after it is released.
struct PendingSave {
    version: u64,
    path: PathBuf,
    config: AppConfig,
}

struct Inner {
    config_path: PathBuf,
    config: AppConfig,
    /// Bumped on every config change; see [`AppState::flush`].
    config_version: u64,
    /// Running capture threads. A capture only runs while something needs it
    /// (see [`AppState::reconcile_captures`]); configured-but-idle captures
    /// have no slot and use no camera, CPU or bandwidth.
    captures: HashMap<String, CaptureSlot>,
    /// Capture id -> when a page's live-view lease runs out ([`AppState::watch_capture`]).
    watchers: HashMap<String, Instant>,
    /// Capture id -> when it stopped being needed; stopped after [`IDLE_GRACE`].
    idle_since: HashMap<String, Instant>,
    devices: HashMap<String, LedStrip>,
    on_pi: bool,
    assets_dir: PathBuf,
    /// Decoded animation PNGs by name; read by the tick.
    assets: AssetCache,
}

#[derive(Debug, Clone, Serialize)]
pub struct DeviceSnapshot {
    pub pixels: Vec<[u8; 3]>,
    pub control_mode: ControlMode,
}

/// Latest processed samples for one capture.
#[derive(Debug, Clone, Serialize)]
pub struct CaptureSnapshot {
    /// Flat Top, Bottom, Left, Right row; `None` until the first frame arrives.
    pub samples: Option<Vec<[u8; 3]>>,
    /// Layout of `samples` (from the frame itself when there is one).
    pub layout: SampleLayout,
    /// Whether a capture thread is running (something needs this input).
    pub running: bool,
    /// Whether the camera is open and delivering frames to a capture thread.
    pub live: bool,
    pub signal: SignalView,
}

/// How long one [`AppState::watch_capture`] call keeps a capture running.
/// Pages showing a live picture renew it every few seconds.
pub const WATCH_LEASE: Duration = Duration::from_secs(15);
/// A capture nobody needs keeps running this long before it's stopped, so
/// switching sources or pages doesn't close and reopen the camera.
pub const IDLE_GRACE: Duration = Duration::from_secs(10);

/// Runtime "is there video" status of a capture.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub struct SignalView {
    pub state: SignalState,
    pub reason: Option<SignalReason>,
    /// Milliseconds since `state` last changed.
    pub since_ms: u64,
}

impl SignalView {
    fn from_status(status: SignalStatus, now: Instant) -> Self {
        Self {
            state: status.state,
            reason: status.reason,
            since_ms: now.saturating_duration_since(status.since).as_millis() as u64,
        }
    }

    fn not_running() -> Self {
        Self {
            state: SignalState::NoSignal,
            reason: Some(SignalReason::Stale),
            since_ms: 0,
        }
    }
}

/// A configured capture plus its runtime status, for listing input sources.
/// The config (including `detection`) is flattened in; `signal` is runtime.
#[derive(Debug, Clone, Serialize)]
pub struct CaptureView {
    #[serde(flatten)]
    pub config: CaptureConfig,
    /// Whether a capture thread is running (something needs this input).
    pub running: bool,
    pub live: bool,
    pub layout: SampleLayout,
    pub signal: SignalView,
    /// What the camera is delivering while it's open (`null` otherwise).
    pub active_format: Option<CaptureFormat>,
    /// USB link inputs: the computer's displays, as its companion last
    /// reported them (empty until it connects, and for cameras).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub displays: Vec<LinkDisplay>,
}

/// A camera the OS reports; `capture_id` is the input using it, if any.
#[derive(Debug, Clone, Serialize)]
pub struct CameraView {
    pub index: u32,
    pub name: String,
    pub description: String,
    pub capture_id: Option<String>,
}

/// Runtime playback status of a device (see [`PlaybackState`]).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackView {
    pub state: PlaybackState,
    /// Milliseconds since `state` last changed.
    pub since_ms: u64,
    /// The source currently drawn (`null` when dark or in manual control).
    pub source_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AppSnapshot {
    pub config: AppConfig,
    pub on_pi: bool,
    pub devices: HashMap<String, DeviceSnapshot>,
    pub captures: HashMap<String, CaptureSnapshot>,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PreviewKind {
    FillWhite,
    Orientation,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceView {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub device_type: DeviceKind,
    pub protocol: LedProtocol,
    pub pin: Option<u8>,
    pub pins: Option<RgbPins>,
    pub led_count: u32,
    pub brightness: u8,
    pub powered: bool,
    pub icon: String,
    pub selected_source: String,
    pub sources: Vec<SourceConfig>,
    pub control_mode: ControlMode,
    pub connected: bool,
    pub no_video: NoVideoConfig,
    pub last_ambient_source: Option<String>,
    pub smoothing: f32,
    pub gamma: f32,
    /// `null` when the device has no running strip.
    pub playback: Option<PlaybackView>,
}

impl AppState {
    pub fn from_config(config_path: PathBuf, config: AppConfig) -> AppResult<Self> {
        let on_pi = platform::hardware_enabled();
        println!(
            "hardware output: {}",
            if on_pi {
                "raspberry pi"
            } else {
                "preview (null)"
            }
        );

        let assets_dir = animation_assets::assets_dir_for(&config_path);
        let assets = animation_assets::load_dir(&assets_dir).unwrap_or_else(|err| {
            eprintln!(
                "animations directory {} unavailable: {err}",
                assets_dir.display()
            );
            AssetCache::new()
        });

        let mut inner = Inner {
            config_path,
            config: config.clone(),
            config_version: 0,
            captures: HashMap::new(),
            watchers: HashMap::new(),
            idle_since: HashMap::new(),
            devices: HashMap::new(),
            on_pi,
            assets_dir,
            assets,
        };

        // Captures aren't started here: `reconcile_captures` starts the ones
        // a device syncs from (and any a page is watching).
        for device in &config.devices {
            if let Err(err) = inner.spawn_device(device) {
                eprintln!("failed to start device '{}': {err}", device.id);
            }
        }

        Ok(Self {
            inner: Mutex::new(inner),
            capture_ops: Mutex::new(()),
            saver: Mutex::new(SaverState::default()),
            asset_ops: Mutex::new(()),
            frames: FrameSignal::default(),
        })
    }

    fn lock(&self) -> AppResult<std::sync::MutexGuard<'_, Inner>> {
        self.inner.lock().map_err(|_| AppError::Poisoned)
    }

    /// Run a config-changing closure under the state lock, then save the
    /// resulting config to disk *after* the lock is released.
    fn mutate<T>(&self, f: impl FnOnce(&mut Inner) -> AppResult<T>) -> AppResult<T> {
        let (value, pending) = {
            let mut inner = self.lock()?;
            let value = f(&mut inner)?;
            (value, inner.pending_save())
        };
        self.flush(pending)?;
        Ok(value)
    }

    /// Write a config snapshot unless a newer one has already been written.
    /// Saves are serialised by `saver`, and older snapshots are skipped, so
    /// the file always ends up holding the latest in-memory config.
    fn flush(&self, pending: PendingSave) -> AppResult<()> {
        let mut saver = self.saver.lock().map_err(|_| AppError::Poisoned)?;
        if pending.version <= saver.saved_version {
            return Ok(());
        }
        pending.config.save(&pending.path)?;
        saver.saved_version = pending.version;
        Ok(())
    }

    fn lock_capture_ops(&self) -> AppResult<std::sync::MutexGuard<'_, ()>> {
        self.capture_ops.lock().map_err(|_| AppError::Poisoned)
    }

    pub fn tick(&self) -> AppResult<()> {
        self.tick_at(Instant::now())
    }

    pub fn tick_at(&self, now: Instant) -> AppResult<()> {
        self.lock()?.tick(now);
        Ok(())
    }

    /// Block until any capture publishes a frame newer than `*seen` (true)
    /// or `deadline` passes (false). The LED loop uses this to show a new
    /// frame right away instead of at its next timer tick.
    pub fn wait_for_frame(&self, seen: &mut u64, deadline: Instant) -> bool {
        self.frames.wait_until(seen, deadline)
    }

    pub fn snapshot(&self) -> AppResult<AppSnapshot> {
        Ok(self.lock()?.snapshot())
    }

    /// Saves a new input. It stays idle (camera closed) until a device syncs
    /// from it or a page watches it, so it can be set up first.
    pub fn add_capture(&self, config: CaptureConfig) -> AppResult<()> {
        let _ops = self.lock_capture_ops()?;
        self.mutate(|inner| {
            inner.ensure_unique_capture(&config, None)?;
            inner.config.captures.push(config);
            inner.mark_dirty();
            Ok(())
        })
    }

    /// Removes the capture, then stops its camera thread with the lock released.
    pub fn remove_capture(&self, id: &str) -> AppResult<()> {
        let _ops = self.lock_capture_ops()?;
        let slot = self.mutate(|inner| {
            if inner.config.capture(id).is_none() {
                return Err(AppError::NotFound(format!("capture '{id}' not found")));
            }
            let users: Vec<&str> = inner
                .config
                .devices
                .iter()
                .filter(|device| {
                    device.sources.iter().any(|source| {
                        matches!(source, SourceConfig::Capture { capture_id, .. } if capture_id == id)
                    })
                })
                .map(|device| device.name.as_str())
                .collect();
            if !users.is_empty() {
                return Err(AppError::Conflict(format!(
                    "capture '{id}' is used by a TV mapping on {}; delete those mappings first",
                    users.join(", ")
                )));
            }
            inner.config.captures.retain(|capture| capture.id != id);
            inner.mark_dirty();
            Ok(inner.captures.remove(id))
        })?;
        drop(slot); // CaptureSlot::drop stops and joins the thread.
        Ok(())
    }

    /// Processor-only changes are sent to the running camera thread. Changing
    /// `camera_index` or `fps` restarts the camera with the lock released; if
    /// the new camera fails to open, the previous one is restarted.
    pub fn update_capture(&self, id: &str, patch: CapturePatch) -> AppResult<()> {
        let _ops = self.lock_capture_ops()?;
        let respawn = patch.input.is_some()
            || patch.camera_index.is_some()
            || patch.camera_name.is_some()
            || patch.fps.is_some()
            || patch.resolution.is_some()
            || patch.format.is_some();
        // Box size and padding are in camera pixels; unless the patch sets
        // them, keep them covering the same part of the picture.
        let keep_processor = patch.processor.is_none();

        if !respawn {
            return self.mutate(|inner| {
                let (_, next) = inner.plan_capture_update(id, &patch)?;
                if let Some(slot) = inner.captures.get(id) {
                    if let Some(processor) = patch.processor {
                        let _ = slot
                            .commands
                            .send(CaptureCommand::UpdateProcessor(processor));
                    }
                    if let Some(detection) = patch.detection {
                        let _ = slot.commands.send(CaptureCommand::UpdateSignal(detection));
                    }
                }
                inner.commit_capture(id, next);
                Ok(())
            });
        }

        let (current, mut next, old_slot) = {
            let mut inner = self.lock()?;
            let (current, next) = inner.plan_capture_update(id, &patch)?;
            let old_slot = inner.captures.remove(id);
            (current, next, old_slot)
        };
        // Idle input: nothing to restart, the next start uses the new config.
        let Some(old_slot) = old_slot else {
            if keep_processor {
                let new_size = size_of(next.resolution);
                rescale_for_resolution(&mut next, size_of(current.resolution), new_size);
            }
            return self.mutate(|inner| {
                inner.commit_capture(id, next);
                Ok(())
            });
        };
        let old_size = old_slot
            .results
            .active_format()
            .map(|f| (f.width, f.height))
            .or(size_of(current.resolution));
        // Release the old camera before opening (possibly the same) device again.
        drop(old_slot);

        match start_capture(&next, false, &self.frames) {
            Ok(slot) => {
                let new_size = slot
                    .results
                    .active_format()
                    .map(|f| (f.width, f.height))
                    .or(size_of(next.resolution));
                if keep_processor && rescale_for_resolution(&mut next, old_size, new_size) {
                    let _ = slot
                        .commands
                        .send(CaptureCommand::UpdateProcessor(next.processor.clone()));
                }
                self.mutate(|inner| {
                    inner.captures.insert(id.to_string(), slot);
                    inner.commit_capture(id, next);
                    Ok(())
                })
            }
            Err(err) => {
                match start_capture(&current, true, &self.frames) {
                    Ok(slot) => {
                        self.lock()?.captures.insert(id.to_string(), slot);
                    }
                    Err(restore_err) => {
                        eprintln!("failed to restart capture '{id}' after error: {restore_err}")
                    }
                }
                Err(err)
            }
        }
    }

    pub fn add_device(&self, config: DeviceConfig) -> AppResult<()> {
        self.mutate(|inner| inner.add_device(config))
    }

    /// A page showing this input's live picture asks for it to run. Each call
    /// keeps it running for [`WATCH_LEASE`]; the page renews it while open.
    pub fn watch_capture(&self, id: &str) -> AppResult<CaptureView> {
        let mut inner = self.lock()?;
        let view = inner.capture_view(id)?;
        inner
            .watchers
            .insert(id.to_string(), Instant::now() + WATCH_LEASE);
        Ok(view)
    }

    /// Start the captures something needs and stop the ones nothing has
    /// needed for [`IDLE_GRACE`]. Called a few times a second from its own
    /// thread; opening a camera happens with the state lock released.
    pub fn reconcile_captures(&self) -> AppResult<()> {
        self.reconcile_captures_at(Instant::now())
    }

    pub fn reconcile_captures_at(&self, now: Instant) -> AppResult<()> {
        let _ops = self.lock_capture_ops()?;
        let (to_start, stopped) = {
            let mut inner = self.lock()?;
            let (to_start, to_stop) = inner.plan_captures(now);
            let stopped: Vec<(String, CaptureSlot)> = to_stop
                .into_iter()
                .filter_map(|id| inner.captures.remove(&id).map(|slot| (id, slot)))
                .collect();
            (to_start, stopped)
        };
        for (id, slot) in stopped {
            println!("capture '{id}': no longer needed, stopping");
            drop(slot); // Joins the thread and closes the camera.
        }
        for config in to_start {
            println!("capture '{}': needed, starting", config.id);
            // A missing camera keeps retrying in the background (e.g. the
            // capture card is plugged in later) for as long as it's needed.
            match start_capture(&config, true, &self.frames) {
                Ok(slot) => {
                    self.lock()?.captures.insert(config.id.clone(), slot);
                }
                Err(err) => eprintln!("failed to start capture '{}': {err}", config.id),
            }
        }
        Ok(())
    }

    pub fn create_device(&self, request: CreateDeviceRequest) -> AppResult<DeviceView> {
        let config = request.into_config();
        let id = config.id.clone();
        self.add_device(config)?;
        self.device_view(&id)
    }

    pub fn list_devices(&self) -> AppResult<Vec<DeviceView>> {
        Ok(self.lock()?.list_devices())
    }

    pub fn device_view(&self, id: &str) -> AppResult<DeviceView> {
        self.lock()?.device_view(id)
    }

    pub fn remove_device(&self, id: &str) -> AppResult<()> {
        self.mutate(|inner| inner.remove_device(id))
    }

    pub fn update_device(&self, id: &str, patch: DevicePatch) -> AppResult<DeviceView> {
        self.mutate(|inner| {
            inner.update_device(id, patch)?;
            inner.device_view(id)
        })
    }

    pub fn preview(&self, id: &str, kind: PreviewKind) -> AppResult<DeviceView> {
        self.lock()?.preview(id, kind)?;
        self.device_view(id)
    }

    pub fn add_source(&self, device_id: &str, source: SourceConfig) -> AppResult<()> {
        self.mutate(|inner| inner.add_source(device_id, source))
    }

    pub fn remove_source(&self, device_id: &str, source_id: &str) -> AppResult<()> {
        self.mutate(|inner| inner.remove_source(device_id, source_id))
    }

    pub fn select_source(&self, device_id: &str, source_id: &str) -> AppResult<()> {
        self.update_device(
            device_id,
            DevicePatch {
                selected_source: Some(source_id.to_string()),
                ..DevicePatch::default()
            },
        )
        .map(|_| ())
    }

    pub fn set_control_mode(&self, device_id: &str, mode: ControlMode) -> AppResult<()> {
        self.lock()?.set_control_mode(device_id, mode)
    }

    pub fn set_led(&self, device_id: &str, index: usize, color: Rgb<u8>) -> AppResult<()> {
        self.lock()?.set_led(device_id, index, color)
    }

    pub fn set_pixels(&self, device_id: &str, colors: &[Rgb<u8>]) -> AppResult<()> {
        self.lock()?.set_pixels(device_id, colors)
    }

    pub fn device_pixels(&self, id: &str) -> AppResult<Vec<Rgb<u8>>> {
        self.lock()?.device_pixels(id)
    }

    pub fn capture_samples(&self, id: &str) -> AppResult<CaptureSnapshot> {
        self.lock()?.capture_samples(id)
    }

    /// Cameras the OS reports, each with the capture that uses it (if any).
    /// Probing runs without the state lock.
    pub fn list_cameras(&self) -> AppResult<Vec<CameraView>> {
        let detected = web_capture::detect_cameras()
            .map_err(|err| AppError::Capture(format!("could not list cameras: {err}")))?;
        let detected_for_match = detected.clone();
        let inner = self.lock()?;
        Ok(detected
            .into_iter()
            .map(|camera| CameraView {
                capture_id: inner
                    .config
                    .captures
                    .iter()
                    .find(|c| match &c.camera_name {
                        Some(name) => {
                            web_capture::pick_camera(&detected_for_match, name, c.camera_index)
                                == Some(camera.index)
                        }
                        None => c.camera_index == camera.index,
                    })
                    .map(|c| c.id.clone()),
                index: camera.index,
                name: camera.name,
                description: camera.description,
            })
            .collect())
    }

    pub fn list_captures(&self) -> AppResult<Vec<CaptureView>> {
        Ok(self.lock()?.list_captures())
    }

    pub fn capture_view(&self, id: &str) -> AppResult<CaptureView> {
        self.lock()?.capture_view(id)
    }

    /// Formats the input's camera offers. A running input reports what its
    /// camera listed when it opened; an idle one is opened briefly to ask
    /// (slow, so call off the async runtime).
    pub fn capture_formats(&self, id: &str) -> AppResult<Vec<CaptureFormat>> {
        // `capture_ops` stops the input starting (and opening the same
        // camera) while we probe it.
        let _ops = self.lock_capture_ops()?;
        let (camera_index, camera_name) = {
            let inner = self.lock()?;
            let capture = inner
                .config
                .capture(id)
                .ok_or_else(|| AppError::NotFound(format!("capture '{id}' not found")))?;
            if let Some(slot) = inner.captures.get(id) {
                return Ok(slot.results.formats());
            }
            // The companion reports its size once connected; nothing to probe.
            if !capture.input.is_camera() {
                return Ok(Vec::new());
            }
            (capture.camera_index, capture.camera_name.clone())
        };
        web_capture::probe_formats(camera_index, camera_name.as_deref())
            .map_err(|err| AppError::Capture(format!("could not read camera formats: {err}")))
    }

    /// Average ~1 s of raw frames from the capture into a new no-signal
    /// fingerprint and save it. Waits for the capture thread with no locks
    /// held; the render loop keeps running.
    pub fn learn_fingerprint(&self, id: &str, name: Option<String>) -> AppResult<CaptureView> {
        let (commands, fps) = {
            let inner = self.lock()?;
            let capture = inner
                .config
                .capture(id)
                .ok_or_else(|| AppError::NotFound(format!("capture '{id}' not found")))?;
            if capture.detection.no_signal_fingerprints.len() >= MAX_FINGERPRINTS {
                return Err(AppError::Conflict(format!(
                    "capture '{id}' already has {MAX_FINGERPRINTS} fingerprints"
                )));
            }
            let slot = inner
                .captures
                .get(id)
                .ok_or_else(|| AppError::Conflict(format!("capture '{id}' is not running")))?;
            (slot.commands.clone(), capture.fps)
        };

        let (reply, result) = mpsc::channel();
        commands
            .send(CaptureCommand::LearnFingerprint(LearnRequest {
                frames: fps.clamp(10, 30),
                timeout: Duration::from_millis(2000),
                reply,
            }))
            .map_err(|_| AppError::Conflict(format!("capture '{id}' is not running")))?;
        let mut fingerprint = result
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| AppError::Capture("timed out waiting for frames".into()))?
            .map_err(AppError::Conflict)?;

        let _ops = self.lock_capture_ops()?;
        self.mutate(|inner| {
            let capture = inner
                .config
                .capture_mut(id)
                .ok_or_else(|| AppError::NotFound(format!("capture '{id}' not found")))?;
            let list = &mut capture.detection.no_signal_fingerprints;
            if list.len() >= MAX_FINGERPRINTS {
                return Err(AppError::Conflict(format!(
                    "capture '{id}' already has {MAX_FINGERPRINTS} fingerprints"
                )));
            }
            fingerprint.name = name
                .map(|n| n.trim().to_string())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| format!("No signal {}", list.len() + 1));
            list.push(fingerprint);
            inner.push_detection(id);
            inner.mark_dirty();
            inner.capture_view(id)
        })
    }

    pub fn delete_fingerprint(&self, id: &str, index: usize) -> AppResult<CaptureView> {
        let _ops = self.lock_capture_ops()?;
        self.mutate(|inner| {
            let capture = inner
                .config
                .capture_mut(id)
                .ok_or_else(|| AppError::NotFound(format!("capture '{id}' not found")))?;
            let list = &mut capture.detection.no_signal_fingerprints;
            if index >= list.len() {
                return Err(AppError::NotFound(format!(
                    "fingerprint {index} not found on capture '{id}'"
                )));
            }
            list.remove(index);
            inner.push_detection(id);
            inner.mark_dirty();
            inner.capture_view(id)
        })
    }

    pub fn list_assets(&self) -> AppResult<Vec<AssetInfo>> {
        Ok(animation_assets::list(&self.lock()?.assets))
    }

    /// Validate, store and cache a PNG animation (replacing one of the same name).
    pub fn upload_asset(&self, raw_name: &str, bytes: &[u8]) -> AppResult<AssetInfo> {
        let name = animation_assets::sanitize_name(raw_name).ok_or_else(|| {
            AppError::Invalid("name must contain at least one of a-z 0-9 _ -".into())
        })?;
        let image = animation_assets::decode_png(bytes)?;
        let info = AssetInfo {
            name: name.clone(),
            width: image.width,
            height: image.height,
        };
        let _ops = self.asset_ops.lock().map_err(|_| AppError::Poisoned)?;
        let dir = self.lock()?.assets_dir.clone();
        animation_assets::write_asset(&dir, &name, bytes)?;
        self.lock()?.assets.insert(name, Arc::new(image));
        Ok(info)
    }

    pub fn delete_asset(&self, raw_name: &str) -> AppResult<()> {
        let not_found = || AppError::NotFound(format!("animation '{raw_name}' not found"));
        let name = animation_assets::sanitize_name(raw_name).ok_or_else(not_found)?;
        let _ops = self.asset_ops.lock().map_err(|_| AppError::Poisoned)?;
        let dir = {
            let inner = self.lock()?;
            if !inner.assets.contains_key(&name) {
                return Err(not_found());
            }
            inner.assets_dir.clone()
        };
        animation_assets::delete_asset(&dir, &name)?;
        self.lock()?.assets.remove(&name);
        Ok(())
    }

    pub fn on_pi(&self) -> AppResult<bool> {
        Ok(self.lock()?.on_pi)
    }

    /// Turn the LEDs off and release the output hardware before the process
    /// exits or re-executes. Dropping the strips drops their outputs, which
    /// blanks them and finalises rpi_ws281x (leaving its DMA running after
    /// exit is unsafe). Config is written on every change, so nothing else
    /// needs flushing.
    pub fn shutdown(&self) {
        match self.inner.lock() {
            Ok(mut inner) => inner.devices.clear(),
            Err(poisoned) => poisoned.into_inner().devices.clear(),
        }
    }
}

impl Inner {
    /// Record that `config` changed. The caller (via [`AppState::mutate`])
    /// writes it to disk after releasing the lock.
    fn mark_dirty(&mut self) {
        self.config_version += 1;
    }

    fn pending_save(&self) -> PendingSave {
        PendingSave {
            version: self.config_version,
            path: self.config_path.clone(),
            config: self.config.clone(),
        }
    }

    /// Captures something needs right now: the input of every powered
    /// device whose selected source syncs from a capture, plus any a page is
    /// watching.
    fn wanted_captures(&self, now: Instant) -> HashSet<String> {
        let mut wanted: HashSet<String> = self
            .config
            .devices
            .iter()
            .filter(|device| device.powered)
            .filter_map(|device| match device.selected() {
                Some(SourceConfig::Capture { capture_id, .. }) => Some(capture_id.clone()),
                _ => None,
            })
            .collect();
        wanted.extend(
            self.watchers
                .iter()
                .filter(|(_, until)| **until > now)
                .map(|(id, _)| id.clone()),
        );
        wanted
    }

    /// Which captures to start (configs) and which running ones to stop (ids).
    fn plan_captures(&mut self, now: Instant) -> (Vec<CaptureConfig>, Vec<String>) {
        self.watchers.retain(|_, until| *until > now);
        let wanted = self.wanted_captures(now);
        let to_start = self
            .config
            .captures
            .iter()
            .filter(|c| wanted.contains(&c.id) && !self.captures.contains_key(&c.id))
            .cloned()
            .collect();
        let configured: HashSet<&str> =
            self.config.captures.iter().map(|c| c.id.as_str()).collect();
        let to_stop = idle_captures(
            self.captures
                .keys()
                .filter(|id| configured.contains(id.as_str())),
            &wanted,
            &mut self.idle_since,
            now,
        );
        (to_start, to_stop)
    }

    fn tick(&mut self, now: Instant) {
        let results: HashMap<String, CaptureResults> = self
            .captures
            .iter()
            .map(|(id, slot)| (id.clone(), slot.results.clone()))
            .collect();
        let ctx = TickContext {
            now,
            captures: &results,
            assets: &self.assets,
        };
        for strip in self.devices.values_mut() {
            strip.tick(&ctx);
        }
    }

    /// Send a capture's current detection config to its thread.
    fn push_detection(&self, id: &str) {
        if let (Some(capture), Some(slot)) = (self.config.capture(id), self.captures.get(id)) {
            let _ = slot
                .commands
                .send(CaptureCommand::UpdateSignal(capture.detection.clone()));
        }
    }

    fn snapshot(&self) -> AppSnapshot {
        let devices = self
            .devices
            .iter()
            .map(|(id, strip)| {
                (
                    id.clone(),
                    DeviceSnapshot {
                        pixels: strip.pixels().iter().map(|pixel| pixel.0).collect(),
                        control_mode: strip.control_mode(),
                    },
                )
            })
            .collect();

        let captures = self
            .config
            .captures
            .iter()
            .map(|capture| (capture.id.clone(), self.capture_snapshot(capture)))
            .collect();

        AppSnapshot {
            config: self.config.clone(),
            on_pi: self.on_pi,
            devices,
            captures,
        }
    }

    fn spawn_device(&mut self, config: &DeviceConfig) -> AppResult<()> {
        config.validate_sources()?;
        let strip = LedStrip::new(config.clone(), self.on_pi);
        self.devices.insert(config.id.clone(), strip);
        Ok(())
    }

    fn drop_device_runtime(&mut self, id: &str) {
        if let Some(mut strip) = self.devices.remove(id) {
            strip.blackout();
        }
    }

    fn used_camera_indexes(&self, except: Option<&str>) -> Vec<u32> {
        self.config
            .captures
            .iter()
            .filter(|capture| except != Some(capture.id.as_str()) && capture.input.is_camera())
            .map(|capture| capture.camera_index)
            .collect()
    }

    fn used_pins(&self, except_device: Option<&str>) -> Vec<u8> {
        self.config
            .devices
            .iter()
            .filter(|device| except_device != Some(device.id.as_str()))
            .flat_map(|device| device.gpio_pins())
            .collect()
    }

    fn ensure_unique_capture(&self, config: &CaptureConfig, except: Option<&str>) -> AppResult<()> {
        config.validate()?;
        if except != Some(config.id.as_str())
            && self
                .config
                .captures
                .iter()
                .any(|capture| capture.id == config.id)
        {
            return Err(AppError::Conflict(format!(
                "capture '{}' already exists",
                config.id
            )));
        }
        match &config.input {
            CaptureInput::Camera => {
                if self
                    .used_camera_indexes(except)
                    .contains(&config.camera_index)
                {
                    return Err(AppError::Conflict(format!(
                        "camera_index {} is already in use",
                        config.camera_index
                    )));
                }
            }
            CaptureInput::UsbLink { port, .. } => {
                let taken = self.config.captures.iter().any(|capture| {
                    except != Some(capture.id.as_str())
                        && matches!(&capture.input, CaptureInput::UsbLink { port: p, .. } if p == port)
                });
                if taken {
                    return Err(AppError::Conflict(format!(
                        "USB link port {port} is already used by another input"
                    )));
                }
            }
        }
        Ok(())
    }

    fn ensure_unique_device(&self, config: &DeviceConfig, except: Option<&str>) -> AppResult<()> {
        if except != Some(config.id.as_str())
            && self
                .config
                .devices
                .iter()
                .any(|device| device.id == config.id)
        {
            return Err(AppError::Conflict(format!(
                "device '{}' already exists",
                config.id
            )));
        }
        config.validate_hardware()?;
        let used = self.used_pins(except);
        for pin in config.gpio_pins() {
            if used.contains(&pin) {
                return Err(AppError::Conflict(format!(
                    "GPIO pin {pin} is already in use"
                )));
            }
        }
        check_peripheral_conflicts(
            config,
            self.config
                .devices
                .iter()
                .filter(|device| except != Some(device.id.as_str())),
        )
    }

    /// Validate a capture patch and return `(current, next)` configs. Does not
    /// change anything.
    fn plan_capture_update(
        &self,
        id: &str,
        patch: &CapturePatch,
    ) -> AppResult<(CaptureConfig, CaptureConfig)> {
        let current = self
            .config
            .capture(id)
            .cloned()
            .ok_or_else(|| AppError::NotFound(format!("capture '{id}' not found")))?;
        let mut next = current.clone();
        if let Some(input) = &patch.input {
            next.input = input.clone();
        }
        if let Some(camera_index) = patch.camera_index {
            next.camera_index = camera_index;
            next.camera_name = patch.camera_name.clone();
        } else if let Some(camera_name) = &patch.camera_name {
            next.camera_name = Some(camera_name.clone());
        }
        if let Some(fps) = patch.fps {
            next.fps = fps;
        }
        if let Some(resolution) = patch.resolution {
            next.resolution = resolution;
        }
        if let Some(format) = patch.format {
            next.format = format;
        }
        if let Some(processor) = patch.processor.clone() {
            next.processor = processor;
        }
        if let Some(detection) = patch.detection.clone() {
            next.detection = detection;
        }
        self.ensure_unique_capture(&next, Some(id))?;
        Ok((current, next))
    }

    fn commit_capture(&mut self, id: &str, next: CaptureConfig) {
        if let Some(existing) = self.config.capture_mut(id) {
            *existing = next;
        }
        self.mark_dirty();
    }

    fn add_device(&mut self, config: DeviceConfig) -> AppResult<()> {
        config.validate_sources()?;
        self.ensure_unique_device(&config, None)?;
        self.spawn_device(&config)?;
        self.config.devices.push(config);
        self.mark_dirty();
        Ok(())
    }

    fn remove_device(&mut self, id: &str) -> AppResult<()> {
        if self.config.device(id).is_none() {
            return Err(AppError::NotFound(format!("device '{id}' not found")));
        }
        self.drop_device_runtime(id);
        self.config.devices.retain(|device| device.id != id);
        self.mark_dirty();
        Ok(())
    }

    fn update_device(&mut self, id: &str, patch: DevicePatch) -> AppResult<()> {
        let current = self
            .config
            .device(id)
            .cloned()
            .ok_or_else(|| AppError::NotFound(format!("device '{id}' not found")))?;

        let hardware_change = patch.changes_hardware();
        let mut next = current.clone();
        if let Some(name) = patch.name {
            next.name = name;
        }
        if let Some(brightness) = patch.brightness {
            next.brightness = brightness;
        }
        if let Some(powered) = patch.powered {
            next.powered = powered;
        }
        if let Some(sources) = patch.sources {
            next.sources = sources;
            if next.source(&next.selected_source).is_none() {
                next.selected_source = next
                    .sources
                    .first()
                    .map(|source| source.id().to_string())
                    .unwrap_or_default();
            }
        }
        if let Some(selected_source) = patch.selected_source {
            if next.source(&selected_source).is_none() {
                return Err(AppError::Invalid(format!(
                    "selected_source '{selected_source}' not found on device '{id}'"
                )));
            }
            next.selected_source = selected_source;
        }
        if let Some(device_type) = patch.device_type {
            next.device_type = device_type;
        }
        if let Some(pin) = patch.pin {
            next.pin = Some(pin);
        }
        if let Some(pins) = patch.pins {
            next.pins = Some(pins);
        }
        if let Some(led_count) = patch.led_count {
            next.led_count = Some(led_count);
        }
        if let Some(protocol) = patch.protocol {
            next.protocol = protocol;
        }
        if let Some(icon) = patch.icon {
            next.icon = icon;
        }
        if let Some(smoothing) = patch.smoothing {
            next.smoothing = smoothing;
        }
        if let Some(gamma) = patch.gamma {
            next.gamma = gamma;
        }
        // Drop references to removed sources and track the last ambient
        // source; an explicit `no_video` is then validated strictly.
        next.reconcile_source_refs();
        if let Some(no_video) = patch.no_video {
            next.no_video = no_video;
        }
        next.validate_sources()?;
        self.ensure_unique_device(&next, Some(id))?;

        if hardware_change {
            self.drop_device_runtime(id);
            self.spawn_device(&next)?;
        } else if let Some(strip) = self.devices.get_mut(id) {
            strip.config = next.clone();
            strip.resize_if_needed();
        }

        if let Some(existing) = self.config.device_mut(id) {
            *existing = next;
        }
        self.mark_dirty();
        Ok(())
    }

    fn add_source(&mut self, device_id: &str, source: SourceConfig) -> AppResult<()> {
        let device = self
            .config
            .device(device_id)
            .cloned()
            .ok_or_else(|| AppError::NotFound(format!("device '{device_id}' not found")))?;
        if device.source(source.id()).is_some() {
            return Err(AppError::Conflict(format!(
                "source '{}' already exists on device '{device_id}'",
                source.id()
            )));
        }
        let mut sources = device.sources.clone();
        sources.push(source);
        self.update_device(
            device_id,
            DevicePatch {
                sources: Some(sources),
                ..DevicePatch::default()
            },
        )
    }

    fn remove_source(&mut self, device_id: &str, source_id: &str) -> AppResult<()> {
        let device = self
            .config
            .device(device_id)
            .cloned()
            .ok_or_else(|| AppError::NotFound(format!("device '{device_id}' not found")))?;
        if device.source(source_id).is_none() {
            return Err(AppError::NotFound(format!(
                "source '{source_id}' not found on device '{device_id}'"
            )));
        }
        let sources: Vec<_> = device
            .sources
            .into_iter()
            .filter(|source| source.id() != source_id)
            .collect();
        self.update_device(
            device_id,
            DevicePatch {
                sources: Some(sources),
                ..DevicePatch::default()
            },
        )
    }

    fn set_control_mode(&mut self, device_id: &str, mode: ControlMode) -> AppResult<()> {
        let strip = self
            .devices
            .get_mut(device_id)
            .ok_or_else(|| AppError::NotFound(format!("device '{device_id}' not found")))?;
        strip.set_control_mode(mode);
        Ok(())
    }

    fn set_led(&mut self, device_id: &str, index: usize, color: Rgb<u8>) -> AppResult<()> {
        let strip = self
            .devices
            .get_mut(device_id)
            .ok_or_else(|| AppError::NotFound(format!("device '{device_id}' not found")))?;
        strip.set_led(index, color);
        Ok(())
    }

    fn set_pixels(&mut self, device_id: &str, colors: &[Rgb<u8>]) -> AppResult<()> {
        let strip = self
            .devices
            .get_mut(device_id)
            .ok_or_else(|| AppError::NotFound(format!("device '{device_id}' not found")))?;
        strip.set_pixels(colors);
        Ok(())
    }

    fn device_pixels(&self, id: &str) -> AppResult<Vec<Rgb<u8>>> {
        let strip = self
            .devices
            .get(id)
            .ok_or_else(|| AppError::NotFound(format!("device '{id}' not found")))?;
        Ok(strip.pixels().to_vec())
    }

    fn capture_snapshot(&self, capture: &CaptureConfig) -> CaptureSnapshot {
        let slot = self.captures.get(&capture.id);
        let frame = slot.and_then(|slot| slot.results.latest());
        let now = Instant::now();
        CaptureSnapshot {
            layout: frame.as_ref().map(|f| f.layout).unwrap_or_else(|| {
                SampleLayout::from_iterations(
                    capture.processor.iterations.x,
                    capture.processor.iterations.y,
                )
            }),
            samples: frame.map(|f| f.samples.iter().map(|pixel| pixel.0).collect()),
            running: slot.is_some(),
            live: slot.is_some_and(|slot| slot.results.camera_open()),
            signal: slot
                .map(|slot| SignalView::from_status(slot.results.signal_at(now), now))
                .unwrap_or_else(SignalView::not_running),
        }
    }

    fn capture_samples(&self, id: &str) -> AppResult<CaptureSnapshot> {
        let capture = self
            .config
            .capture(id)
            .ok_or_else(|| AppError::NotFound(format!("capture '{id}' not found")))?;
        Ok(self.capture_snapshot(capture))
    }

    fn list_captures(&self) -> Vec<CaptureView> {
        self.config
            .captures
            .iter()
            .map(|capture| self.to_capture_view(capture))
            .collect()
    }

    fn capture_view(&self, id: &str) -> AppResult<CaptureView> {
        let capture = self
            .config
            .capture(id)
            .ok_or_else(|| AppError::NotFound(format!("capture '{id}' not found")))?;
        Ok(self.to_capture_view(capture))
    }

    fn to_capture_view(&self, capture: &CaptureConfig) -> CaptureView {
        let slot = self.captures.get(&capture.id);
        let now = Instant::now();
        CaptureView {
            config: capture.clone(),
            running: slot.is_some(),
            live: slot.is_some_and(|slot| slot.results.camera_open()),
            layout: slot
                .and_then(|slot| slot.results.latest())
                .map(|frame| frame.layout)
                .unwrap_or_else(|| {
                    SampleLayout::from_iterations(
                        capture.processor.iterations.x,
                        capture.processor.iterations.y,
                    )
                }),
            signal: slot
                .map(|slot| SignalView::from_status(slot.results.signal_at(now), now))
                .unwrap_or_else(SignalView::not_running),
            active_format: slot.and_then(|slot| slot.results.active_format()),
            displays: slot
                .map(|slot| slot.results.link_displays())
                .unwrap_or_default(),
        }
    }

    fn list_devices(&self) -> Vec<DeviceView> {
        self.config
            .devices
            .iter()
            .map(|device| self.to_device_view(device))
            .collect()
    }

    fn device_view(&self, id: &str) -> AppResult<DeviceView> {
        let device = self
            .config
            .device(id)
            .ok_or_else(|| AppError::NotFound(format!("device '{id}' not found")))?;
        Ok(self.to_device_view(device))
    }

    fn to_device_view(&self, device: &DeviceConfig) -> DeviceView {
        let strip = self.devices.get(&device.id);
        DeviceView {
            id: device.id.clone(),
            name: device.name.clone(),
            device_type: device.device_type,
            protocol: device.protocol,
            pin: device.pin,
            pins: device.pins,
            led_count: device.pixel_count() as u32,
            brightness: device.brightness,
            powered: device.powered,
            icon: device.icon.clone(),
            selected_source: device.selected_source.clone(),
            sources: device.sources.clone(),
            control_mode: strip.map(|strip| strip.control_mode()).unwrap_or_default(),
            connected: strip.is_some(),
            no_video: device.no_video.clone(),
            last_ambient_source: device.last_ambient_source.clone(),
            smoothing: device.smoothing,
            gamma: device.gamma,
            playback: strip.map(|strip| {
                let (state, since, source) = strip.playback();
                PlaybackView {
                    state,
                    since_ms: Instant::now().saturating_duration_since(since).as_millis() as u64,
                    source_id: source.map(str::to_string),
                }
            }),
        }
    }

    fn preview(&mut self, id: &str, kind: PreviewKind) -> AppResult<()> {
        let strip = self
            .devices
            .get_mut(id)
            .ok_or_else(|| AppError::NotFound(format!("device '{id}' not found")))?;
        match kind {
            PreviewKind::FillWhite => strip.fill(Rgb([255, 255, 255])),
            PreviewKind::Orientation => {
                strip.fill(Rgb([0, 0, 0]));
                let n = strip.pixels().len();
                if n >= 1 {
                    strip.set_led(n - 1, Rgb([255, 255, 255]));
                }
                if n >= 2 {
                    strip.set_led(n - 2, Rgb([0, 0, 255]));
                }
            }
        }
        Ok(())
    }
}

fn size_of(resolution: Option<crate::config::CaptureResolution>) -> Option<(u32, u32)> {
    resolution.map(|r| (r.width, r.height))
}

/// Scale `capture`'s box size and padding from one camera resolution to
/// another so they cover the same part of the picture. Returns whether
/// anything changed.
fn rescale_for_resolution(
    capture: &mut CaptureConfig,
    from: Option<(u32, u32)>,
    to: Option<(u32, u32)>,
) -> bool {
    let (Some(from), Some(to)) = (from, to) else {
        return false;
    };
    if from == to || from.0 == 0 || from.1 == 0 {
        return false;
    }
    let (fx, fy) = (to.0 as f64 / from.0 as f64, to.1 as f64 / from.1 as f64);
    let scale =
        |v: i32, f: f64, min: i32, max: i32| ((v as f64 * f).round() as i32).clamp(min, max);
    let p = &mut capture.processor;
    // Same bounds the input settings page accepts.
    p.sample_size.x = scale(p.sample_size.x, fx, 1, 500);
    p.sample_size.y = scale(p.sample_size.y, fy, 1, 500);
    p.padding.x = scale(p.padding.x, fx, 0, 1000);
    p.padding.y = scale(p.padding.y, fy, 0, 1000);
    true
}

/// Open a camera and start its capture thread. Slow (opens hardware), so never
/// call this while holding the state lock.
///
/// With `keep_retrying`, a camera that can't be opened yet still gets a
/// capture thread that retries in the background (signal reads `stale`).
/// Running captures that nothing has wanted for [`IDLE_GRACE`]. Tracks when
/// each one stopped being wanted in `idle_since`.
fn idle_captures<'a>(
    running: impl Iterator<Item = &'a String>,
    wanted: &HashSet<String>,
    idle_since: &mut HashMap<String, Instant>,
    now: Instant,
) -> Vec<String> {
    let running: Vec<&String> = running.collect();
    idle_since.retain(|id, _| !wanted.contains(id) && running.contains(&id));
    running
        .into_iter()
        .filter(|id| !wanted.contains(*id))
        .filter(|id| {
            let since = *idle_since.entry((*id).clone()).or_insert(now);
            now.saturating_duration_since(since) >= IDLE_GRACE
        })
        .cloned()
        .collect()
}

fn start_capture(
    config: &CaptureConfig,
    keep_retrying: bool,
    frames: &FrameSignal,
) -> AppResult<CaptureSlot> {
    if let CaptureInput::UsbLink { port, display } = &config.input {
        let settings = web_capture::link::LinkSettings {
            id: config.id.clone(),
            port: port.clone(),
            display: display.clone(),
            fps: config.fps,
            resolution: config.resolution,
            processor: config.processor.clone(),
            detection: config.detection.clone(),
        };
        return web_capture::link::start(settings, keep_retrying, frames.clone())
            .map_err(AppError::Capture);
    }
    let processor = FrameProcessor::from_config(&config.processor);
    WebCapture::start(
        &config.id,
        config.camera_index,
        config.camera_name.clone(),
        config.fps,
        config.resolution,
        config.format,
        processor,
        config.detection.clone(),
        keep_retrying,
        frames.clone(),
    )
    .map_err(|err| AppError::Capture(err.to_string()))
}

pub fn load_state(path: &Path) -> AppResult<AppState> {
    let config = AppConfig::load_or_create(path)?;
    AppState::from_config(path.to_path_buf(), config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn box_size_follows_a_resolution_change() {
        let mut capture = AppConfig::sample().captures.remove(0);
        capture.processor.sample_size = crate::config::Xy { x: 40, y: 40 };
        capture.processor.padding = crate::config::Xy { x: 10, y: 0 };
        assert!(!rescale_for_resolution(
            &mut capture,
            None,
            Some((640, 360))
        ));
        assert!(!rescale_for_resolution(
            &mut capture,
            Some((640, 360)),
            Some((640, 360))
        ));
        assert!(rescale_for_resolution(
            &mut capture,
            Some((1920, 1080)),
            Some((640, 360))
        ));
        assert_eq!(
            (
                capture.processor.sample_size.x,
                capture.processor.sample_size.y
            ),
            (13, 13)
        );
        assert_eq!(
            (capture.processor.padding.x, capture.processor.padding.y),
            (3, 0)
        );
    }

    #[test]
    fn resolution_patch_tells_missing_from_null() {
        let p: CapturePatch = serde_json::from_str("{}").unwrap();
        assert_eq!(p.resolution, None);
        let p: CapturePatch = serde_json::from_str(r#"{"resolution":null}"#).unwrap();
        assert_eq!(p.resolution, Some(None));
        let p: CapturePatch =
            serde_json::from_str(r#"{"resolution":{"width":640,"height":360}}"#).unwrap();
        assert_eq!(
            p.resolution,
            Some(Some(crate::config::CaptureResolution {
                width: 640,
                height: 360
            }))
        );
    }
    use crate::config::{AppConfig, DeviceConfig, DeviceKind, DevicePatch, SourceConfig};
    use crate::device::strip::ControlMode;
    use image::Rgb;
    use std::time::{SystemTime, UNIX_EPOCH};

    /// `<unique temp dir>/config.json` (the dir also gets an `animations/`).
    fn temp_config_path() -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // Tests run in parallel; the counter keeps paths unique even when two
        // tests read the same timestamp.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("ambi-pi-config-{}-{nanos}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("config.json")
    }

    fn cleanup(path: &Path) {
        if let Some(dir) = path.parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    fn test_state() -> (AppState, PathBuf) {
        let path = temp_config_path();
        let mut config = AppConfig::sample();
        config.captures.clear();
        config.save(&path).unwrap();
        let state = AppState::from_config(path.clone(), config).unwrap();
        (state, path)
    }

    /// Sample config (input "tv", strip-1 syncing from it), nothing started.
    fn sample_state() -> (AppState, PathBuf) {
        let path = temp_config_path();
        let config = AppConfig::sample();
        config.save(&path).unwrap();
        let state = AppState::from_config(path.clone(), config).unwrap();
        (state, path)
    }

    fn planned_starts(state: &AppState, now: Instant) -> Vec<String> {
        let (start, _) = state.lock().unwrap().plan_captures(now);
        start.into_iter().map(|c| c.id).collect()
    }

    #[test]
    fn captures_start_only_when_a_device_syncs_from_them() {
        let (state, path) = sample_state();
        let now = Instant::now();
        assert!(
            state.lock().unwrap().captures.is_empty(),
            "nothing opens a camera at startup"
        );
        assert_eq!(planned_starts(&state, now), vec!["tv".to_string()]);

        state.select_source("strip-1", "solid-red").unwrap();
        assert!(
            planned_starts(&state, now).is_empty(),
            "not the selected source"
        );

        state.select_source("strip-1", "tv-hdmi").unwrap();
        state
            .update_device(
                "strip-1",
                DevicePatch {
                    powered: Some(false),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(planned_starts(&state, now).is_empty(), "device is off");
        cleanup(&path);
    }

    #[test]
    fn watching_keeps_a_capture_wanted_for_the_lease() {
        let (state, path) = sample_state();
        state.select_source("strip-1", "solid-red").unwrap();
        let view = state.watch_capture("tv").unwrap();
        assert!(!view.running);
        let now = Instant::now();
        assert_eq!(planned_starts(&state, now), vec!["tv".to_string()]);
        assert!(planned_starts(&state, now + WATCH_LEASE + Duration::from_secs(1)).is_empty());
        assert!(matches!(
            state.watch_capture("nope"),
            Err(AppError::NotFound(_))
        ));
        cleanup(&path);
    }

    #[test]
    fn idle_captures_stop_after_the_grace_period() {
        let running = ["a".to_string(), "b".to_string()];
        let wanted: HashSet<String> = ["a".to_string()].into();
        let mut idle = HashMap::new();
        let t0 = Instant::now();
        assert!(idle_captures(running.iter(), &wanted, &mut idle, t0).is_empty());
        assert!(idle_captures(running.iter(), &wanted, &mut idle, t0 + IDLE_GRACE / 2).is_empty());
        assert_eq!(
            idle_captures(running.iter(), &wanted, &mut idle, t0 + IDLE_GRACE),
            vec!["b".to_string()]
        );
        // Wanted again before the grace ran out: the clock resets.
        let both: HashSet<String> = ["a".to_string(), "b".to_string()].into();
        idle_captures(running.iter(), &both, &mut idle, t0 + IDLE_GRACE);
        assert!(idle.is_empty());
    }

    #[test]
    fn adding_or_editing_an_idle_input_never_opens_a_camera() {
        let (state, path) = test_state();
        let mut config = AppConfig::sample().captures.remove(0);
        config.camera_index = 97; // no such camera: opening it would fail
        state.add_capture(config).unwrap();
        state
            .update_capture(
                "tv",
                CapturePatch {
                    camera_index: Some(98),
                    fps: Some(15),
                    ..Default::default()
                },
            )
            .unwrap();
        let view = state.capture_view("tv").unwrap();
        assert!(!view.running);
        assert_eq!((view.config.camera_index, view.config.fps), (98, 15));
        cleanup(&path);
    }

    #[test]
    fn update_device_patches_settings_and_manual_control() {
        let (state, path) = test_state();

        state
            .update_device(
                "strip-1",
                DevicePatch {
                    name: Some("Living room".into()),
                    brightness: Some(128),
                    ..DevicePatch::default()
                },
            )
            .unwrap();

        let snapshot = state.snapshot().unwrap();
        assert_eq!(snapshot.config.devices[0].name, "Living room");
        assert_eq!(snapshot.config.devices[0].brightness, 128);

        state.set_led("strip-1", 0, Rgb([1, 2, 3])).unwrap();
        let snapshot = state.snapshot().unwrap();
        assert_eq!(
            snapshot.devices["strip-1"].control_mode,
            ControlMode::Manual
        );
        assert_eq!(snapshot.devices["strip-1"].pixels[0], [1, 2, 3]);

        state.select_source("strip-1", "solid-red").unwrap();
        state
            .set_control_mode("strip-1", ControlMode::Follow)
            .unwrap();
        // Source changes crossfade, so look after the fade has finished.
        let now = Instant::now();
        state.tick_at(now).unwrap();
        state
            .tick_at(now + crate::device::strip::CROSSFADE)
            .unwrap();
        let pixels = state.device_pixels("strip-1").unwrap();
        assert_eq!(pixels[0], Rgb([255, 0, 0]));
        assert_eq!(pixels[119], Rgb([255, 0, 0]));

        state
            .add_device(DeviceConfig {
                id: "strip-2".into(),
                name: "Accent".into(),
                device_type: DeviceKind::Addressable,
                protocol: crate::config::LedProtocol::Ws2812b,
                pin: Some(10),
                pins: None,
                led_count: Some(10),
                brightness: 255,
                powered: true,
                icon: "tv".into(),
                selected_source: "solid-red".into(),
                sources: vec![SourceConfig::Solid {
                    id: "solid-red".into(),
                    color: [0, 255, 0],
                    mappings: vec![],
                }],
                no_video: Default::default(),
                last_ambient_source: None,
                smoothing: 0.0,
                gamma: 1.0,
            })
            .unwrap();
        assert!(
            state
                .snapshot()
                .unwrap()
                .config
                .devices
                .iter()
                .any(|d| d.id == "strip-2")
        );

        state.remove_device("strip-2").unwrap();
        assert!(
            state
                .snapshot()
                .unwrap()
                .config
                .devices
                .iter()
                .all(|d| d.id != "strip-2")
        );

        let created = state
            .create_device(crate::config::CreateDeviceRequest {
                id: Some("draft".into()),
                name: Some("Draft".into()),
                pin: 10,
                led_count: 4,
                protocol: None,
                icon: None,
                brightness: None,
                powered: None,
                sources: None,
            })
            .unwrap();
        assert_eq!(created.protocol, crate::config::LedProtocol::Ws2812b);
        assert_eq!(created.icon, "tv");
        assert!(created.connected);
        assert_eq!(created.sources[0].id(), "solid-white");

        state.preview("draft", PreviewKind::Orientation).unwrap();
        let pixels = state.device_pixels("draft").unwrap();
        assert_eq!(pixels[2], Rgb([0, 0, 255]));
        assert_eq!(pixels[3], Rgb([255, 255, 255]));
        assert_eq!(
            state.snapshot().unwrap().devices["draft"].control_mode,
            ControlMode::Manual
        );

        cleanup(&path);
    }

    #[test]
    fn concurrent_updates_leave_newest_config_on_disk() {
        let (state, path) = test_state();
        let state = std::sync::Arc::new(state);
        let handles: Vec<_> = (0..8)
            .map(|i| {
                let state = state.clone();
                std::thread::spawn(move || {
                    for j in 0..10 {
                        state
                            .update_device(
                                "strip-1",
                                DevicePatch {
                                    name: Some(format!("t{i}-{j}")),
                                    ..DevicePatch::default()
                                },
                            )
                            .unwrap();
                    }
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap();
        }
        let in_memory = state.snapshot().unwrap().config;
        let on_disk = AppConfig::load(&path).unwrap();
        assert_eq!(on_disk, in_memory);
        cleanup(&path);
    }

    #[test]
    fn stale_snapshot_never_overwrites_newer_save() {
        let (state, path) = test_state();
        let stale = state.lock().unwrap().pending_save();
        state
            .update_device(
                "strip-1",
                DevicePatch {
                    name: Some("newer".into()),
                    ..DevicePatch::default()
                },
            )
            .unwrap();
        state.flush(stale).unwrap();
        assert_eq!(AppConfig::load(&path).unwrap().devices[0].name, "newer");
        cleanup(&path);
    }

    #[test]
    fn tick_and_device_updates_run_while_a_capture_change_is_in_progress() {
        // A capture add/update holds `capture_ops` while it opens the camera.
        // That must not block the LED tick or other API calls.
        let (state, path) = test_state();
        let _camera_opening = state.lock_capture_ops().unwrap();
        state.tick().unwrap();
        state
            .update_device(
                "strip-1",
                DevicePatch {
                    brightness: Some(10),
                    ..DevicePatch::default()
                },
            )
            .unwrap();
        assert_eq!(state.snapshot().unwrap().config.devices[0].brightness, 10);
        cleanup(&path);
    }

    #[test]
    fn selecting_an_ambient_source_remembers_it_and_no_video_is_validated() {
        let (state, path) = test_state();
        state.select_source("strip-1", "solid-red").unwrap();
        state.select_source("strip-1", "tv-hdmi").unwrap();
        let view = state.device_view("strip-1").unwrap();
        assert_eq!(view.last_ambient_source.as_deref(), Some("solid-red"));

        // No-video source must exist and not be a capture.
        let bad = |id: &str| {
            state.update_device(
                "strip-1",
                DevicePatch {
                    no_video: Some(NoVideoConfig {
                        action: crate::config::NoVideoAction::Source { id: id.into() },
                        auto_off_after_secs: Some(60),
                    }),
                    ..DevicePatch::default()
                },
            )
        };
        assert!(matches!(bad("tv-hdmi"), Err(AppError::Invalid(_))));
        assert!(matches!(bad("missing"), Err(AppError::Invalid(_))));
        let view = bad("solid-red").unwrap();
        assert_eq!(view.no_video.auto_off_after_secs, Some(60));

        // Removing the referenced source resets the action instead of failing.
        state.remove_source("strip-1", "solid-red").unwrap();
        let view = state.device_view("strip-1").unwrap();
        assert_eq!(view.no_video.action, crate::config::NoVideoAction::Off);
        assert_eq!(view.last_ambient_source, None);

        // Out-of-range gamma / smoothing are rejected.
        assert!(
            state
                .update_device(
                    "strip-1",
                    DevicePatch {
                        gamma: Some(0.0),
                        ..DevicePatch::default()
                    }
                )
                .is_err()
        );
        assert!(
            state
                .update_device(
                    "strip-1",
                    DevicePatch {
                        smoothing: Some(1.0),
                        ..DevicePatch::default()
                    }
                )
                .is_err()
        );
        let on_disk = AppConfig::load(&path).unwrap();
        assert_eq!(
            on_disk.devices[0].no_video.action,
            crate::config::NoVideoAction::Off
        );
        cleanup(&path);
    }

    #[test]
    fn device_view_json_shape() {
        let (state, path) = test_state();
        state.tick().unwrap();
        let json = serde_json::to_value(state.device_view("strip-1").unwrap()).unwrap();
        assert_eq!(json["noVideo"]["action"]["kind"], "off");
        assert!(json["noVideo"]["auto_off_after_secs"].is_null());
        assert_eq!(json["gamma"], 1.0);
        assert_eq!(json["smoothing"], 0.0);
        assert!(json["lastAmbientSource"].is_null());
        // Sample device follows capture "tv", which isn't running here.
        assert_eq!(json["playback"]["state"], "no_video_fallback");
        assert!(json["playback"]["sinceMs"].is_u64());
        assert!(json["playback"]["sourceId"].is_null());
        cleanup(&path);
    }

    #[test]
    fn animation_assets_upload_list_delete() {
        let (state, path) = test_state();
        let names = |s: &AppState| {
            s.list_assets()
                .unwrap()
                .into_iter()
                .map(|a| a.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(names(&state), ["breathe", "pixels"]);
        let png = std::fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/animations/pixels.png"),
        )
        .unwrap();
        let info = state.upload_asset("My Glow!.png", &png).unwrap();
        assert_eq!(info.name, "my-glow");
        assert_eq!((info.width, info.height), (10, 10));
        assert!(
            path.parent()
                .unwrap()
                .join("animations/my-glow.png")
                .exists()
        );
        assert!(matches!(
            state.upload_asset("x", b"nope"),
            Err(AppError::Invalid(_))
        ));
        state.delete_asset("my-glow").unwrap();
        assert!(matches!(
            state.delete_asset("my-glow"),
            Err(AppError::NotFound(_))
        ));
        assert_eq!(names(&state), ["breathe", "pixels"]);
        cleanup(&path);
    }
}
