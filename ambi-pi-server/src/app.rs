use crate::config::{
    AppConfig, CaptureConfig, CapturePatch, CreateDeviceRequest, DeviceConfig, DeviceKind,
    DevicePatch, LedProtocol, RgbPins, SourceConfig, check_peripheral_conflicts,
};
use crate::device::strip::{ControlMode, LedStrip};
use crate::error::{AppError, AppResult};
use crate::frame_processing::{FrameProcessor, SampleLayout};
use crate::platform;
use crate::web_capture::{CaptureCommand, CaptureResults, CaptureSlot, WebCapture};
use image::Rgb;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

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
pub struct AppState {
    inner: Mutex<Inner>,
    capture_ops: Mutex<()>,
    saver: Mutex<SaverState>,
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
    captures: HashMap<String, CaptureSlot>,
    devices: HashMap<String, LedStrip>,
    on_pi: bool,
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
    /// Whether the camera thread is running.
    pub live: bool,
}

/// A configured capture plus its runtime status, for listing input sources.
#[derive(Debug, Clone, Serialize)]
pub struct CaptureView {
    #[serde(flatten)]
    pub config: CaptureConfig,
    pub live: bool,
    pub layout: SampleLayout,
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

        let mut inner = Inner {
            config_path,
            config: config.clone(),
            config_version: 0,
            captures: HashMap::new(),
            devices: HashMap::new(),
            on_pi,
        };

        for capture in &config.captures {
            match start_capture(capture) {
                Ok(slot) => {
                    inner.captures.insert(capture.id.clone(), slot);
                }
                Err(err) => eprintln!("failed to start capture '{}': {err}", capture.id),
            }
        }
        for device in &config.devices {
            if let Err(err) = inner.spawn_device(device) {
                eprintln!("failed to start device '{}': {err}", device.id);
            }
        }

        Ok(Self {
            inner: Mutex::new(inner),
            capture_ops: Mutex::new(()),
            saver: Mutex::new(SaverState::default()),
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
        self.lock()?.tick();
        Ok(())
    }

    pub fn snapshot(&self) -> AppResult<AppSnapshot> {
        Ok(self.lock()?.snapshot())
    }

    /// Opens the camera with the state lock released (this can take seconds),
    /// then inserts it. `capture_ops` stops another capture change from
    /// claiming the same id or camera index in the meantime.
    pub fn add_capture(&self, config: CaptureConfig) -> AppResult<()> {
        let _ops = self.lock_capture_ops()?;
        self.lock()?.ensure_unique_capture(&config, None)?;
        let slot = start_capture(&config)?;
        self.mutate(|inner| {
            inner.captures.insert(config.id.clone(), slot);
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
        let respawn = patch.camera_index.is_some() || patch.fps.is_some();

        if !respawn {
            return self.mutate(|inner| {
                let (_, next) = inner.plan_capture_update(id, &patch)?;
                if let (Some(processor), Some(slot)) = (patch.processor, inner.captures.get(id)) {
                    let _ = slot
                        .commands
                        .send(CaptureCommand::UpdateProcessor(processor));
                }
                inner.commit_capture(id, next);
                Ok(())
            });
        }

        let (current, next, old_slot) = {
            let mut inner = self.lock()?;
            let (current, next) = inner.plan_capture_update(id, &patch)?;
            let old_slot = inner.captures.remove(id);
            (current, next, old_slot)
        };
        // Release the old camera before opening (possibly the same) device again.
        drop(old_slot);

        match start_capture(&next) {
            Ok(slot) => self.mutate(|inner| {
                inner.captures.insert(id.to_string(), slot);
                inner.commit_capture(id, next);
                Ok(())
            }),
            Err(err) => {
                match start_capture(&current) {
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

    pub fn list_captures(&self) -> AppResult<Vec<CaptureView>> {
        Ok(self.lock()?.list_captures())
    }

    pub fn on_pi(&self) -> AppResult<bool> {
        Ok(self.lock()?.on_pi)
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

    fn tick(&mut self) {
        let results: HashMap<String, CaptureResults> = self
            .captures
            .iter()
            .map(|(id, slot)| (id.clone(), slot.results.clone()))
            .collect();
        for strip in self.devices.values_mut() {
            strip.tick(&results);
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
            .filter(|capture| except != Some(capture.id.as_str()))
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
        if self
            .used_camera_indexes(except)
            .contains(&config.camera_index)
        {
            return Err(AppError::Conflict(format!(
                "camera_index {} is already in use",
                config.camera_index
            )));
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
        if let Some(camera_index) = patch.camera_index {
            next.camera_index = camera_index;
        }
        if let Some(fps) = patch.fps {
            next.fps = fps;
        }
        if let Some(processor) = patch.processor.clone() {
            next.processor = processor;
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
        CaptureSnapshot {
            layout: frame.as_ref().map(|f| f.layout).unwrap_or_else(|| {
                SampleLayout::from_iterations(
                    capture.processor.iterations.x,
                    capture.processor.iterations.y,
                )
            }),
            samples: frame.map(|f| f.samples.iter().map(|pixel| pixel.0).collect()),
            live: slot.is_some(),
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
            .map(|capture| {
                let snapshot = self.capture_snapshot(capture);
                CaptureView {
                    config: capture.clone(),
                    live: snapshot.live,
                    layout: snapshot.layout,
                }
            })
            .collect()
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

/// Open a camera and start its capture thread. Slow (opens hardware), so never
/// call this while holding the state lock.
fn start_capture(config: &CaptureConfig) -> AppResult<CaptureSlot> {
    let processor = FrameProcessor::from_config(&config.processor);
    WebCapture::start(&config.id, config.camera_index, config.fps, processor)
        .map_err(|err| AppError::Capture(err.to_string()))
}

pub fn load_state(path: &Path) -> AppResult<AppState> {
    let config = AppConfig::load_or_create(path)?;
    AppState::from_config(path.to_path_buf(), config)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AppConfig, DeviceConfig, DeviceKind, DevicePatch, SourceConfig};
    use crate::device::strip::ControlMode;
    use image::Rgb;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_config_path() -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // Tests run in parallel; the counter keeps paths unique even when two
        // tests read the same timestamp.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "ambi-pi-config-{}-{nanos}-{n}.json",
            std::process::id()
        ))
    }

    fn test_state() -> (AppState, PathBuf) {
        let path = temp_config_path();
        let mut config = AppConfig::sample();
        config.captures.clear();
        config.save(&path).unwrap();
        let state = AppState::from_config(path.clone(), config).unwrap();
        (state, path)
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
        state.tick().unwrap();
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

        let _ = std::fs::remove_file(path);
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
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("json.bak"));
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
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("json.bak"));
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
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("json.bak"));
    }
}
