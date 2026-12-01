//! "Is there a picture on the TV?" detection.
//!
//! [`SignalDetector`] runs in the capture thread on the raw (pre-deadzone)
//! edge samples of each processed frame. It classifies the frame (fingerprint
//! match, black, frozen) and applies enter/exit hysteresis. It takes `now` as
//! an argument so it can be tested without sleeping.
//!
//! The fourth reason, `stale` (no frames at all), can't be seen from inside a
//! stuck capture thread, so readers compute it from the frame heartbeat; see
//! `CaptureResults::signal_at`.

use crate::config::{EdgeType, Fingerprint, SignalDetection};
use crate::frame_processing::SampleLayout;
use image::Rgb;
use serde::Serialize;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SignalState {
    Live,
    NoSignal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SignalReason {
    /// No frame from the camera for over a second.
    Stale,
    /// Frame matches a learned fingerprint or the built-in colour bars.
    Fingerprint,
    /// Frame is (nearly) black.
    Black,
    /// Frame hasn't changed for `frozen_after_secs`.
    Frozen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SignalStatus {
    pub state: SignalState,
    pub reason: Option<SignalReason>,
    /// When `state` last changed.
    pub since: Instant,
}

impl SignalStatus {
    pub fn live(since: Instant) -> Self {
        Self {
            state: SignalState::Live,
            reason: None,
            since,
        }
    }

    pub fn is_live(&self) -> bool {
        self.state == SignalState::Live
    }
}

/// Mean abs per-channel difference below which consecutive frames count as
/// "unchanged" for frozen detection.
const FROZEN_EPSILON: f32 = 2.0;

const EDGES: [EdgeType; 4] = [
    EdgeType::Top,
    EdgeType::Bottom,
    EdgeType::Left,
    EdgeType::Right,
];

/// Built-in test pattern: eight equal vertical bars, left to right, in RGB.
pub const COLOR_BARS: [[u8; 3]; 8] = [
    [255, 255, 255],
    [255, 255, 0],
    [0, 255, 255],
    [0, 255, 0],
    [255, 0, 255],
    [255, 0, 0],
    [0, 0, 255],
    [0, 0, 0],
];

/// The colour-bars fingerprint: top and bottom are the eight bands, the left
/// edge sits in the white bar and the right edge in the black one.
pub fn builtin_color_bars() -> Fingerprint {
    Fingerprint {
        name: "Colour bars (built-in)".into(),
        top: COLOR_BARS.to_vec(),
        bottom: COLOR_BARS.to_vec(),
        left: vec![COLOR_BARS[0]],
        right: vec![COLOR_BARS[7]],
    }
}

/// Fingerprint entry covering edge sample `i` of `n`. Both are treated as
/// equal cells along the edge, so a fingerprint learned with a different
/// sample count (or the 8-cell bars) lines up by position.
#[inline]
fn resampled_index(i: usize, n: usize, m: usize) -> usize {
    // floor((i + 0.5) / n * m), in integers.
    ((2 * i + 1) * m / (2 * n)).min(m - 1)
}

/// Whether `samples` match `fingerprint` within a mean abs per-channel
/// difference of `tolerance`. Allocation free.
pub fn matches_fingerprint(
    samples: &[Rgb<u8>],
    layout: &SampleLayout,
    fingerprint: &Fingerprint,
    tolerance: u8,
) -> bool {
    let total = layout.len().min(samples.len());
    if total == 0 {
        return false;
    }
    let budget = tolerance as u64 * total as u64 * 3;
    let mut sum: u64 = 0;
    for edge in EDGES {
        let range = layout.edge_range(edge);
        let end = range.end.min(samples.len());
        let start = range.start.min(end);
        let edge_samples = &samples[start..end];
        let n = edge_samples.len();
        if n == 0 {
            continue;
        }
        let fp = fingerprint.edge(edge);
        if fp.is_empty() {
            return false;
        }
        for (i, sample) in edge_samples.iter().enumerate() {
            let reference = fp[resampled_index(i, n, fp.len())];
            for c in 0..3 {
                sum += (sample[c] as i32 - reference[c] as i32).unsigned_abs() as u64;
            }
        }
        if sum > budget {
            return false;
        }
    }
    sum <= budget
}

/// Mean Rec.601 luma of all samples (0 when empty).
pub fn mean_luma(samples: &[Rgb<u8>]) -> u32 {
    if samples.is_empty() {
        return 0;
    }
    let sum: u64 = samples
        .iter()
        .map(|p| (299 * p[0] as u64 + 587 * p[1] as u64 + 114 * p[2] as u64) / 1000)
        .sum();
    (sum / samples.len() as u64) as u32
}

fn mean_abs_diff(a: &[Rgb<u8>], b: &[Rgb<u8>]) -> f32 {
    if a.is_empty() || a.len() != b.len() {
        return f32::INFINITY;
    }
    let sum: u64 = a
        .iter()
        .zip(b)
        .map(|(x, y)| {
            (0..3)
                .map(|c| (x[c] as i32 - y[c] as i32).unsigned_abs() as u64)
                .sum::<u64>()
        })
        .sum();
    sum as f32 / (a.len() * 3) as f32
}

pub struct SignalDetector {
    config: SignalDetection,
    builtin: Fingerprint,
    state: SignalState,
    reason: Option<SignalReason>,
    since: Instant,
    /// When the current run of no-signal frames started (while Live).
    pending_enter: Option<Instant>,
    /// When the current run of black frames started (while Live).
    pending_black: Option<Instant>,
    /// When the current run of live frames started (while NoSignal).
    pending_exit: Option<Instant>,
    prev: Vec<Rgb<u8>>,
    prev_at: Option<Instant>,
    unchanged_since: Option<Instant>,
}

impl SignalDetector {
    pub fn new(config: SignalDetection, now: Instant) -> Self {
        Self {
            config,
            builtin: builtin_color_bars(),
            state: SignalState::Live,
            reason: None,
            since: now,
            pending_enter: None,
            pending_black: None,
            pending_exit: None,
            prev: Vec::new(),
            prev_at: None,
            unchanged_since: None,
        }
    }

    pub fn set_config(&mut self, config: SignalDetection) {
        self.config = config;
    }

    pub fn status(&self) -> SignalStatus {
        SignalStatus {
            state: self.state,
            reason: self.reason,
            since: self.since,
        }
    }

    /// Whether every frame should be decoded. False while settled in
    /// NoSignal, where the capture thread only checks about once a second;
    /// true again as soon as a live frame is seen so exiting is quick.
    pub fn wants_full_rate(&self) -> bool {
        self.state == SignalState::Live || self.pending_exit.is_some()
    }

    /// The no-signal reason this frame shows on its own, if any (no hysteresis).
    fn classify(
        &mut self,
        samples: &[Rgb<u8>],
        layout: &SampleLayout,
        now: Instant,
    ) -> Option<SignalReason> {
        // Frozen tracking has to see every processed frame, so do it first.
        let unchanged = mean_abs_diff(samples, &self.prev) < FROZEN_EPSILON;
        if unchanged {
            if self.unchanged_since.is_none() {
                self.unchanged_since = self.prev_at.or(Some(now));
            }
        } else {
            self.unchanged_since = None;
        }
        self.prev.clear();
        self.prev.extend_from_slice(samples);
        self.prev_at = Some(now);

        let tol = self.config.match_tolerance;
        if self
            .config
            .no_signal_fingerprints
            .iter()
            .any(|fp| matches_fingerprint(samples, layout, fp, tol))
            || (self.config.builtin_color_bars
                && matches_fingerprint(samples, layout, &self.builtin, tol))
        {
            return Some(SignalReason::Fingerprint);
        }
        if self.config.detect_black && mean_luma(samples) < self.config.black_threshold as u32 {
            return Some(SignalReason::Black);
        }
        if let (Some(secs), Some(start)) = (self.config.frozen_after_secs, self.unchanged_since)
            && now.saturating_duration_since(start) >= Duration::from_secs(secs as u64)
        {
            return Some(SignalReason::Frozen);
        }
        None
    }

    /// Feed one processed frame's raw edge samples; returns the debounced status.
    pub fn observe(
        &mut self,
        samples: &[Rgb<u8>],
        layout: &SampleLayout,
        now: Instant,
    ) -> SignalStatus {
        let candidate = self.classify(samples, layout, now);
        let enter_after = Duration::from_millis(self.config.enter_after_ms as u64);
        let black_after = Duration::from_millis(self.config.black_after_ms as u64);
        let exit_after = Duration::from_millis(self.config.exit_after_ms as u64);
        // Black has its own (longer) continuous timer; fingerprint and frozen
        // use `enter_after_ms` over any run of no-signal frames. Fingerprint
        // wins over black in `classify`, so a black fingerprint is fast.
        if candidate != Some(SignalReason::Black) {
            self.pending_black = None;
        }
        match (self.state, candidate) {
            (SignalState::Live, Some(reason)) => {
                let start = *self.pending_enter.get_or_insert(now);
                let (start, delay) = if reason == SignalReason::Black {
                    (*self.pending_black.get_or_insert(now), black_after)
                } else {
                    (start, enter_after)
                };
                if now.saturating_duration_since(start) >= delay {
                    self.state = SignalState::NoSignal;
                    self.reason = Some(reason);
                    self.since = now;
                    self.pending_enter = None;
                    self.pending_black = None;
                }
            }
            (SignalState::Live, None) => self.pending_enter = None,
            (SignalState::NoSignal, None) => {
                let start = *self.pending_exit.get_or_insert(now);
                if now.saturating_duration_since(start) >= exit_after {
                    self.state = SignalState::Live;
                    self.reason = None;
                    self.since = now;
                    self.pending_exit = None;
                }
            }
            (SignalState::NoSignal, Some(reason)) => {
                self.pending_exit = None;
                self.reason = Some(reason);
            }
        }
        self.status()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(c: [u8; 3]) -> Rgb<u8> {
        Rgb(c)
    }

    /// Synthetic colour-bars frame as the edge processor would sample it.
    fn bars_samples(x: usize, y: usize) -> (Vec<Rgb<u8>>, SampleLayout) {
        let layout = SampleLayout::from_iterations(x as i32, y as i32);
        let mut s = Vec::new();
        for _ in 0..2 {
            for i in 0..x {
                let f = (i as f32 + 0.5) / x as f32;
                s.push(px(COLOR_BARS[((f * 8.0) as usize).min(7)]));
            }
        }
        s.extend(std::iter::repeat_n(px(COLOR_BARS[0]), y));
        s.extend(std::iter::repeat_n(px(COLOR_BARS[7]), y));
        (s, layout)
    }

    fn uniform(x: usize, y: usize, c: [u8; 3]) -> (Vec<Rgb<u8>>, SampleLayout) {
        let layout = SampleLayout::from_iterations(x as i32, y as i32);
        (vec![px(c); 2 * x + 2 * y], layout)
    }

    fn quiet_config() -> SignalDetection {
        SignalDetection {
            builtin_color_bars: false,
            detect_black: false,
            frozen_after_secs: None,
            ..SignalDetection::default()
        }
    }

    #[test]
    fn resampled_index_maps_cells_by_position() {
        assert_eq!(resampled_index(0, 60, 8), 0);
        assert_eq!(resampled_index(59, 60, 8), 7);
        assert_eq!(resampled_index(6, 60, 8), 0); // centre at f = 0.108
        assert_eq!(resampled_index(7, 60, 8), 1); // centre at f = 0.125
        for i in 0..20 {
            assert_eq!(resampled_index(i, 20, 20), i);
        }
        assert_eq!(resampled_index(0, 1, 5), 2);
    }

    #[test]
    fn builtin_bars_match_synthetic_bars_at_several_resolutions() {
        let fp = builtin_color_bars();
        for (x, y) in [(60, 40), (16, 9), (8, 3), (100, 1)] {
            let (s, layout) = bars_samples(x, y);
            assert!(matches_fingerprint(&s, &layout, &fp, 16), "{x}x{y}");
        }
        let (s, layout) = uniform(60, 40, [40, 80, 120]);
        assert!(!matches_fingerprint(&s, &layout, &fp, 16));
    }

    #[test]
    fn learned_fingerprint_matches_across_sample_counts() {
        // Learned at 10 x 4: top is a left-to-right ramp, rest grey.
        let fp = Fingerprint {
            name: "splash".into(),
            top: (0..10).map(|i| [i as u8 * 25, 0, 0]).collect(),
            bottom: vec![[50, 50, 50]; 10],
            left: vec![[50, 50, 50]; 4],
            right: vec![[50, 50, 50]; 4],
        };
        // Current layout 40 x 16 sampling the same picture.
        let layout = SampleLayout::from_iterations(40, 16);
        let mut s: Vec<Rgb<u8>> = (0..40)
            .map(|i| {
                let f = (i as f32 + 0.5) / 40.0;
                px([((f * 10.0) as u8).min(9) * 25, 0, 0])
            })
            .collect();
        s.extend(std::iter::repeat_n(px([50, 50, 50]), 40 + 32));
        assert!(matches_fingerprint(&s, &layout, &fp, 4));

        // Shift every channel by 10: mean diff 10 -> within 16, outside 8.
        let shifted: Vec<_> = s
            .iter()
            .map(|p| px([p[0].saturating_add(10), p[1] + 10, p[2] + 10]))
            .collect();
        assert!(matches_fingerprint(&shifted, &layout, &fp, 16));
        assert!(!matches_fingerprint(&shifted, &layout, &fp, 8));
    }

    #[test]
    fn empty_fingerprint_edge_never_matches() {
        let fp = Fingerprint::default();
        let (s, layout) = uniform(4, 2, [0, 0, 0]);
        assert!(!matches_fingerprint(&s, &layout, &fp, 255));
    }

    #[test]
    fn black_is_detected_after_enter_delay_and_exits_after_exit_delay() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut d = SignalDetector::new(
            SignalDetection {
                detect_black: true,
                black_after_ms: 2000,
                ..quiet_config()
            },
            t0,
        );
        let (black, layout) = uniform(10, 5, [5, 5, 5]);
        let (bright, _) = uniform(10, 5, [100, 120, 90]);

        assert!(d.observe(&black, &layout, ms(0)).is_live());
        assert!(d.observe(&black, &layout, ms(1999)).is_live());
        let s = d.observe(&black, &layout, ms(2000));
        assert_eq!(s.state, SignalState::NoSignal);
        assert_eq!(s.reason, Some(SignalReason::Black));
        assert_eq!(s.since, ms(2000));
        assert!(!d.wants_full_rate());

        // A live frame starts the exit timer and asks for full rate.
        assert!(!d.observe(&bright, &layout, ms(3000)).is_live());
        assert!(d.wants_full_rate());
        // Interrupted by black: timer resets.
        assert!(!d.observe(&black, &layout, ms(3200)).is_live());
        assert!(!d.observe(&bright, &layout, ms(3300)).is_live());
        assert!(!d.observe(&bright, &layout, ms(3799)).is_live());
        let s = d.observe(&bright, &layout, ms(3800));
        assert!(s.is_live());
        assert_eq!(s.reason, None);
    }

    #[test]
    fn brief_black_flash_does_not_enter() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut d = SignalDetector::new(
            SignalDetection {
                detect_black: true,
                black_after_ms: 2000,
                ..quiet_config()
            },
            t0,
        );
        let (black, layout) = uniform(10, 5, [0, 0, 0]);
        let (bright, _) = uniform(10, 5, [200, 0, 0]);
        d.observe(&black, &layout, ms(0));
        d.observe(&black, &layout, ms(1500));
        d.observe(&bright, &layout, ms(1600));
        assert!(d.observe(&black, &layout, ms(2100)).is_live());
        assert!(d.observe(&black, &layout, ms(4000)).is_live());
        assert!(!d.observe(&black, &layout, ms(4100)).is_live());
    }

    #[test]
    fn black_uses_its_own_longer_delay_by_default() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut d = SignalDetector::new(SignalDetection::default(), t0);
        let (black, layout) = uniform(10, 5, [3, 3, 3]);
        let (bright, _) = uniform(10, 5, [180, 160, 140]);
        d.observe(&black, &layout, ms(0));
        // Past enter_after_ms (2 s) but well short of black_after_ms (10 s).
        assert!(d.observe(&black, &layout, ms(3000)).is_live());
        assert!(d.observe(&black, &layout, ms(9999)).is_live());
        let s = d.observe(&black, &layout, ms(10_000));
        assert_eq!(s.state, SignalState::NoSignal);
        assert_eq!(s.reason, Some(SignalReason::Black));

        // Must be continuous: a bright frame restarts the black timer.
        let mut d = SignalDetector::new(SignalDetection::default(), t0);
        d.observe(&black, &layout, ms(0));
        d.observe(&black, &layout, ms(8000));
        d.observe(&bright, &layout, ms(8100));
        assert!(d.observe(&black, &layout, ms(8200)).is_live());
        assert!(d.observe(&black, &layout, ms(18_199)).is_live());
        assert!(!d.observe(&black, &layout, ms(18_200)).is_live());
    }

    #[test]
    fn black_fingerprint_uses_the_faster_fingerprint_rule() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let (black, layout) = uniform(10, 5, [3, 3, 3]);
        let fp = Fingerprint {
            name: "black splash".into(),
            top: vec![[3, 3, 3]],
            bottom: vec![[3, 3, 3]],
            left: vec![[3, 3, 3]],
            right: vec![[3, 3, 3]],
        };
        let mut d = SignalDetector::new(
            SignalDetection {
                no_signal_fingerprints: vec![fp],
                ..SignalDetection::default()
            },
            t0,
        );
        d.observe(&black, &layout, ms(0));
        let s = d.observe(&black, &layout, ms(2000));
        assert_eq!(s.state, SignalState::NoSignal);
        assert_eq!(s.reason, Some(SignalReason::Fingerprint));
    }

    #[test]
    fn builtin_bars_trigger_fingerprint_reason() {
        let t0 = Instant::now();
        let mut d = SignalDetector::new(SignalDetection::default(), t0);
        let (s, layout) = bars_samples(60, 40);
        d.observe(&s, &layout, t0);
        let st = d.observe(&s, &layout, t0 + Duration::from_millis(2000));
        assert_eq!(st.reason, Some(SignalReason::Fingerprint));

        let mut off = SignalDetector::new(quiet_config(), t0);
        off.observe(&s, &layout, t0);
        assert!(
            off.observe(&s, &layout, t0 + Duration::from_secs(10))
                .is_live()
        );
    }

    #[test]
    fn frozen_needs_unchanged_samples_for_the_configured_time() {
        let t0 = Instant::now();
        let secs = |n| t0 + Duration::from_secs(n);
        let mut d = SignalDetector::new(
            SignalDetection {
                frozen_after_secs: Some(60),
                enter_after_ms: 0,
                ..quiet_config()
            },
            t0,
        );
        let (a, layout) = uniform(10, 5, [100, 100, 100]);
        // +1 noise is still "unchanged".
        let (a_noisy, _) = uniform(10, 5, [101, 100, 99]);
        let (b, _) = uniform(10, 5, [150, 100, 100]);

        d.observe(&a, &layout, secs(0));
        d.observe(&a_noisy, &layout, secs(30));
        assert!(d.observe(&a, &layout, secs(59)).is_live());
        let st = d.observe(&a, &layout, secs(60));
        assert_eq!(st.reason, Some(SignalReason::Frozen));
        // Content changes: back to live (exit_after 500 ms).
        d.observe(&b, &layout, secs(61));
        assert!(d.observe(&a, &layout, secs(62)).is_live());
        // The timer restarted at the change.
        assert!(d.observe(&a, &layout, secs(100)).is_live());
    }

    #[test]
    fn mean_luma_is_rec601() {
        assert_eq!(mean_luma(&[px([255, 255, 255])]), 255);
        assert_eq!(mean_luma(&[px([0, 0, 0]), px([0, 0, 0])]), 0);
        assert_eq!(mean_luma(&[px([0, 0, 255])]), 29);
    }
}
