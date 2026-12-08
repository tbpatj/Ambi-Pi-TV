use crate::animation_assets::{AssetCache, lookup_key};
use crate::config::{
    DeviceConfig, DeviceKind, EdgeMapping, Effect, LedMapping, NoVideoAction, SourceConfig,
};
use crate::device::effects::{self, RenderCtx};
use crate::device::interpolator::{
    apply_edge_mappings, apply_mappings, average_all, average_mapped, lerp_rgb,
};
use crate::device::output::{LedOutput, create_output};
use crate::device::playback::{PlaybackMachine, PlaybackState};
use crate::web_capture::{CaptureFrame, CaptureResults};
use image::Rgb;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Blend time when what the strip shows changes (capture <-> fallback <-> off,
/// or a different source is selected).
pub const CROSSFADE: Duration = Duration::from_millis(500);
/// Longest frame gap animation time advances by.
const MAX_ANIM_STEP_SECS: f64 = 0.25;
/// Re-send unchanged pixels at least this often.
pub const RENDER_KEEPALIVE: Duration = Duration::from_secs(2);

const BLACK: Rgb<u8> = Rgb([0, 0, 0]);

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ControlMode {
    #[default]
    Follow,
    Manual,
}

/// Everything a strip reads from outside during one tick.
pub struct TickContext<'a> {
    pub now: Instant,
    pub captures: &'a HashMap<String, CaptureResults>,
    pub assets: &'a AssetCache,
}

/// What the strip is drawing; a change starts a crossfade.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ContentKind {
    Manual,
    Black,
    Capture,
    Source,
}

/// Remembers the last frame sent to the output so unchanged frames can be
/// skipped (with a keepalive).
#[derive(Debug, Default)]
pub struct RenderCache {
    pixels: Vec<Rgb<u8>>,
    brightness: u8,
    powered: bool,
    at: Option<Instant>,
}

impl RenderCache {
    pub fn needs_render(
        &self,
        pixels: &[Rgb<u8>],
        brightness: u8,
        powered: bool,
        now: Instant,
    ) -> bool {
        let Some(at) = self.at else {
            return true;
        };
        if now.saturating_duration_since(at) >= RENDER_KEEPALIVE || powered != self.powered {
            return true;
        }
        if !powered {
            return false; // dark either way
        }
        brightness != self.brightness || pixels != self.pixels.as_slice()
    }

    pub fn store(&mut self, pixels: &[Rgb<u8>], brightness: u8, powered: bool, now: Instant) {
        self.pixels.clear();
        self.pixels.extend_from_slice(pixels);
        self.brightness = brightness;
        self.powered = powered;
        self.at = Some(now);
    }

    pub fn invalidate(&mut self) {
        self.at = None;
    }
}

fn gamma_lut(gamma: f32) -> [u8; 256] {
    let mut lut = [0u8; 256];
    for (i, v) in lut.iter_mut().enumerate() {
        *v = if (gamma - 1.0).abs() < 1e-6 {
            i as u8
        } else {
            ((i as f32 / 255.0).powf(gamma) * 255.0).round() as u8
        };
    }
    lut
}

fn seed_for(id: &str) -> u32 {
    // FNV-1a
    id.bytes().fold(0x811c_9dc5u32, |h, b| {
        (h ^ b as u32).wrapping_mul(0x0100_0193)
    })
}

pub struct LedStrip {
    pub config: DeviceConfig,
    /// What the strip shows (before gamma/brightness); what the API reports.
    pixels: Vec<Rgb<u8>>,
    /// What the active content wants this tick.
    target: Vec<Rgb<u8>>,
    fade_from: Vec<Rgb<u8>>,
    fade_start: Option<Instant>,
    smooth: Vec<[f32; 3]>,
    smooth_primed: bool,
    /// Gamma-corrected copy of `pixels` handed to the output.
    out: Vec<Rgb<u8>>,
    gamma_lut: [u8; 256],
    gamma_for: f32,
    render_cache: RenderCache,
    content_kind: Option<ContentKind>,
    content_source: String,
    /// Animation time (seconds x speed), accumulated per tick so a speed
    /// change continues from the current frame instead of jumping.
    anim_t: f64,
    last_tick: Instant,
    /// Varies random effects (twinkle) between strips.
    effect_salt: u32,
    playback: PlaybackMachine,
    control_mode: ControlMode,
    output: Box<dyn LedOutput>,
}

