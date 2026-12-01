//! Animation effects. Each effect is a function of elapsed time `t`
//! (seconds x speed) that fills a pixel slice of any length; positions are
//! fractions of the strip so the look is the same on 1, 30 or 300 LEDs.
//! Rendering never allocates.

use crate::config::Effect;
use crate::device::interpolator::{lerp_rgb, lerp_u8};
use image::Rgb;
use std::f64::consts::TAU;

/// Seconds for one full rainbow hue cycle at speed 1.
const RAINBOW_CYCLE_SECS: f64 = 5.0;
const BREATHE_PERIOD_SECS: f64 = 4.0;
const PULSE_PERIOD_SECS: f64 = 1.5;
/// Share of a pulse period spent ramping up.
const PULSE_ATTACK: f64 = 0.08;
const PULSE_DECAY: f64 = 6.0;
/// Seconds for a scrolling gradient to move one full strip length.
const GRADIENT_SCROLL_SECS: f64 = 10.0;
/// Fire is simulated on a fixed number of cells (then resampled to the strip)
/// so it looks the same at any length.
pub const FIRE_CELLS: usize = 32;
const FIRE_STEPS_PER_SEC: f64 = 60.0;
/// At most this many simulation steps per render; slower ticks just skip ahead.
const FIRE_MAX_STEPS_PER_RENDER: u64 = 4;

const BLACK: Rgb<u8> = Rgb([0, 0, 0]);

/// A decoded animation PNG: each row a frame, each column a position along
/// the strip. Row-major RGB (alpha dropped, as the old server did).
#[derive(Debug, Clone, PartialEq)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<Rgb<u8>>,
}

impl DecodedImage {
    pub fn row(&self, row: usize) -> &[Rgb<u8>] {
        let w = self.width as usize;
        &self.pixels[row * w..(row + 1) * w]
    }
}

/// Per-strip mutable effect state (only Fire uses it).
pub struct EffectState {
    heat: [u8; FIRE_CELLS],
    rng: u32,
    seed: u32,
    fire_steps: u64,
}

impl EffectState {
    pub fn new(seed: u32) -> Self {
        let seed = seed.max(1); // xorshift must not start at 0
        Self {
            heat: [0; FIRE_CELLS],
            rng: seed,
            seed,
            fire_steps: 0,
        }
    }

    /// Back to the start (when the active source changes).
    pub fn reset(&mut self) {
        *self = Self::new(self.seed);
    }

    fn next(&mut self) -> u32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        x
    }

    fn below(&mut self, n: u32) -> u32 {
        if n == 0 { 0 } else { self.next() % n }
    }

    fn fire_step(&mut self, cooling: u8, sparking: u8) {
        let max_cool = (cooling as u32 * 10) / FIRE_CELLS as u32 + 2;
        for i in 0..FIRE_CELLS {
            let cool = self.below(max_cool) as u8;
            self.heat[i] = self.heat[i].saturating_sub(cool);
        }
        for k in (2..FIRE_CELLS).rev() {
            self.heat[k] = ((self.heat[k - 1] as u16 + 2 * self.heat[k - 2] as u16) / 3) as u8;
        }
        if (self.next() & 0xff) < sparking as u32 {
            let y = self.below(7) as usize;
            let spark = 160 + self.below(96) as u8;
            self.heat[y] = self.heat[y].saturating_add(spark);
        }
    }
}

/// Advance time-stepped effects (Fire) to `t`. Call once per tick, before
/// [`render`] (which may be called several times, e.g. once per mapping).
pub fn advance(effect: &Effect, t: f64, state: &mut EffectState) {
    if let Effect::Fire { cooling, sparking } = effect {
        let target = (t.max(0.0) * FIRE_STEPS_PER_SEC) as u64;
        if target < state.fire_steps {
            state.fire_steps = target;
        }
        let todo = (target - state.fire_steps).min(FIRE_MAX_STEPS_PER_RENDER);
        for _ in 0..todo {
            state.fire_step(*cooling, *sparking);
        }
        state.fire_steps = target;
    }
}

