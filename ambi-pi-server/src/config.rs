use crate::device::peripheral::{ADDRESSABLE_PINS, Ws281xPeripheral};
use crate::error::{AppError, AppResult};
// Processor settings live in ambi-core (shared with the desktop companion);
// re-exported so the rest of the server keeps using `crate::config::*`.
pub use ambi_core::EdgeType;
pub use ambi_core::config::{AspectRatio, CaptureResolution, DeadzoneConfig, ProcessorConfig, Xy};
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

/// Where a capture's frames come from.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CaptureInput {
    /// A USB camera or capture card, found by `camera_name` / `camera_index`.
    #[default]
    Camera,
    /// The desktop companion (ambi-desk) over a USB cable. The Pi runs as a
    /// USB serial gadget; the computer captures its screen, shrinks it to
    /// `resolution` on the GPU, samples it with `processor` and sends the
    /// samples back. `camera_index`, `camera_name` and `format` are ignored.
    UsbLink {
        /// The gadget's serial device on the Pi.
        #[serde(default = "default_link_port")]
        port: String,
        /// Which of the computer's displays to capture (an id from the
        /// companion's display list). `None` = its main display.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        display: Option<String>,
    },
}

pub const DEFAULT_LINK_PORT: &str = "/dev/ttyGS0";

fn default_link_port() -> String {
    DEFAULT_LINK_PORT.into()
}

impl CaptureInput {
    pub fn is_camera(&self) -> bool {
        matches!(self, Self::Camera)
    }
}

/// Pixel format to ask the camera for. MJPEG is compressed by the capture
/// card (smaller, works at big sizes over USB); YUYV is uncompressed (skips
/// the card's encoder and our JPEG decode, usually only at small sizes).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum CapturePixelFormat {
    Mjpeg,
    Yuyv,
}

/// Lets a patch field tell "missing" (`None`) apart from `null` (`Some(None)`).
fn double_option<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

/// A remembered "there is no picture" screen (e.g. a capture card's own
/// "No Signal" splash), stored per edge so it survives changes to the number
/// of samples: each edge is resampled by position before comparing.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Fingerprint {
    pub name: String,
    pub top: Vec<[u8; 3]>,
    pub bottom: Vec<[u8; 3]>,
    pub left: Vec<[u8; 3]>,
    pub right: Vec<[u8; 3]>,
}

impl Fingerprint {
    pub fn edge(&self, edge: EdgeType) -> &[[u8; 3]] {
        match edge {
            EdgeType::Top => &self.top,
            EdgeType::Bottom => &self.bottom,
            EdgeType::Left => &self.left,
            EdgeType::Right => &self.right,
        }
    }
}

/// Most fingerprints a capture may hold; keeps per-frame matching trivial.
pub const MAX_FINGERPRINTS: usize = 16;

/// How a capture decides the TV is showing "no video". Runs on the raw edge
/// samples, before the deadzone step. See `web_capture::signal`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SignalDetection {
    /// Learned "no signal" screens (see `POST /api/captures/{id}/fingerprints`).
    pub no_signal_fingerprints: Vec<Fingerprint>,
    /// Also match the built-in 8-colour test bars.
    pub builtin_color_bars: bool,
    /// Max mean absolute per-channel difference for a fingerprint match.
    pub match_tolerance: u8,
    pub detect_black: bool,
    /// Mean luma (0-255) of all edge samples below which the frame is "black".
    pub black_threshold: u8,
    /// A black frame must persist this long before switching (longer than
    /// `enter_after_ms` so dark film scenes don't trigger the fallback).
    pub black_after_ms: u32,
    /// Samples unchanged for this long count as no signal. `null` = off.
    pub frozen_after_secs: Option<u32>,
    /// A no-signal condition must hold this long before switching.
    pub enter_after_ms: u32,
    /// Live frames must persist this long before switching back.
    pub exit_after_ms: u32,
}