impl LedStrip {
    pub fn new(config: DeviceConfig, hardware: bool) -> Self {
        let output = create_output(&config, hardware);
        Self::with_output(config, output)
    }

    pub fn with_output(config: DeviceConfig, output: Box<dyn LedOutput>) -> Self {
        let count = config.pixel_count().max(1);
        let now = Instant::now();
        Self {
            pixels: vec![BLACK; count],
            target: vec![BLACK; count],
            fade_from: vec![BLACK; count],
            fade_start: None,
            smooth: vec![[0.0; 3]; count],
            smooth_primed: false,
            out: vec![BLACK; count],
            gamma_lut: gamma_lut(config.gamma),
            gamma_for: config.gamma,
            render_cache: RenderCache::default(),
            content_kind: None,
            content_source: String::new(),
            anim_t: 0.0,
            last_tick: now,
            effect_salt: seed_for(&config.id),
            playback: PlaybackMachine::new(now),
            control_mode: ControlMode::Follow,
            output,
            config,
        }
    }

    pub fn pixels(&self) -> &[Rgb<u8>] {
        &self.pixels
    }

    pub fn control_mode(&self) -> ControlMode {
        self.control_mode
    }

    /// Current playback state, when it started, and the source being drawn
    /// (`None` when dark or manual).
    pub fn playback(&self) -> (PlaybackState, Instant, Option<&str>) {
        let source = match self.content_kind {
            Some(ContentKind::Capture | ContentKind::Source) => Some(self.content_source.as_str()),
            _ => None,
        };
        (self.playback.state(), self.playback.since(), source)
    }

    pub fn set_control_mode(&mut self, mode: ControlMode) {
        self.control_mode = mode;
    }

    fn enter_manual(&mut self) {
        self.control_mode = ControlMode::Manual;
        self.fade_start = None;
    }

    pub fn set_led(&mut self, index: usize, color: Rgb<u8>) {
        self.enter_manual();
        if let Some(pixel) = self.pixels.get_mut(index) {
            *pixel = color;
        }
    }

    pub fn fill(&mut self, color: Rgb<u8>) {
        self.enter_manual();
        self.pixels.fill(color);
    }

    pub fn set_pixels(&mut self, colors: &[Rgb<u8>]) {
        self.enter_manual();
        let n = self.pixels.len().min(colors.len());
        self.pixels[..n].copy_from_slice(&colors[..n]);
    }

    pub fn resize_if_needed(&mut self) {
        let count = self.config.pixel_count().max(1);
        if self.pixels.len() != count {
            self.pixels.resize(count, BLACK);
            self.target.resize(count, BLACK);
            self.fade_from.resize(count, BLACK);
            self.smooth.resize(count, [0.0; 3]);
            self.out.resize(count, BLACK);
            self.smooth_primed = false;
            self.fade_start = None;
            self.render_cache.invalidate();
        }
    }