/// Fill `out` with `effect` at time `t`.
pub fn render(
    effect: &Effect,
    t: f64,
    state: &EffectState,
    image: Option<&DecodedImage>,
    out: &mut [Rgb<u8>],
) {
    let n = out.len();
    if n == 0 {
        return;
    }
    match effect {
        Effect::Rainbow { spread } => {
            let base = (t / RAINBOW_CYCLE_SECS).rem_euclid(1.0) as f32;
            let spread = if spread.is_finite() { *spread } else { 1.0 };
            for (i, px) in out.iter_mut().enumerate() {
                *px = hue_to_rgb(base + spread * (i as f32 / n as f32));
            }
        }
        Effect::Breathe { color, min } => {
            let phase = (t / BREATHE_PERIOD_SECS).rem_euclid(1.0);
            let level = 0.5 - 0.5 * (TAU * phase).cos();
            let min = *min as f64 / 255.0;
            out.fill(scale(*color, (min + (1.0 - min) * level) as f32));
        }
        Effect::Pulse { color } => {
            let p = (t / PULSE_PERIOD_SECS).rem_euclid(1.0);
            let level = if p < PULSE_ATTACK {
                p / PULSE_ATTACK
            } else {
                (-(p - PULSE_ATTACK) * PULSE_DECAY).exp()
            };
            out.fill(scale(*color, level as f32));
        }
        Effect::Fire { .. } => {
            if n == 1 {
                // Single colour: the glow of the lower half of the fire.
                let half = &state.heat[..FIRE_CELLS / 2];
                let avg = half.iter().map(|&h| h as u32).sum::<u32>() / half.len() as u32;
                out[0] = heat_color(avg as u8);
                return;
            }
            let last = (FIRE_CELLS - 1) as f32;
            for (i, px) in out.iter_mut().enumerate() {
                let pos = i as f32 / (n - 1) as f32 * last;
                let i0 = pos.floor() as usize;
                let i1 = (i0 + 1).min(FIRE_CELLS - 1);
                let h = lerp_u8(state.heat[i0], state.heat[i1], pos - i0 as f32);
                *px = heat_color(h);
            }
        }
        Effect::Gradient { colors, scroll } => match colors.len() {
            0 => out.fill(BLACK),
            1 => out.fill(Rgb(colors[0])),
            k => {
                if *scroll {
                    // Cyclic: last stop blends back into the first.
                    let offset = (t / GRADIENT_SCROLL_SECS).rem_euclid(1.0) as f32;
                    for (i, px) in out.iter_mut().enumerate() {
                        let x = (i as f32 / n as f32 + offset).fract() * k as f32;
                        let j = (x.floor() as usize).min(k - 1);
                        *px = lerp_rgb(Rgb(colors[j]), Rgb(colors[(j + 1) % k]), x - j as f32);
                    }
                } else {
                    for (i, px) in out.iter_mut().enumerate() {
                        let f = if n == 1 {
                            0.5
                        } else {
                            i as f32 / (n - 1) as f32
                        };
                        let x = f * (k - 1) as f32;
                        let j = (x.floor() as usize).min(k - 2);
                        *px = lerp_rgb(Rgb(colors[j]), Rgb(colors[j + 1]), x - j as f32);
                    }
                }
            }
        },
        Effect::Image { interpolate, .. } => match image {
            Some(img) if img.width > 0 && img.height > 0 => render_image(img, t, *interpolate, out),
            _ => out.fill(BLACK),
        },
    }
}

/// One image row per second of `t`, crossfading to the next row when
/// `interpolate`, wrapping at the end; the row is resampled to `out.len()`.
pub fn render_image(img: &DecodedImage, t: f64, interpolate: bool, out: &mut [Rgb<u8>]) {
    let rows = img.height as usize;
    let t = t.max(0.0);
    let r0 = (t.floor() as u64 % rows as u64) as usize;
    let r1 = (r0 + 1) % rows;
    let frac = if interpolate { t.fract() as f32 } else { 0.0 };
    let (a, b) = (img.row(r0), img.row(r1));
    let n = out.len();
    if n == 1 {
        out[0] = lerp_rgb(average(a), average(b), frac);
        return;
    }
    let last = (a.len() - 1) as f32;
    for (i, px) in out.iter_mut().enumerate() {
        let x = i as f32 / (n - 1) as f32 * last;
        let c0 = x.floor() as usize;
        let c1 = (c0 + 1).min(a.len() - 1);
        let cf = x - c0 as f32;
        let ca = lerp_rgb(a[c0], a[c1], cf);
        let cb = lerp_rgb(b[c0], b[c1], cf);
        *px = lerp_rgb(ca, cb, frac);
    }
}