impl Default for SignalDetection {
    fn default() -> Self {
        Self {
            no_signal_fingerprints: Vec::new(),
            builtin_color_bars: true,
            match_tolerance: 16,
            detect_black: true,
            black_threshold: 12,
            black_after_ms: 10_000,
            frozen_after_secs: Some(300),
            enter_after_ms: 2000,
            exit_after_ms: 500,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CaptureConfig {
    pub id: String,
    /// Where frames come from. Missing (older configs) = a camera.
    #[serde(default)]
    pub input: CaptureInput,
    /// Camera number when the input was set up. With `camera_name`, only a
    /// tie-breaker: the camera is found by name each time it's opened.
    pub camera_index: u32,
    /// The camera's OS name. `null` (older configs) opens by number only.
    #[serde(default)]
    pub camera_name: Option<String>,
    pub fps: u32,
    /// Resolution to ask the camera for. `null` = the camera's fastest
    /// format (usually its largest). `sample_size` and `padding` are in
    /// pixels of whatever resolution the camera delivers.
    #[serde(default)]
    pub resolution: Option<CaptureResolution>,
    /// Pixel format to ask the camera for. `null` = automatic.
    #[serde(default)]
    pub format: Option<CapturePixelFormat>,
    pub processor: ProcessorConfig,
    /// No-signal detection settings. Also accepted as `signal` on input.
    #[serde(default, alias = "signal")]
    pub detection: SignalDetection,
}

impl CaptureConfig {
    pub fn validate(&self) -> AppResult<()> {
        if let Some(resolution) = &self.resolution {
            resolution
                .validate()
                .map_err(|e| AppError::Invalid(e.into()))?;
        }
        if let Some(aspect) = &self.processor.aspect_ratio {
            aspect.validate().map_err(|e| AppError::Invalid(e.into()))?;
        }
        let fingerprints = &self.detection.no_signal_fingerprints;
        if fingerprints.len() > MAX_FINGERPRINTS {
            return Err(AppError::Invalid(format!(
                "capture '{}': at most {MAX_FINGERPRINTS} fingerprints",
                self.id
            )));
        }
        for fp in fingerprints {
            for edge in [&fp.top, &fp.bottom, &fp.left, &fp.right] {
                if edge.len() > 4096 {
                    return Err(AppError::Invalid(format!(
                        "capture '{}': fingerprint '{}' has too many samples",
                        self.id, fp.name
                    )));
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CapturePatch {
    /// Switching between a camera and the USB link restarts the input.
    pub input: Option<CaptureInput>,
    /// Changing the camera number without `camera_name` clears the saved name.
    pub camera_index: Option<u32>,
    pub camera_name: Option<String>,
    pub fps: Option<u32>,
    /// Missing = unchanged; `null` = back to the camera's default format.
    #[serde(default, deserialize_with = "double_option")]
    pub resolution: Option<Option<CaptureResolution>>,
    /// Missing = unchanged; `null` = automatic.
    #[serde(default, deserialize_with = "double_option")]
    pub format: Option<Option<CapturePixelFormat>>,
    pub processor: Option<ProcessorConfig>,
    /// Replaces the whole detection config. Also accepted as `signal`.
    #[serde(default, alias = "signal")]
    pub detection: Option<SignalDetection>,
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
    /// LEDs (fractional) between `led_start` and where the screen actually
    /// begins, e.g. behind a TV's frame. They take the `edge_start` colour.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pad_start: f32,
    /// Same as `pad_start`, at the `led_end` end.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pad_end: f32,
}

fn is_zero(v: &f32) -> bool {
    *v == 0.0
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
    /// A generated effect. Old configs with only `animation_id` still load
    /// (as a default rainbow); unknown effect kinds also fall back to rainbow.
    Animation {
        id: String,
        #[serde(default, deserialize_with = "lenient_effect")]
        effect: Effect,
        /// Playback rate; 1.0 = normal.
        #[serde(default = "default_speed")]
        speed: f32,
        #[serde(default)]
        mappings: Vec<LedMapping>,
    },
}

fn default_speed() -> f32 {
    1.0
}

fn default_spread() -> f32 {
    1.0
}

fn default_white() -> [u8; 3] {
    [255, 255, 255]
}

fn default_full() -> u8 {
    255
}

fn default_fade() -> Vec<[u8; 3]> {
    vec![[255, 0, 0], [0, 255, 0], [0, 0, 255]]
}

fn default_hold() -> u8 {
    64
}

/// Warm whites and amber, like fairy lights.
fn default_twinkle() -> Vec<[u8; 3]> {
    vec![[255, 180, 90], [255, 220, 160], [255, 140, 40]]
}

fn default_density() -> u8 {
    128
}

fn default_comet() -> [u8; 3] {
    [0, 160, 255]
}

fn default_tail() -> f32 {
    0.3
}

fn default_chase() -> Vec<[u8; 3]> {
    vec![[255, 255, 255]]
}

fn default_spacing() -> u8 {
    4
}

fn default_size() -> u8 {
    1
}

/// Deep ocean blues and teals.
fn default_flow() -> Vec<[u8; 3]> {
    vec![[0, 20, 120], [0, 120, 200], [0, 200, 170], [30, 60, 200]]
}

fn default_scale() -> f32 {
    2.0
}

fn default_gradient() -> Vec<[u8; 3]> {
    vec![[255, 0, 0], [0, 0, 255]]
}

fn default_true() -> bool {
    true
}

/// What an animation source draws. Rendered by `device::effects`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Effect {
    /// Rainbow cycling over time; `spread` = how many rainbows fit on the
    /// strip, `saturation` 255 = vivid, 0 = white.
    Rainbow {
        #[serde(default = "default_spread")]
        spread: f32,
        #[serde(default = "default_full")]
        saturation: u8,
        #[serde(default)]
        reverse: bool,
    },
    /// Sine brightness between `min` and full. With `colors`, each breath
    /// uses the next colour (`color` is the single-colour form).
    Breathe {
        #[serde(default = "default_white")]
        color: [u8; 3],
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        colors: Vec<[u8; 3]>,
        #[serde(default)]
        min: u8,
    },
    /// Sharp attack, slow decay, repeating; cycles through `colors` if set.
    Pulse {
        #[serde(default = "default_white")]
        color: [u8; 3],
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        colors: Vec<[u8; 3]>,
    },
    /// Multi-stop gradient across the strip, optionally scrolling.
    /// `spread` = how many times it fits on the strip.
    Gradient {
        #[serde(default = "default_gradient")]
        colors: Vec<[u8; 3]>,
        #[serde(default)]
        scroll: bool,
        #[serde(default = "default_spread")]
        spread: f32,
        #[serde(default)]
        reverse: bool,
    },
    /// The whole strip fades from colour to colour; `hold` (0-255) is the
    /// share of each step spent on a colour before blending to the next.
    Fade {
        #[serde(default = "default_fade")]
        colors: Vec<[u8; 3]>,
        #[serde(default = "default_hold")]
        hold: u8,
    },
    /// Random LEDs softly twinkle in palette colours (TwinkleFox-style).
    /// `density` 0-255 = how many are lit at once.
    Twinkle {
        #[serde(default = "default_twinkle")]
        colors: Vec<[u8; 3]>,
        #[serde(default = "default_density")]
        density: u8,
        #[serde(default)]
        background: [u8; 3],
    },
    /// A bright head with a fading tail; `tail` is a fraction of the strip.
    /// `bounce` sweeps back and forth (Larson scanner), else it wraps.
    Comet {
        #[serde(default = "default_comet")]
        color: [u8; 3],
        #[serde(default = "default_tail")]
        tail: f32,
        #[serde(default = "default_true")]
        bounce: bool,
        #[serde(default)]
        background: [u8; 3],
    },
    /// Theatre chase: lit segments of `size` LEDs every `spacing` LEDs glide
    /// along, cycling through `colors`.
    Chase {
        #[serde(default = "default_chase")]
        colors: Vec<[u8; 3]>,
        #[serde(default)]
        background: [u8; 3],
        #[serde(default = "default_spacing")]
        spacing: u8,
        #[serde(default = "default_size")]
        size: u8,
    },
    /// Slowly drifting, organic blend of palette colours (noise-driven,
    /// like a lava lamp). `scale` = roughly how many blobs along the strip.
    Flow {
        #[serde(default = "default_flow")]
        colors: Vec<[u8; 3]>,
        #[serde(default = "default_scale")]
        scale: f32,
    },
    /// PNG animation: each row a frame, each column a position on the strip.
    Image {
        #[serde(default)]
        asset: String,
        #[serde(default = "default_true")]
        interpolate: bool,
    },
}

impl Default for Effect {
    fn default() -> Self {
        Self::Rainbow {
            spread: 1.0,
            saturation: 255,
            reverse: false,
        }
    }
}

/// Parse an effect, falling back to the default instead of failing the whole
/// config when it is missing, malformed or of an unknown kind.
fn lenient_effect<'de, D>(deserializer: D) -> Result<Effect, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

impl SourceConfig {
    pub fn id(&self) -> &str {
        match self {
            Self::Capture { id, .. } | Self::Solid { id, .. } | Self::Animation { id, .. } => id,
        }
    }

    pub fn is_capture(&self) -> bool {
        matches!(self, Self::Capture { .. })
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

fn default_gamma() -> f32 {
    1.0
}

/// What a capture-following device shows while its capture has no video.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NoVideoAction {
    /// Go dark.
    #[default]
    Off,
    /// Play one of this device's non-capture sources.
    Source { id: String },
    /// Play `last_ambient_source` (the last non-capture source selected), else off.
    Last,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(default)]
pub struct NoVideoConfig {
    pub action: NoVideoAction,
    /// Go dark this long after the fallback starts, until video returns. `null` = never.
    pub auto_off_after_secs: Option<u32>,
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
    #[serde(default)]
    pub no_video: NoVideoConfig,
    /// Last non-capture source that was selected; used by `NoVideoAction::Last`.
    #[serde(default)]
    pub last_ambient_source: Option<String>,
    /// Temporal smoothing of capture-driven pixels: share of the previous
    /// value kept each tick (0 = off, 0.5 = gentle, 0.9 = very slow). Max 0.99.
    #[serde(default)]
    pub smoothing: f32,
    /// Output gamma (1.0 = unchanged). ~2.2 makes WS281x colours look more
    /// like the screen.
    #[serde(default = "default_gamma")]
    pub gamma: f32,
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
                    let span = (m.led_end - m.led_start).unsigned_abs() as f32;
                    let pad_ok = |f: f32| f.is_finite() && f >= 0.0;
                    if !pad_ok(m.pad_start)
                        || !pad_ok(m.pad_end)
                        || (m.pad_start + m.pad_end > 0.0 && m.pad_start + m.pad_end >= span)
                    {
                        return Err(AppError::Invalid(format!(
                            "source '{}' on device '{}': zone padding must be 0 or more and leave some LEDs behind the screen",
                            source.id(),
                            self.id
                        )));
                    }
                }
            }
        }
        for source in &self.sources {
            if let SourceConfig::Animation { speed, .. } = source
                && (!speed.is_finite() || !(0.0..=100.0).contains(speed))
            {
                return Err(AppError::Invalid(format!(
                    "source '{}' on device '{}': speed must be between 0 and 100",
                    source.id(),
                    self.id
                )));
            }
        }
        if !self.sources.is_empty() && self.source(&self.selected_source).is_none() {
            return Err(AppError::Invalid(format!(
                "selected_source '{}' not found on device '{}'",
                self.selected_source, self.id
            )));
        }
        if let NoVideoAction::Source { id } = &self.no_video.action {
            match self.source(id) {
                Some(source) if !source.is_capture() => {}
                Some(_) => {
                    return Err(AppError::Invalid(format!(
                        "device '{}': no-video source '{id}' must not be a capture source",
                        self.id
                    )));
                }
                None => {
                    return Err(AppError::Invalid(format!(
                        "device '{}': no-video source '{id}' not found",
                        self.id
                    )));
                }
            }
        }
        if !self.smoothing.is_finite() || !(0.0..=0.99).contains(&self.smoothing) {
            return Err(AppError::Invalid(format!(
                "device '{}': smoothing must be between 0 and 0.99",
                self.id
            )));
        }
        if !self.gamma.is_finite() || !(0.1..=5.0).contains(&self.gamma) {
            return Err(AppError::Invalid(format!(
                "device '{}': gamma must be between 0.1 and 5",
                self.id
            )));
        }
        Ok(())
    }

    /// Drop references to sources that no longer exist (after a source list
    /// change) instead of rejecting the change, and remember the selected
    /// source as the last ambient one when it is not a capture.
    pub fn reconcile_source_refs(&mut self) {
        if let NoVideoAction::Source { id } = &self.no_video.action
            && self.source(id).is_none_or(|s| s.is_capture())
        {
            self.no_video.action = NoVideoAction::Off;
        }
        if let Some(last) = &self.last_ambient_source
            && self.source(last).is_none_or(|s| s.is_capture())
        {
            self.last_ambient_source = None;
        }
        if self
            .source(&self.selected_source)
            .is_some_and(|s| !s.is_capture())
        {
            self.last_ambient_source = Some(self.selected_source.clone());
        }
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
    #[serde(alias = "no_video")]
    pub no_video: Option<NoVideoConfig>,
    pub smoothing: Option<f32>,
    pub gamma: Option<f32>,
}

impl DevicePatch {
    pub fn changes_hardware(&self) -> bool {
        self.device_type.is_some()
            || self.pin.is_some()
            || self.pins.is_some()
            || self.led_count.is_some()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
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
                input: CaptureInput::Camera,
                camera_index: 0,
                camera_name: None,
                fps: 30,
                resolution: None,
                format: None,
                processor: ProcessorConfig::default_tv(),
                detection: SignalDetection::default(),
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
                no_video: NoVideoConfig::default(),
                last_ambient_source: None,
                smoothing: 0.0,
                gamma: 1.0,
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
        // Fresh install: nothing configured; devices and inputs are added from the app.
        let config = Self::default();
        config.save(path)?;
        Ok(config)
    }

    pub fn validate(&self) -> AppResult<()> {
        let mut capture_ids = std::collections::HashSet::new();
        let mut camera_indexes = std::collections::HashSet::new();
        for capture in &self.captures {
            capture.validate()?;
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
        let mut config = DeviceConfig {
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
            no_video: NoVideoConfig::default(),
            last_ambient_source: None,
            smoothing: 0.0,
            gamma: 1.0,
        };
        config.reconcile_source_refs();
        config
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
        // The file is the user's live config, so only check it loads and
        // that the new fields default sensibly.
        assert!(!config.captures.is_empty());
        assert_eq!(config.captures[0].detection, SignalDetection::default());
        for device in &config.devices {
            assert_eq!(device.gamma, 1.0);
            assert_eq!(device.smoothing, 0.0);
        }
    }

    /// A config from before signal detection / animations / no-video existed.
    const OLD_CONFIG: &str = r#"{
        "captures": [{
            "id": "tv", "camera_index": 0, "fps": 30,
            "processor": {
                "iterations": { "x": 60, "y": 40 },
                "sample_size": { "x": 40, "y": 40 },
                "padding": { "x": 0, "y": 0 }
            }
        }],
        "devices": [{
            "id": "d1", "name": "Strip", "type": "addressable", "pin": 18,
            "led_count": 30, "selected_source": "anim",
            "sources": [
                { "type": "capture", "id": "sync", "capture_id": "tv" },
                { "type": "animation", "id": "anim", "animation_id": "breathe" },
                { "type": "solid", "id": "red", "color": [255, 0, 0] }
            ]
        }]
    }"#;

    #[test]
    fn old_config_without_new_fields_loads_with_defaults() {
        let config: AppConfig = serde_json::from_str(OLD_CONFIG).unwrap();
        config.validate().unwrap();
        let capture = &config.captures[0];
        assert_eq!(capture.detection, SignalDetection::default());
        assert_eq!(capture.detection.frozen_after_secs, Some(300));
        assert!(capture.detection.builtin_color_bars);
        let device = &config.devices[0];
        assert_eq!(device.no_video, NoVideoConfig::default());
        assert_eq!(device.no_video.action, NoVideoAction::Off);
        assert_eq!(device.last_ambient_source, None);
        assert_eq!(device.gamma, 1.0);
        assert_eq!(device.smoothing, 0.0);
        // Old-style animation source maps to a default rainbow.
        match device.source("anim").unwrap() {
            SourceConfig::Animation {
                effect,
                speed,
                mappings,
                ..
            } => {
                assert_eq!(*effect, Effect::default());
                assert_eq!(*speed, 1.0);
                assert!(mappings.is_empty());
            }
            other => panic!("expected animation, got {other:?}"),
        }
        // Round-trips in the new format.
        let back: AppConfig =
            serde_json::from_str(&serde_json::to_string(&config).unwrap()).unwrap();
        assert_eq!(back, config);
    }

    #[test]
    fn effects_parse_with_defaults_and_unknown_kinds_fall_back() {
        let parse = |json: &str| -> SourceConfig { serde_json::from_str(json).unwrap() };
        let effect = |s: SourceConfig| match s {
            SourceConfig::Animation { effect, .. } => effect,
            other => panic!("{other:?}"),
        };
        // Removed effects (fire) load as the default rainbow.
        assert_eq!(
            effect(parse(
                r#"{"type":"animation","id":"a","effect":{"kind":"fire","cooling":55}}"#
            )),
            Effect::default()
        );
        assert_eq!(
            effect(parse(
                r#"{"type":"animation","id":"a","effect":{"kind":"breathe","color":[1,2,3]}}"#
            )),
            Effect::Breathe {
                color: [1, 2, 3],
                colors: vec![],
                min: 0
            }
        );
        // Old gradients gain the new fields with defaults.
        assert_eq!(
            effect(parse(
                r#"{"type":"animation","id":"a","effect":{"kind":"gradient","colors":[[1,2,3]],"scroll":true}}"#
            )),
            Effect::Gradient {
                colors: vec![[1, 2, 3]],
                scroll: true,
                spread: 1.0,
                reverse: false
            }
        );
        assert_eq!(
            effect(parse(
                r#"{"type":"animation","id":"a","effect":{"kind":"twinkle"}}"#
            )),
            Effect::Twinkle {
                colors: default_twinkle(),
                density: 128,
                background: [0, 0, 0]
            }
        );
        assert_eq!(
            effect(parse(
                r#"{"type":"animation","id":"a","effect":{"kind":"image","asset":"breathe"}}"#
            )),
            Effect::Image {
                asset: "breathe".into(),
                interpolate: true
            }
        );
        assert_eq!(
            effect(parse(
                r#"{"type":"animation","id":"a","effect":{"kind":"sparkles"}}"#
            )),
            Effect::default()
        );
        let speed = match parse(r#"{"type":"animation","id":"a","speed":2.5}"#) {
            SourceConfig::Animation { speed, .. } => speed,
            _ => unreachable!(),
        };
        assert_eq!(speed, 2.5);
    }

    #[test]
    fn detection_accepts_signal_alias_and_partial_fields() {
        let capture: CaptureConfig = serde_json::from_str(
            r#"{"id":"tv","camera_index":0,"fps":30,
                "processor":{"iterations":{"x":4,"y":2},"sample_size":{"x":1,"y":1},"padding":{"x":0,"y":0}},
                "signal":{"detect_black":false,"frozen_after_secs":null}}"#,
        )
        .unwrap();
        assert!(!capture.detection.detect_black);
        assert_eq!(capture.detection.frozen_after_secs, None);
        assert_eq!(capture.detection.match_tolerance, 16);
        assert_eq!(capture.detection.black_after_ms, 10_000);
        let patch: CapturePatch = serde_json::from_str(r#"{"detection":{}}"#).unwrap();
        assert_eq!(patch.detection, Some(SignalDetection::default()));
    }

    #[test]
    fn no_video_source_must_be_a_non_capture_source() {
        let mut config: AppConfig = serde_json::from_str(OLD_CONFIG).unwrap();
        let device = &mut config.devices[0];
        device.no_video.action = NoVideoAction::Source { id: "red".into() };
        assert!(device.validate_sources().is_ok());
        device.no_video.action = NoVideoAction::Source { id: "sync".into() };
        assert!(device.validate_sources().is_err());
        device.no_video.action = NoVideoAction::Source { id: "gone".into() };
        assert!(device.validate_sources().is_err());
        device.reconcile_source_refs();
        assert_eq!(device.no_video.action, NoVideoAction::Off);
        assert_eq!(device.last_ambient_source.as_deref(), Some("anim"));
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
                pad_start: 0.0,
                pad_end: 0.0,
            }],
        }];
        device.selected_source = "s".into();
        assert!(matches!(
            device.validate_sources(),
            Err(AppError::Invalid(_))
        ));
    }

    #[test]
    fn zone_padding_is_validated_and_optional() {
        let json = r#"{ "edge": "top", "edge_start": 0.0, "edge_end": 1.0, "led_start": 0, "led_end": 5 }"#;
        let m: EdgeMapping = serde_json::from_str(json).unwrap();
        assert_eq!((m.pad_start, m.pad_end), (0.0, 0.0));
        assert!(!serde_json::to_string(&m).unwrap().contains("pad_"));

        let check = |pad_start: f32, pad_end: f32| {
            let mut device = strip("d", 18);
            device.sources = vec![SourceConfig::Capture {
                id: "s".into(),
                capture_id: "tv".into(),
                mappings: vec![],
                edge_mappings: vec![EdgeMapping {
                    pad_start,
                    pad_end,
                    ..m
                }],
            }];
            device.selected_source = "s".into();
            device.validate_sources()
        };
        assert!(check(1.3, 0.5).is_ok());
        assert!(check(-0.1, 0.0).is_err());
        assert!(check(3.0, 2.0).is_err(), "no LEDs left behind the screen");
        assert!(check(f32::NAN, 0.0).is_err());
    }

    #[test]
    fn aspect_ratio_defaults_to_full_frame_and_is_validated() {
        let raw = r#"{"iterations":{"x":60,"y":40},"sample_size":{"x":40,"y":40},"padding":{"x":0,"y":0}}"#;
        let processor: ProcessorConfig = serde_json::from_str(raw).unwrap();
        assert_eq!(processor.aspect_ratio, None);

        let mut capture = CaptureConfig {
            id: "tv".into(),
            input: CaptureInput::Camera,
            camera_index: 0,
            camera_name: None,
            fps: 30,
            resolution: None,
            format: None,
            processor: ProcessorConfig::default_tv(),
            detection: SignalDetection::default(),
        };
        capture.processor.aspect_ratio = Some(AspectRatio {
            width: 2.39,
            height: 1.0,
        });
        assert!(capture.validate().is_ok());
        capture.processor.aspect_ratio = Some(AspectRatio {
            width: 0.0,
            height: 9.0,
        });
        assert!(capture.validate().is_err());
        capture.processor.aspect_ratio = Some(AspectRatio {
            width: 100.0,
            height: 1.0,
        });
        assert!(capture.validate().is_err());
    }

    #[test]
    fn capture_without_camera_name_loads_as_none() {
        let raw = r#"{"id":"tv","camera_index":0,"fps":30,"processor":{"iterations":{"x":60,"y":40},"sample_size":{"x":40,"y":40},"padding":{"x":0,"y":0}}}"#;
        let capture: CaptureConfig = serde_json::from_str(raw).unwrap();
        assert_eq!(capture.camera_name, None);
    }
}