    pub fn tick(&mut self, ctx: &TickContext) {
        let now = ctx.now;
        // Capped so a stalled tick doesn't make animations leap ahead.
        let dt = now
            .saturating_duration_since(self.last_tick)
            .as_secs_f64()
            .min(MAX_ANIM_STEP_SECS);
        self.last_tick = now;

        // 1. What should we be showing?
        let (is_capture, live) = match self.config.selected() {
            Some(SourceConfig::Capture { capture_id, .. }) => (
                true,
                ctx.captures
                    .get(capture_id)
                    .is_some_and(|results| results.signal_at(now).is_live()),
            ),
            _ => (false, true),
        };
        let state = self.playback.update(
            now,
            self.control_mode == ControlMode::Manual,
            is_capture,
            live,
            self.config.no_video.auto_off_after_secs,
        );
        let (kind, source_id) = resolve_content(&self.config, state);

        // 2. Content changed: crossfade from what is on the strip now.
        if self.content_kind != Some(kind) || self.content_source != source_id {
            if kind == ContentKind::Manual {
                self.fade_start = None;
            } else {
                self.fade_from.copy_from_slice(&self.pixels);
                self.fade_start = Some(now);
            }
            self.content_kind = Some(kind);
            self.content_source.clear();
            self.content_source.push_str(source_id);
            self.anim_t = 0.0;
            self.smooth_primed = false;
        }

        // 3. Draw the content into `target`.
        match kind {
            ContentKind::Manual => {}
            ContentKind::Black => self.target.fill(BLACK),
            ContentKind::Capture => {
                // No frame yet: keep the previous target.
                if let Some(SourceConfig::Capture {
                    capture_id,
                    mappings,
                    edge_mappings,
                    ..
                }) = self.config.source(source_id)
                    && let Some(frame) = ctx.captures.get(capture_id).and_then(|r| r.latest())
                {
                    write_from_capture(
                        self.config.device_type,
                        &frame,
                        mappings,
                        edge_mappings,
                        &mut self.target,
                    );
                    smooth_in_place(
                        self.config.smoothing,
                        &mut self.smooth,
                        &mut self.smooth_primed,
                        &mut self.target,
                    );
                }
            }
            ContentKind::Source => match self.config.source(source_id) {
                Some(SourceConfig::Solid {
                    color, mappings, ..
                }) => write_solid(self.config.device_type, *color, mappings, &mut self.target),
                Some(SourceConfig::Animation {
                    effect,
                    speed,
                    mappings,
                    ..
                }) => {
                    self.anim_t += dt * *speed as f64;
                    let fx = RenderCtx {
                        t: self.anim_t,
                        salt: self.effect_salt,
                        curve: effects::envelope_gamma(self.config.gamma),
                    };
                    render_animation(effect, &fx, mappings, ctx.assets, &mut self.target);
                }
                _ => self.target.fill(BLACK),
            },
        }

        // 4. Compose (crossfade) into `pixels`.
        if kind != ContentKind::Manual {
            match self.fade_start {
                Some(start) => {
                    let k = now.saturating_duration_since(start).as_secs_f32()
                        / CROSSFADE.as_secs_f32();
                    if k >= 1.0 {
                        self.fade_start = None;
                        self.pixels.copy_from_slice(&self.target);
                    } else {
                        for ((px, from), to) in self
                            .pixels
                            .iter_mut()
                            .zip(&self.fade_from)
                            .zip(&self.target)
                        {
                            *px = lerp_rgb(*from, *to, k);
                        }
                    }
                }
                None => self.pixels.copy_from_slice(&self.target),
            }
        }

        // 5. Gamma, then hand to the output if anything changed.
        if (self.config.gamma - self.gamma_for).abs() > 1e-6 {
            self.gamma_lut = gamma_lut(self.config.gamma);
            self.gamma_for = self.config.gamma;
        }
        let lut = &self.gamma_lut;
        for (o, p) in self.out.iter_mut().zip(&self.pixels) {
            *o = Rgb([lut[p[0] as usize], lut[p[1] as usize], lut[p[2] as usize]]);
        }
        let (brightness, powered) = (self.config.brightness, self.config.powered);
        if self
            .render_cache
            .needs_render(&self.out, brightness, powered, now)
        {
            self.output.render(&self.out, brightness, powered);
            self.render_cache.store(&self.out, brightness, powered, now);
        }
    }

    pub fn blackout(&mut self) {
        self.pixels.fill(BLACK);
        self.target.fill(BLACK);
        self.fade_start = None;
        self.output.render(&self.pixels, 0, false);
        self.render_cache.invalidate();
    }
}