fn average(row: &[Rgb<u8>]) -> Rgb<u8> {
    if row.is_empty() {
        return BLACK;
    }
    let mut sum = [0u32; 3];
    for p in row {
        for c in 0..3 {
            sum[c] += p[c] as u32;
        }
    }
    let n = row.len() as u32;
    Rgb([(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8])
}

fn scale(color: [u8; 3], level: f32) -> Rgb<u8> {
    let level = level.clamp(0.0, 1.0);
    Rgb(color.map(|c| (c as f32 * level).round() as u8))
}

/// Fully saturated colour for `hue` in turns (wraps).
pub fn hue_to_rgb(hue: f32) -> Rgb<u8> {
    let h6 = hue.rem_euclid(1.0) * 6.0;
    let sector = (h6 as u32).min(5);
    let f = h6 - sector as f32;
    let up = (f * 255.0).round() as u8;
    let down = 255 - up;
    Rgb(match sector {
        0 => [255, up, 0],
        1 => [down, 255, 0],
        2 => [0, 255, up],
        3 => [0, down, 255],
        4 => [up, 0, 255],
        _ => [255, 0, down],
    })
}

/// FastLED's HeatColor: black -> red -> yellow -> white.
pub fn heat_color(heat: u8) -> Rgb<u8> {
    let t192 = ((heat as u16 * 191) / 255) as u8;
    let ramp = (t192 & 0x3f) << 2;
    if t192 & 0x80 != 0 {
        Rgb([255, 255, ramp])
    } else if t192 & 0x40 != 0 {
        Rgb([255, ramp, 0])
    } else {
        Rgb([ramp, 0, 0])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_effects() -> Vec<Effect> {
        vec![
            Effect::Rainbow { spread: 1.0 },
            Effect::Breathe {
                color: [0, 128, 255],
                min: 20,
            },
            Effect::Pulse { color: [255, 0, 0] },
            Effect::Fire {
                cooling: 55,
                sparking: 120,
            },
            Effect::Gradient {
                colors: vec![[255, 0, 0], [0, 255, 0], [0, 0, 255]],
                scroll: true,
            },
            Effect::Gradient {
                colors: vec![[255, 0, 0], [0, 0, 255]],
                scroll: false,
            },
            Effect::Image {
                asset: "x".into(),
                interpolate: true,
            },
        ]
    }

    fn test_image() -> DecodedImage {
        // 2 columns x 3 rows.
        DecodedImage {
            width: 2,
            height: 3,
            pixels: vec![
                Rgb([0, 0, 0]),
                Rgb([100, 0, 0]),
                Rgb([100, 100, 100]),
                Rgb([100, 100, 100]),
                Rgb([200, 200, 200]),
                Rgb([200, 200, 200]),
            ],
        }
    }

    #[test]
    fn every_effect_fills_any_length_deterministically() {
        let img = test_image();
        for effect in all_effects() {
            for len in [1usize, 30, 300] {
                let run = || {
                    let mut state = EffectState::new(1234);
                    let mut out = vec![Rgb([7, 7, 7]); len];
                    for step in 0..120 {
                        let t = step as f64 / 60.0;
                        advance(&effect, t, &mut state);
                        render(&effect, t, &state, Some(&img), &mut out);
                    }
                    out
                };
                let a = run();
                assert_eq!(a.len(), len);
                assert_eq!(a, run(), "{effect:?} len {len}");
            }
        }
    }

    #[test]
    fn rainbow_cycles_on_a_single_pixel() {
        let e = Effect::Rainbow { spread: 1.0 };
        let s = EffectState::new(1);
        let mut a = [BLACK];
        let mut b = [BLACK];
        render(&e, 0.0, &s, None, &mut a);
        render(&e, RAINBOW_CYCLE_SECS / 3.0, &s, None, &mut b);
        assert_eq!(a[0], Rgb([255, 0, 0]));
        assert_eq!(b[0], Rgb([0, 255, 0]));
    }

    #[test]
    fn rainbow_spans_the_strip_regardless_of_length() {
        let e = Effect::Rainbow { spread: 1.0 };
        let s = EffectState::new(1);
        let mut short = vec![BLACK; 6];
        let mut long = vec![BLACK; 300];
        render(&e, 0.0, &s, None, &mut short);
        render(&e, 0.0, &s, None, &mut long);
        // Same position along the strip -> same colour.
        assert_eq!(short[2], long[100]);
        assert_eq!(short[0], long[0]);
    }

    #[test]
    fn breathe_moves_between_min_and_full() {
        let e = Effect::Breathe {
            color: [200, 100, 0],
            min: 51,
        };
        let s = EffectState::new(1);
        let mut out = [BLACK];
        render(&e, 0.0, &s, None, &mut out);
        assert_eq!(out[0], Rgb([40, 20, 0]));
        render(&e, BREATHE_PERIOD_SECS / 2.0, &s, None, &mut out);
        assert_eq!(out[0], Rgb([200, 100, 0]));
    }

    #[test]
    fn pulse_attacks_then_decays() {
        let e = Effect::Pulse {
            color: [255, 255, 255],
        };
        let s = EffectState::new(1);
        let mut out = [BLACK];
        let at = |t: f64, out: &mut [Rgb<u8>; 1]| {
            render(&e, t, &s, None, out);
            out[0][0]
        };
        let peak = at(PULSE_ATTACK * PULSE_PERIOD_SECS, &mut out);
        assert_eq!(peak, 255);
        assert!(at(0.5, &mut out) < peak);
        assert!(at(1.0, &mut out) < at(0.5, &mut out));
    }

    #[test]
    fn fire_with_same_seed_is_identical_and_different_seeds_differ() {
        let e = Effect::Fire {
            cooling: 55,
            sparking: 120,
        };
        let run = |seed| {
            let mut s = EffectState::new(seed);
            let mut out = vec![BLACK; 50];
            for step in 0..300 {
                advance(&e, step as f64 / 60.0, &mut s);
            }
            render(&e, 5.0, &s, None, &mut out);
            out
        };
        assert_eq!(run(42), run(42));
        assert_ne!(run(42), run(7));
        assert!(run(42).iter().any(|p| p[0] > 0), "fire should glow");
    }

    #[test]
    fn image_rows_crossfade_and_wrap() {
        let img = test_image();
        let mut out = vec![BLACK; 3];
        render_image(&img, 0.0, true, &mut out);
        assert_eq!(out, vec![Rgb([0, 0, 0]), Rgb([50, 0, 0]), Rgb([100, 0, 0])]);
        render_image(&img, 0.5, true, &mut out);
        assert_eq!(out[0], Rgb([50, 50, 50]));
        render_image(&img, 0.5, false, &mut out);
        assert_eq!(out[0], Rgb([0, 0, 0]));
        // Row 2 -> row 0 wraps.
        render_image(&img, 2.5, true, &mut out);
        assert_eq!(out[0], Rgb([100, 100, 100]));
        assert_eq!(out[2], Rgb([150, 100, 100]));
        render_image(&img, 4.0, true, &mut out); // 4 mod 3 = row 1
        assert_eq!(out[1], Rgb([100, 100, 100]));
        // Single pixel = row average.
        let mut one = [BLACK];
        render_image(&img, 0.0, true, &mut one);
        assert_eq!(one[0], Rgb([50, 0, 0]));
    }

    #[test]
    fn static_gradient_hits_both_ends() {
        let e = Effect::Gradient {
            colors: vec![[255, 0, 0], [0, 0, 255]],
            scroll: false,
        };
        let s = EffectState::new(1);
        let mut out = vec![BLACK; 5];
        render(&e, 10.0, &s, None, &mut out);
        assert_eq!(out[0], Rgb([255, 0, 0]));
        assert_eq!(out[4], Rgb([0, 0, 255]));
        assert_eq!(out[2], Rgb([128, 0, 128]));
    }

    #[test]
    fn missing_image_renders_black() {
        let e = Effect::Image {
            asset: "nope".into(),
            interpolate: true,
        };
        let mut out = vec![Rgb([9, 9, 9]); 4];
        render(&e, 1.0, &EffectState::new(1), None, &mut out);
        assert!(out.iter().all(|p| *p == BLACK));
    }
}
