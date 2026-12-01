use crate::device::peripheral::{ADDRESSABLE_PINS, Ws281xPeripheral};
use crate::error::{AppError, AppResult};
pub use crate::frame_processing::edge_type::EdgeType;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub fn config_path() -> PathBuf {
    std::env::var("AMBI_PI_CONFIG")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("config.json"))
}

/// `config.json` -> `config.json.<suffix>`, in the same directory so a rename
/// stays on one filesystem (required for it to be atomic).
fn sibling_path(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".");
    name.push(suffix);
    path.with_file_name(name)
}

/// Make the rename itself durable across power loss (Unix only, best effort).
fn sync_parent_dir(path: &Path) {
    #[cfg(unix)]
    {
        let parent = match path.parent() {
            Some(p) if !p.as_os_str().is_empty() => p,
            _ => Path::new("."),
        };
        if let Ok(dir) = std::fs::File::open(parent) {
            let _ = dir.sync_all();
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct Xy<T> {
    pub x: T,
    pub y: T,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct DeadzoneConfig {
    pub threshold: i32,
    pub decrease: f32,
    pub power: f32,
}

impl Default for DeadzoneConfig {
    fn default() -> Self {
        Self {
            threshold: 70,
            decrease: 38.0,
            power: 3.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProcessorConfig {
    pub iterations: Xy<i32>,
    pub sample_size: Xy<i32>,
    pub padding: Xy<i32>,
    #[serde(default)]
    pub deadzone: DeadzoneConfig,
}

impl ProcessorConfig {
    pub fn default_tv() -> Self {
        Self {
            iterations: Xy { x: 60, y: 40 },
            sample_size: Xy { x: 40, y: 40 },
            padding: Xy { x: 0, y: 0 },
            deadzone: DeadzoneConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CaptureConfig {
    pub id: String,
    pub camera_index: u32,
    pub fps: u32,
    pub processor: ProcessorConfig,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CapturePatch {
    pub camera_index: Option<u32>,
    pub fps: Option<u32>,
    pub processor: Option<ProcessorConfig>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct LedMapping {
    pub led_start: i32,
    pub led_end: i32,
    pub map_start: i32,
    pub map_end: i32,
}

/// Maps a stretch of one screen edge onto a run of LEDs, by *fraction of the
/// edge* rather than by raw sample index. Because it's resolved against the
/// capture's current layout every frame, changing the processor's iteration
/// count, sample size or padding never needs a remap.
///
/// Edge direction (seen from the front of the screen): top/bottom run left to
/// right, left/right run top to bottom. LED `led_start` sits at `edge_start` and
/// `led_end` at `edge_end`; either pair may run backwards.
///
/// Example (strip starts at bottom-middle, 0..=10 runs to bottom-right, and
/// 40..=50 runs bottom-left back to the middle):
/// `{ edge: bottom, edge_start: 0.5, edge_end: 1.0, led_start: 0, led_end: 10 }`
/// `{ edge: bottom, edge_start: 0.0, edge_end: 0.5, led_start: 40, led_end: 50 }`
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct EdgeMapping {
    pub edge: EdgeType,
    /// 0.0..=1.0 along the edge.
    pub edge_start: f32,
    /// 0.0..=1.0 along the edge.
    pub edge_end: f32,
    pub led_start: i32,
    pub led_end: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SourceConfig {
    Capture {
        id: String,
        capture_id: String,
        /// Raw sample-index mappings (legacy / advanced).
        #[serde(default)]
        mappings: Vec<LedMapping>,
        /// Edge-relative mappings written by the calibration wizard.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        edge_mappings: Vec<EdgeMapping>,
    },
    Solid {
        id: String,
        color: [u8; 3],
        #[serde(default)]
        mappings: Vec<LedMapping>,
    },
    Animation {
        id: String,
        animation_id: String,
        #[serde(default)]
        mappings: Vec<LedMapping>,
    },
}

impl SourceConfig {
    pub fn id(&self) -> &str {
        match self {
            Self::Capture { id, .. } | Self::Solid { id, .. } | Self::Animation { id, .. } => id,
        }
    }

    pub fn mappings(&self) -> &[LedMapping] {
        match self {
            Self::Capture { mappings, .. }
            | Self::Solid { mappings, .. }
            | Self::Animation { mappings, .. } => mappings,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    Addressable,
    NonAddressable,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct RgbPins {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum LedProtocol {
    #[default]
    Ws2812b,
    Ws2811,
    Sk6812,
    Apa102,
}

fn default_brightness() -> u8 {
    255
}

fn default_powered() -> bool {
    true
}

fn default_icon() -> String {
    "tv".into()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DeviceConfig {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub device_type: DeviceKind,
    #[serde(default)]
    pub protocol: LedProtocol,
    #[serde(default)]
    pub pin: Option<u8>,
    #[serde(default)]
    pub pins: Option<RgbPins>,
    #[serde(default)]
    pub led_count: Option<u32>,
    #[serde(default = "default_brightness")]
    pub brightness: u8,
    #[serde(default = "default_powered")]
    pub powered: bool,
    #[serde(default = "default_icon")]
    pub icon: String,
    pub selected_source: String,
    #[serde(default)]
    pub sources: Vec<SourceConfig>,
}

impl DeviceConfig {
    pub fn pixel_count(&self) -> usize {
        match self.device_type {
            DeviceKind::Addressable => self.led_count.unwrap_or(0) as usize,
            DeviceKind::NonAddressable => 1,
        }
    }

    pub fn gpio_pins(&self) -> Vec<u8> {
        match self.device_type {
            DeviceKind::Addressable => self.pin.into_iter().collect(),
            DeviceKind::NonAddressable => self
                .pins
                .map(|pins| vec![pins.r, pins.g, pins.b])
                .unwrap_or_default(),
        }
    }

    pub fn source(&self, id: &str) -> Option<&SourceConfig> {
        self.sources.iter().find(|source| source.id() == id)
    }

    pub fn selected(&self) -> Option<&SourceConfig> {
        self.source(&self.selected_source)
            .or_else(|| self.sources.first())
    }

    pub fn validate_sources(&self) -> AppResult<()> {
        let mut seen = std::collections::HashSet::new();
        for source in &self.sources {
            if !seen.insert(source.id()) {
                return Err(AppError::Conflict(format!(
                    "duplicate source id '{}' on device '{}'",
                    source.id(),
                    self.id
                )));
            }
        }
        for source in &self.sources {
            if let SourceConfig::Capture { edge_mappings, .. } = source {
                for m in edge_mappings {
                    let ok = |f: f32| f.is_finite() && (0.0..=1.0).contains(&f);
                    if !ok(m.edge_start) || !ok(m.edge_end) {
                        return Err(AppError::Invalid(format!(
                            "source '{}' on device '{}': edge_start/edge_end must be between 0 and 1",
                            source.id(),
                            self.id
                        )));
                    }
                }
            }
        }
        if !self.sources.is_empty() && self.source(&self.selected_source).is_none() {
            return Err(AppError::Invalid(format!(
                "selected_source '{}' not found on device '{}'",
                self.selected_source, self.id
            )));
        }
        Ok(())
    }

    /// The ws281x peripheral this strip uses, if it is addressable on a valid pin.
    pub fn ws281x_peripheral(&self) -> Option<Ws281xPeripheral> {
        match self.device_type {
            DeviceKind::Addressable => self.pin.and_then(Ws281xPeripheral::for_pin),
            DeviceKind::NonAddressable => None,
        }
    }

    /// Check this device's pins and protocol are something the Pi can drive.
    /// Validated on every platform so a config that works in preview also works on the Pi.
    pub fn validate_hardware(&self) -> AppResult<()> {
        match self.device_type {
            DeviceKind::Addressable => {
                if self.protocol == LedProtocol::Apa102 {
                    return Err(AppError::Invalid(format!(
                        "device '{}': APA102 needs separate clock and data lines and is not supported yet",
                        self.id
                    )));
                }
                let pin = self.pin.ok_or_else(|| {
                    AppError::Invalid(format!("addressable device '{}' needs a pin", self.id))
                })?;
                if Ws281xPeripheral::for_pin(pin).is_none() {
                    return Err(AppError::Invalid(format!(
                        "device '{}': GPIO {pin} can't drive an addressable strip; use one of {:?}",
                        self.id, ADDRESSABLE_PINS
                    )));
                }
            }
            DeviceKind::NonAddressable => {
                let pins = self.pins.ok_or_else(|| {
                    AppError::Invalid(format!(
                        "non-addressable device '{}' needs pins {{ r, g, b }}",
                        self.id
                    ))
                })?;
                let all = [pins.r, pins.g, pins.b];
                if let Some(bad) = all.iter().find(|pin| **pin > MAX_GPIO) {
                    return Err(AppError::Invalid(format!(
                        "device '{}': GPIO {bad} does not exist (0-{MAX_GPIO})",
                        self.id
                    )));
                }
                if pins.r == pins.g || pins.g == pins.b || pins.r == pins.b {
                    return Err(AppError::Invalid(format!(
                        "device '{}': r, g and b must be different pins",
                        self.id
                    )));
                }
            }
        }
        Ok(())
    }
}

/// Highest user GPIO on the 40-pin header (BCM numbering).
const MAX_GPIO: u8 = 27;

/// Reject `candidate` if its ws281x peripheral can't run alongside any of `others`.
/// See [`Ws281xPeripheral`] for the rules.
pub fn check_peripheral_conflicts<'a>(
    candidate: &DeviceConfig,
    others: impl IntoIterator<Item = &'a DeviceConfig>,
) -> AppResult<()> {
    let Some(mine) = candidate.ws281x_peripheral() else {
        return Ok(());
    };
    for other in others {
        let Some(theirs) = other.ws281x_peripheral() else {
            continue;
        };
        if mine.conflicts_with(theirs) {
            return Err(AppError::Conflict(format!(
                "device '{}' on GPIO {} ({}) can't run alongside '{}' on GPIO {} ({}). \
                 Only one of PWM/PCM can be used at a time; pair it with a strip on GPIO 10 (SPI)",
                candidate.id,
                candidate.pin.unwrap_or_default(),
                mine.label(),
                other.id,
                other.pin.unwrap_or_default(),
                theirs.label(),
            )));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevicePatch {
    pub name: Option<String>,
    pub brightness: Option<u8>,
    pub powered: Option<bool>,
    #[serde(alias = "selected_source")]
    pub selected_source: Option<String>,
    pub sources: Option<Vec<SourceConfig>>,
    #[serde(rename = "type")]
    pub device_type: Option<DeviceKind>,
    pub pin: Option<u8>,
    pub pins: Option<RgbPins>,
    #[serde(alias = "led_count")]
    pub led_count: Option<u32>,
    pub protocol: Option<LedProtocol>,
    pub icon: Option<String>,
}

impl DevicePatch {
    pub fn changes_hardware(&self) -> bool {
        self.device_type.is_some()
            || self.pin.is_some()
            || self.pins.is_some()
            || self.led_count.is_some()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AppConfig {
    #[serde(default)]
    pub captures: Vec<CaptureConfig>,
    #[serde(default)]
    pub devices: Vec<DeviceConfig>,
}

impl AppConfig {
    pub fn sample() -> Self {
        Self {
            captures: vec![CaptureConfig {
                id: "tv".into(),
                camera_index: 0,
                fps: 30,
                processor: ProcessorConfig::default_tv(),
            }],
            devices: vec![DeviceConfig {
                id: "strip-1".into(),
                name: "TV strip".into(),
                device_type: DeviceKind::Addressable,
                pin: Some(18),
                pins: None,
                protocol: LedProtocol::Ws2812b,
                led_count: Some(120),
                brightness: 255,
                powered: true,
                icon: "tv".into(),
                selected_source: "tv-hdmi".into(),
                sources: vec![
                    SourceConfig::Capture {
                        id: "tv-hdmi".into(),
                        capture_id: "tv".into(),
                        mappings: vec![LedMapping {
                            led_start: 0,
                            led_end: 59,
                            map_start: 0,
                            map_end: 59,
                        }],
                        edge_mappings: vec![],
                    },
                    SourceConfig::Solid {
                        id: "solid-red".into(),
                        color: [255, 0, 0],
                        mappings: vec![LedMapping {
                            led_start: 0,
                            led_end: 119,
                            map_start: 0,
                            map_end: 0,
                        }],
                    },
                ],
            }],
        }
    }

    pub fn load(path: &Path) -> AppResult<Self> {
        let text = std::fs::read_to_string(path)?;
        let config: Self = serde_json::from_str(&text)?;
        config.validate()?;
        Ok(config)
    }

    /// Crash-safe save.
    ///
    /// Writes to `<path>.tmp`, fsyncs it, keeps the previous good file as
    /// `<path>.bak`, then atomically renames the temp file over `path`. A power
    /// cut or crash mid-save leaves either the old or the new config on disk,
    /// never a truncated one.
    pub fn save(&self, path: &Path) -> AppResult<()> {
        use std::io::Write;

        let text = serde_json::to_string_pretty(self)?;
        let tmp = sibling_path(path, "tmp");
        {
            let mut file = std::fs::File::create(&tmp)?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
        }

        // Best effort: a missing or unreadable backup must not block saving.
        if path.exists() {
            let _ = std::fs::copy(path, sibling_path(path, "bak"));
        }

        std::fs::rename(&tmp, path)?;
        sync_parent_dir(path);
        Ok(())
    }

    /// Load `path`, falling back to `<path>.bak` if the main file is unreadable
    /// or corrupt. Only creates a fresh sample config when neither exists, so a
    /// damaged file is never silently replaced by defaults.
    pub fn load_or_create(path: &Path) -> AppResult<Self> {
        let backup = sibling_path(path, "bak");
        if path.exists() {
            return match Self::load(path) {
                Ok(config) => Ok(config),
                Err(err) => match Self::load(&backup) {
                    Ok(config) => {
                        eprintln!(
                            "config {} is unreadable ({err}); using backup {}",
                            path.display(),
                            backup.display()
                        );
                        Ok(config)
                    }
                    Err(_) => Err(err),
                },
            };
        }
        if backup.exists() {
            eprintln!(
                "config {} missing; restoring from {}",
                path.display(),
                backup.display()
            );
            let config = Self::load(&backup)?;
            config.save(path)?;
            return Ok(config);
        }
        let config = Self::sample();
        config.save(path)?;
        Ok(config)
    }

    pub fn validate(&self) -> AppResult<()> {
        let mut capture_ids = std::collections::HashSet::new();
        let mut camera_indexes = std::collections::HashSet::new();
        for capture in &self.captures {
            if !capture_ids.insert(capture.id.as_str()) {
                return Err(AppError::Conflict(format!(
                    "duplicate capture id '{}'",
                    capture.id
                )));
            }
            if !camera_indexes.insert(capture.camera_index) {
                return Err(AppError::Conflict(format!(
                    "duplicate camera_index {}",
                    capture.camera_index
                )));
            }
        }

        let mut device_ids = std::collections::HashSet::new();
        let mut pins = std::collections::HashSet::new();
        for (i, device) in self.devices.iter().enumerate() {
            if !device_ids.insert(device.id.as_str()) {
                return Err(AppError::Conflict(format!(
                    "duplicate device id '{}'",
                    device.id
                )));
            }
            device.validate_sources()?;
            device.validate_hardware()?;
            check_peripheral_conflicts(device, &self.devices[..i])?;
            for pin in device.gpio_pins() {
                if !pins.insert(pin) {
                    return Err(AppError::Conflict(format!(
                        "GPIO pin {pin} is used by more than one device"
                    )));
                }
            }
        }
        Ok(())
    }

    pub fn capture(&self, id: &str) -> Option<&CaptureConfig> {
        self.captures.iter().find(|capture| capture.id == id)
    }

    pub fn capture_mut(&mut self, id: &str) -> Option<&mut CaptureConfig> {
        self.captures.iter_mut().find(|capture| capture.id == id)
    }

    pub fn device(&self, id: &str) -> Option<&DeviceConfig> {
        self.devices.iter().find(|device| device.id == id)
    }

    pub fn device_mut(&mut self, id: &str) -> Option<&mut DeviceConfig> {
        self.devices.iter_mut().find(|device| device.id == id)
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateDeviceRequest {
    pub id: Option<String>,
    pub name: Option<String>,
    pub pin: u8,
    pub led_count: u32,
    pub protocol: Option<LedProtocol>,
    pub icon: Option<String>,
    pub brightness: Option<u8>,
    pub powered: Option<bool>,
    pub sources: Option<Vec<SourceConfig>>,
}

impl CreateDeviceRequest {
    pub fn into_config(self) -> DeviceConfig {
        let sources = self.sources.unwrap_or_else(|| {
            vec![SourceConfig::Solid {
                id: "solid-white".into(),
                color: [255, 255, 255],
                mappings: vec![],
            }]
        });
        let selected_source = sources
            .first()
            .map(|source| source.id().to_string())
            .unwrap_or_default();
        DeviceConfig {
            id: self.id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
            name: self.name.unwrap_or_else(|| "New LED Device".into()),
            device_type: DeviceKind::Addressable,
            protocol: self.protocol.unwrap_or_default(),
            pin: Some(self.pin),
            pins: None,
            led_count: Some(self.led_count),
            brightness: self.brightness.unwrap_or(255),
            powered: self.powered.unwrap_or(true),
            icon: self.icon.unwrap_or_else(default_icon),
            selected_source,
            sources,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_config_roundtrip() {
        let config = AppConfig::sample();
        let json = serde_json::to_string_pretty(&config).unwrap();
        let parsed: AppConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(config, parsed);
    }

    #[test]
    fn shipped_config_json_parses() {
        let text = include_str!("../config.json");
        let config: AppConfig = serde_json::from_str(text).unwrap();
        config.validate().unwrap();
        assert_eq!(config.captures[0].id, "tv");
        assert_eq!(config.devices[0].selected_source, "tv-hdmi");
        assert_eq!(config.devices[0].sources.len(), 2);
        assert_eq!(config.devices[0].protocol, LedProtocol::Ws2812b);
        assert_eq!(config.devices[0].icon, "tv");
    }

    #[test]
    fn create_device_request_defaults_solid_white() {
        let config = CreateDeviceRequest {
            id: None,
            name: None,
            pin: 18,
            led_count: 20,
            protocol: None,
            icon: None,
            brightness: None,
            powered: None,
            sources: None,
        }
        .into_config();
        assert_eq!(config.device_type, DeviceKind::Addressable);
        assert_eq!(config.protocol, LedProtocol::Ws2812b);
        assert_eq!(config.icon, "tv");
        assert_eq!(config.led_count, Some(20));
        assert_eq!(config.selected_source, "solid-white");
        match &config.sources[0] {
            SourceConfig::Solid {
                id,
                color,
                mappings,
            } => {
                assert_eq!(id, "solid-white");
                assert_eq!(*color, [255, 255, 255]);
                assert!(mappings.is_empty());
            }
            other => panic!("expected solid source, got {other:?}"),
        }
    }

    fn temp_dir() -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("ambi-pi-save-{}-{nanos}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn save_is_atomic_and_keeps_backup() {
        let dir = temp_dir();
        let path = dir.join("config.json");
        let mut config = AppConfig::sample();
        config.save(&path).unwrap();
        assert!(!sibling_path(&path, "tmp").exists());

        config.devices[0].name = "Second".into();
        config.save(&path).unwrap();
        assert_eq!(AppConfig::load(&path).unwrap().devices[0].name, "Second");
        assert_eq!(
            AppConfig::load(&sibling_path(&path, "bak"))
                .unwrap()
                .devices[0]
                .name,
            "TV strip"
        );
        assert!(!sibling_path(&path, "tmp").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn corrupt_config_falls_back_to_backup_instead_of_defaults() {
        let dir = temp_dir();
        let path = dir.join("config.json");
        let mut config = AppConfig::sample();
        config.devices[0].name = "Mine".into();
        config.save(&path).unwrap();
        config.save(&path).unwrap(); // second save creates the .bak

        // Simulate the old failure: a truncated write.
        std::fs::write(&path, "{ \"captures\": [").unwrap();
        let loaded = AppConfig::load_or_create(&path).unwrap();
        assert_eq!(loaded.devices[0].name, "Mine");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn corrupt_config_without_backup_is_an_error_not_reset() {
        let dir = temp_dir();
        let path = dir.join("config.json");
        std::fs::write(&path, "not json").unwrap();
        assert!(AppConfig::load_or_create(&path).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "not json");
        let _ = std::fs::remove_dir_all(dir);
    }

    fn strip(id: &str, pin: u8) -> DeviceConfig {
        let mut device = AppConfig::sample().devices.remove(0);
        device.id = id.into();
        device.pin = Some(pin);
        device
    }

    #[test]
    fn addressable_pin_must_be_a_ws281x_pin() {
        assert!(strip("a", 18).validate_hardware().is_ok());
        assert!(strip("a", 10).validate_hardware().is_ok());
        assert!(matches!(
            strip("a", 17).validate_hardware(),
            Err(AppError::Invalid(_))
        ));
        let mut apa = strip("a", 18);
        apa.protocol = LedProtocol::Apa102;
        assert!(matches!(apa.validate_hardware(), Err(AppError::Invalid(_))));
    }

    #[test]
    fn non_addressable_pins_are_checked() {
        let mut d = strip("rgb", 18);
        d.device_type = DeviceKind::NonAddressable;
        d.pin = None;
        d.pins = Some(RgbPins {
            r: 17,
            g: 27,
            b: 22,
        });
        assert!(d.validate_hardware().is_ok());
        d.pins = Some(RgbPins {
            r: 17,
            g: 17,
            b: 22,
        });
        assert!(d.validate_hardware().is_err());
        d.pins = Some(RgbPins {
            r: 17,
            g: 40,
            b: 22,
        });
        assert!(d.validate_hardware().is_err());
    }

    #[test]
    fn peripheral_conflicts_allow_spi_plus_one_dma_strip() {
        let pwm0 = strip("pwm0", 18);
        let pwm1 = strip("pwm1", 19);
        let pcm = strip("pcm", 21);
        let spi = strip("spi", 10);
        assert!(check_peripheral_conflicts(&spi, [&pwm0]).is_ok());
        assert!(check_peripheral_conflicts(&pcm, [&spi]).is_ok());
        assert!(matches!(
            check_peripheral_conflicts(&pwm1, [&pwm0]),
            Err(AppError::Conflict(_))
        ));
        assert!(check_peripheral_conflicts(&pcm, [&pwm0]).is_err());
        assert!(check_peripheral_conflicts(&strip("pwm0b", 12), [&pwm0]).is_err());
    }

    #[test]
    fn config_validate_rejects_conflicting_strips() {
        let mut config = AppConfig::sample(); // strip-1 on GPIO 18 (PWM0)
        config.devices.push(strip("second", 10));
        assert!(config.validate().is_ok());
        config.devices.push(strip("third", 13));
        assert!(matches!(config.validate(), Err(AppError::Conflict(_))));
    }

    #[test]
    fn edge_mappings_parse_from_frontend_json() {
        let json = r#"{
            "type": "capture",
            "id": "tv-sync",
            "capture_id": "tv",
            "mappings": [],
            "edge_mappings": [
                { "edge": "bottom", "edge_start": 0.5, "edge_end": 1.0, "led_start": 0, "led_end": 10 },
                { "edge": "right", "edge_start": 1.0, "edge_end": 0.0, "led_start": 11, "led_end": 39 }
            ]
        }"#;
        let source: SourceConfig = serde_json::from_str(json).unwrap();
        match &source {
            SourceConfig::Capture { edge_mappings, .. } => {
                assert_eq!(edge_mappings.len(), 2);
                assert_eq!(edge_mappings[0].edge, EdgeType::Bottom);
                assert_eq!(edge_mappings[1].led_end, 39);
            }
            other => panic!("expected capture, got {other:?}"),
        }
        let back: SourceConfig =
            serde_json::from_str(&serde_json::to_string(&source).unwrap()).unwrap();
        assert_eq!(back, source);
    }

    #[test]
    fn edge_fractions_outside_zero_to_one_are_rejected() {
        let mut device = strip("d", 18);
        device.sources = vec![SourceConfig::Capture {
            id: "s".into(),
            capture_id: "tv".into(),
            mappings: vec![],
            edge_mappings: vec![EdgeMapping {
                edge: EdgeType::Top,
                edge_start: 0.0,
                edge_end: 1.5,
                led_start: 0,
                led_end: 5,
            }],
        }];
        device.selected_source = "s".into();
        assert!(matches!(
            device.validate_sources(),
            Err(AppError::Invalid(_))
        ));
    }
}