/// Map a playback state to the content to draw. Fallback sources must exist
/// and not be captures; otherwise the strip goes dark.
fn resolve_content(config: &DeviceConfig, state: PlaybackState) -> (ContentKind, &str) {
    let ambient = |id: &str| -> Option<&str> {
        config
            .source(id)
            .filter(|s| !s.is_capture())
            .map(|s| s.id())
    };
    match state {
        PlaybackState::Manual => (ContentKind::Manual, ""),
        PlaybackState::AutoOff => (ContentKind::Black, ""),
        PlaybackState::Syncing => match config.selected() {
            Some(source) => (ContentKind::Capture, source.id()),
            None => (ContentKind::Black, ""),
        },
        PlaybackState::Source => match config.selected() {
            Some(source) => (ContentKind::Source, source.id()),
            None => (ContentKind::Black, ""),
        },
        PlaybackState::NoVideoFallback => {
            let id = match &config.no_video.action {
                NoVideoAction::Off => None,
                NoVideoAction::Source { id } => ambient(id),
                NoVideoAction::Last => config.last_ambient_source.as_deref().and_then(ambient),
            };
            match id {
                Some(id) => (ContentKind::Source, id),
                None => (ContentKind::Black, ""),
            }
        }
    }
}

/// Exponential smoothing toward the new capture pixels; `smoothing` is the
/// share of the previous value kept each tick (0 = off).
fn smooth_in_place(
    smoothing: f32,
    smooth: &mut [[f32; 3]],
    primed: &mut bool,
    target: &mut [Rgb<u8>],
) {
    if smoothing <= 0.0 {
        return;
    }
    if !*primed {
        for (s, t) in smooth.iter_mut().zip(target.iter()) {
            *s = [t[0] as f32, t[1] as f32, t[2] as f32];
        }
        *primed = true;
        return;
    }
    let k = 1.0 - smoothing.clamp(0.0, 0.99);
    for (s, t) in smooth.iter_mut().zip(target.iter_mut()) {
        for c in 0..3 {
            s[c] += (t[c] as f32 - s[c]) * k;
            t[c] = s[c].round().clamp(0.0, 255.0) as u8;
        }
    }
}

fn write_from_capture(
    device_type: DeviceKind,
    frame: &CaptureFrame,
    mappings: &[LedMapping],
    edge_mappings: &[EdgeMapping],
    target: &mut [Rgb<u8>],
) {
    match device_type {
        DeviceKind::NonAddressable => {
            target[0] = if mappings.is_empty() && edge_mappings.is_empty() {
                frame.samples.first().copied().unwrap_or(BLACK)
            } else {
                average_all(&frame.samples, &frame.layout, mappings, edge_mappings)
            };
        }
        DeviceKind::Addressable => {
            // LEDs no mapping covers go dark.
            target.fill(BLACK);
            apply_mappings(&frame.samples, mappings, target);
            apply_edge_mappings(&frame.samples, &frame.layout, edge_mappings, target);
        }
    }
}

fn write_solid(
    device_type: DeviceKind,
    color: [u8; 3],
    mappings: &[LedMapping],
    target: &mut [Rgb<u8>],
) {
    if mappings.is_empty() {
        target.fill(Rgb(color));
        return;
    }
    let samples = [Rgb(color)];
    match device_type {
        DeviceKind::NonAddressable => target[0] = average_mapped(&samples, mappings),
        DeviceKind::Addressable => {
            target.fill(BLACK);
            apply_mappings(&samples, mappings, target);
        }
    }
}

/// Render an effect over the whole strip, or over each mapped LED range
/// (`led_start..=led_end`, reversed when `led_end < led_start`).
fn render_animation(
    effect: &Effect,
    fx: &RenderCtx,
    mappings: &[LedMapping],
    assets: &AssetCache,
    target: &mut [Rgb<u8>],
) {
    let image = match effect {
        Effect::Image { asset, .. } => assets.get(lookup_key(asset)).map(|img| img.as_ref()),
        _ => None,
    };
    if mappings.is_empty() || target.len() == 1 {
        effects::render(effect, fx, image, target);
        return;
    }
    target.fill(BLACK);
    let last = target.len() as i32 - 1;
    for m in mappings {
        let lo = m.led_start.min(m.led_end).max(0);
        let hi = m.led_start.max(m.led_end).min(last);
        if lo > hi {
            continue;
        }
        let span = &mut target[lo as usize..=hi as usize];
        // Each range gets its own random pattern.
        let fx = RenderCtx {
            salt: fx.salt.wrapping_add(lo as u32),
            ..*fx
        };
        effects::render(effect, &fx, image, span);
        if m.led_end < m.led_start {
            span.reverse();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AppConfig, NoVideoConfig};
    use crate::web_capture::signal::SignalStatus;
    use ambi_core::SampleLayout;
    use std::sync::{Arc, Mutex};

    type Log = Arc<Mutex<Vec<(Vec<Rgb<u8>>, u8, bool)>>>;

    /// Records every render call.
    struct Recorder(Log);

    impl LedOutput for Recorder {
        fn render(&mut self, pixels: &[Rgb<u8>], brightness: u8, powered: bool) {
            self.0
                .lock()
                .unwrap()
                .push((pixels.to_vec(), brightness, powered));
        }
    }

    fn device(no_video: NoVideoAction, auto_off: Option<u32>) -> DeviceConfig {
        let mut d = AppConfig::sample().devices.remove(0);
        d.led_count = Some(4);
        d.sources = vec![
            SourceConfig::Capture {
                id: "tv-sync".into(),
                capture_id: "tv".into(),
                mappings: vec![LedMapping {
                    led_start: 0,
                    led_end: 3,
                    map_start: 0,
                    map_end: 0,
                }],
                edge_mappings: vec![],
            },
            SourceConfig::Solid {
                id: "blue".into(),
                color: [0, 0, 200],
                mappings: vec![],
            },
        ];
        d.selected_source = "tv-sync".into();
        d.no_video = NoVideoConfig {
            action: no_video,
            auto_off_after_secs: auto_off,
        };
        d
    }

    fn strip(config: DeviceConfig) -> (LedStrip, Log) {
        let log: Log = Arc::default();
        (
            LedStrip::with_output(config, Box::new(Recorder(log.clone()))),
            log,
        )
    }

    fn capture_with(color: [u8; 3], status: SignalStatus, now: Instant) -> CaptureResults {
        let results = CaptureResults::new(Duration::from_secs(1));
        results.heartbeat(now);
        let layout = SampleLayout::from_iterations(1, 1);
        results.publish(
            Arc::new(CaptureFrame {
                layout,
                samples: vec![Rgb(color); 4],
                captured_at: now,
            }),
            status,
        );
        results
    }

    fn no_signal(since: Instant) -> SignalStatus {
        SignalStatus {
            state: crate::web_capture::signal::SignalState::NoSignal,
            reason: Some(crate::web_capture::signal::SignalReason::Black),
            since,
        }
    }

    #[test]
    fn no_video_fallback_auto_off_and_resume_with_crossfades() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let (mut s, _) = strip(device(
            NoVideoAction::Source { id: "blue".into() },
            Some(60),
        ));
        let assets = AssetCache::new();
        let mut caps = HashMap::new();
        let tick = |s: &mut LedStrip, caps: &HashMap<String, CaptureResults>, at| {
            s.tick(&TickContext {
                now: at,
                captures: caps,
                assets: &assets,
            })
        };

        // Live red video; fades in from black over 500 ms.
        caps.insert(
            "tv".to_string(),
            capture_with([200, 0, 0], SignalStatus::live(t0), t0),
        );
        tick(&mut s, &caps, ms(0));
        assert_eq!(s.playback().0, PlaybackState::Syncing);
        assert_eq!(s.pixels()[0], Rgb([0, 0, 0]));
        tick(&mut s, &caps, ms(250));
        assert_eq!(s.pixels()[0], Rgb([100, 0, 0]));
        tick(&mut s, &caps, ms(500));
        assert_eq!(s.pixels()[0], Rgb([200, 0, 0]));

        // Signal lost: crossfade to the blue fallback.
        caps.insert(
            "tv".to_string(),
            capture_with([0, 0, 0], no_signal(ms(1000)), ms(1000)),
        );
        tick(&mut s, &caps, ms(1000));
        let (state, _, src) = s.playback();
        assert_eq!(state, PlaybackState::NoVideoFallback);
        assert_eq!(src, Some("blue"));
        tick(&mut s, &caps, ms(1250));
        assert_eq!(s.pixels()[0], Rgb([100, 0, 100]));
        tick(&mut s, &caps, ms(1500));
        assert_eq!(s.pixels()[0], Rgb([0, 0, 200]));

        // Keep the capture alive (heartbeat) but without signal; auto-off at 60 s.
        caps["tv"].heartbeat(ms(60_999));
        tick(&mut s, &caps, ms(60_999));
        assert_eq!(s.playback().0, PlaybackState::NoVideoFallback);
        caps["tv"].heartbeat(ms(61_000));
        tick(&mut s, &caps, ms(61_000));
        assert_eq!(s.playback().0, PlaybackState::AutoOff);
        tick(&mut s, &caps, ms(61_500));
        assert_eq!(s.pixels()[0], Rgb([0, 0, 0]));
        assert!(s.config.powered, "auto-off never touches the config");

        // Video back: resumes syncing.
        caps.insert(
            "tv".to_string(),
            capture_with([0, 200, 0], SignalStatus::live(ms(70_000)), ms(70_000)),
        );
        tick(&mut s, &caps, ms(70_000));
        assert_eq!(s.playback().0, PlaybackState::Syncing);
        tick(&mut s, &caps, ms(70_500));
        assert_eq!(s.pixels()[0], Rgb([0, 200, 0]));
    }

    #[test]
    fn stale_or_missing_capture_uses_last_ambient_source() {
        let t0 = Instant::now();
        let mut config = device(NoVideoAction::Last, None);
        config.last_ambient_source = Some("blue".into());
        let (mut s, _) = strip(config);
        let assets = AssetCache::new();
        let caps = HashMap::new(); // capture not running at all
        s.tick(&TickContext {
            now: t0,
            captures: &caps,
            assets: &assets,
        });
        let (state, _, src) = s.playback();
        assert_eq!(state, PlaybackState::NoVideoFallback);
        assert_eq!(src, Some("blue"));

        // Missing last-ambient source -> off.
        s.config.last_ambient_source = None;
        s.tick(&TickContext {
            now: t0 + CROSSFADE,
            captures: &caps,
            assets: &assets,
        });
        assert_eq!(s.playback().2, None);
    }

    #[test]
    fn unchanged_frames_skip_render_but_keepalive_and_changes_render() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut config = device(NoVideoAction::Off, None);
        config.selected_source = "blue".into();
        let (mut s, log) = strip(config);
        let assets = AssetCache::new();
        let caps = HashMap::new();
        let tick = |s: &mut LedStrip, at| {
            s.tick(&TickContext {
                now: at,
                captures: &caps,
                assets: &assets,
            })
        };
        // Fade (0..500 ms) renders every tick, then the solid colour holds.
        for n in (0..=1000).step_by(100) {
            tick(&mut s, ms(n));
        }
        let after_fade = log.lock().unwrap().len();
        assert_eq!(after_fade, 6); // 0,100,...,500
        tick(&mut s, ms(1500));
        assert_eq!(log.lock().unwrap().len(), 6);
        // Keepalive 2 s after the last render.
        tick(&mut s, ms(2500));
        assert_eq!(log.lock().unwrap().len(), 7);
        // Brightness change renders immediately.
        s.config.brightness = 10;
        tick(&mut s, ms(2510));
        assert_eq!(log.lock().unwrap().len(), 8);
        // Power off renders once, then stays quiet.
        s.config.powered = false;
        tick(&mut s, ms(2520));
        tick(&mut s, ms(2530));
        let log = log.lock().unwrap();
        assert_eq!(log.len(), 9);
        assert!(!log[8].2);
    }

    #[test]
    fn render_cache_rules() {
        let t0 = Instant::now();
        let mut c = RenderCache::default();
        let a = [Rgb([1, 2, 3])];
        let b = [Rgb([1, 2, 4])];
        assert!(c.needs_render(&a, 255, true, t0));
        c.store(&a, 255, true, t0);
        assert!(!c.needs_render(&a, 255, true, t0));
        assert!(c.needs_render(&b, 255, true, t0));
        assert!(c.needs_render(&a, 254, true, t0));
        assert!(c.needs_render(&a, 255, false, t0));
        assert!(c.needs_render(&a, 255, true, t0 + RENDER_KEEPALIVE));
        c.store(&a, 255, false, t0);
        assert!(!c.needs_render(&b, 7, false, t0));
        c.invalidate();
        assert!(c.needs_render(&a, 255, false, t0));
    }

    #[test]
    fn gamma_is_applied_at_output_only() {
        let t0 = Instant::now();
        let mut config = device(NoVideoAction::Off, None);
        config.selected_source = "blue".into();
        config.gamma = 2.0;
        let (mut s, log) = strip(config);
        let assets = AssetCache::new();
        let caps = HashMap::new();
        s.tick(&TickContext {
            now: t0 + CROSSFADE,
            captures: &caps,
            assets: &assets,
        });
        // First tick starts the fade at this same instant, so tick again.
        s.tick(&TickContext {
            now: t0 + CROSSFADE * 2,
            captures: &caps,
            assets: &assets,
        });
        assert_eq!(s.pixels()[0], Rgb([0, 0, 200]));
        let out = log.lock().unwrap().last().unwrap().0[0];
        assert_eq!(out, Rgb([0, 0, 157])); // (200/255)^2 * 255
        assert_eq!(gamma_lut(1.0)[77], 77);
    }

    #[test]
    fn smoothing_blends_toward_new_values() {
        let mut smooth = vec![[0.0; 3]; 1];
        let mut primed = false;
        let mut t = vec![Rgb([100, 0, 0])];
        smooth_in_place(0.5, &mut smooth, &mut primed, &mut t);
        assert_eq!(t[0], Rgb([100, 0, 0]));
        let mut t = vec![Rgb([200, 0, 0])];
        smooth_in_place(0.5, &mut smooth, &mut primed, &mut t);
        assert_eq!(t[0], Rgb([150, 0, 0]));
        let mut t = vec![Rgb([200, 0, 0])];
        smooth_in_place(0.0, &mut smooth, &mut primed, &mut t);
        assert_eq!(t[0], Rgb([200, 0, 0]));
    }

    #[test]
    fn animation_on_mapped_ranges_and_single_pixel() {
        let assets = AssetCache::new();
        let fx = RenderCtx::at(0.0);
        let effect = Effect::Gradient {
            colors: vec![[255, 0, 0], [0, 0, 255]],
            scroll: false,
            spread: 1.0,
            reverse: false,
        };
        let mut target = vec![Rgb([9, 9, 9]); 6];
        render_animation(
            &effect,
            &fx,
            &[LedMapping {
                led_start: 4,
                led_end: 1,
                map_start: 0,
                map_end: 0,
            }],
            &assets,
            &mut target,
        );
        assert_eq!(target[0], BLACK);
        assert_eq!(target[5], BLACK);
        assert_eq!(target[4], Rgb([255, 0, 0]));
        assert_eq!(target[1], Rgb([0, 0, 255]));

        let mut one = vec![BLACK; 1];
        render_animation(&Effect::default(), &fx, &[], &assets, &mut one);
        assert_eq!(one[0], Rgb([255, 0, 0]));
    }
}
