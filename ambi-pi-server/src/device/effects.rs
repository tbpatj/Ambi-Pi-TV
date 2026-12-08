//! Animation effects.
//!
//! Every effect is a pure function of animation time `t` (seconds, already
//! multiplied by the source's speed): no per-strip state, no allocation, and
//! the same `t` always draws the same frame. The strip accumulates `t` from
//! frame deltas, so changing the speed never makes an effect jump.
//!
//! Positions are fractions of the strip so most effects look the same on 1,
//! 30 or 300 LEDs. Twinkle and Chase are deliberately per-LED (density and
//! spacing are counted in LEDs). Each effect also does something sensible on a
//! single pixel (non-addressable strips).
//!
//! The designs follow well-known open-source effects: Twinkle is modelled on
//! FastLED/WLED "TwinkleFox" (stateless per-pixel clocks), Comet on the Larson
//! scanner / WLED "Lighthouse", Chase on the theatre chase and Flow on WLED's
//! noise palettes, with sub-pixel anti-aliasing added so motion glides
//! instead of stepping LED to LED.

use crate::config::Effect;
use crate::device::interpolator::lerp_rgb;
use image::Rgb;
use std::f64::consts::TAU;

/// Seconds for one full rainbow hue cycle at speed 1.
const RAINBOW_CYCLE_SECS: f64 = 5.0;
const BREATHE_PERIOD_SECS: f64 = 4.0;
const PULSE_PERIOD_SECS: f64 = 1.5;
/// Share of a pulse period spent ramping up.
const PULSE_ATTACK: f64 = 0.08;
const PULSE_DECAY: f64 = 6.0;
/// Share of a breath (from the darkest point) over which the next colour blends in.
const BREATHE_COLOR_BLEND: f64 = 0.25;
/// Seconds for a scrolling gradient to move one full strip length.
const GRADIENT_SCROLL_SECS: f64 = 10.0;
/// Seconds per colour in a colour fade.
const FADE_STEP_SECS: f64 = 3.0;
/// Average seconds for one twinkle (rise and fall).
const TWINKLE_SECS: f64 = 2.5;
/// Seconds for a comet to cross the strip once.
const COMET_SECS: f64 = 2.5;
/// Smallest comet head, as a fraction of the strip (on long strips the head
/// spans a few LEDs so it glides rather than hopping pixel to pixel).
const COMET_MIN_HEAD: f64 = 0.02;
const CHASE_LEDS_PER_SEC: f64 = 6.0;
/// Noise-field units per second for Flow (how fast the pattern evolves).
const FLOW_EVOLVE: f64 = 0.25;
/// Strip lengths per second the Flow pattern drifts sideways.
const FLOW_DRIFT: f64 = 0.03;
/// Palette turns per second Flow slowly rotates through.
const FLOW_CYCLE: f64 = 0.02;

/// Perceived brightness is roughly output^(1/2.2); brightness envelopes
/// (breathe, twinkle, comet tails) are shaped so a fade looks even.
pub const PERCEPTUAL_GAMMA: f32 = 2.2;

const BLACK: Rgb<u8> = Rgb([0, 0, 0]);
const WHITE_PALETTE: [[u8; 3]; 1] = [[255, 255, 255]];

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

/// Per-frame inputs shared by every effect.
#[derive(Debug, Clone, Copy)]
pub struct RenderCtx {
    /// Animation time in seconds (speed already applied).
    pub t: f64,
    /// Varies the random pattern (twinkles) between strips and mapped ranges.
    pub salt: u32,
    /// Exponent applied to brightness envelopes so fades look even. The strip
    /// sets it from its output gamma so the two don't stack (see
    /// [`envelope_gamma`]).
    pub curve: f32,
}

impl RenderCtx {
    pub fn at(t: f64) -> Self {
        Self {
            t,
            salt: 0,
            curve: PERCEPTUAL_GAMMA,
        }
    }

    fn shape(&self, level: f64) -> f64 {
        level.clamp(0.0, 1.0).powf(self.curve as f64)
    }
}

/// Envelope exponent for a strip with output `gamma`: together they make
/// about [`PERCEPTUAL_GAMMA`], so a strip already gamma-corrected gets
/// (nearly) linear envelopes and an uncorrected one gets the full curve.
pub fn envelope_gamma(gamma: f32) -> f32 {
    if gamma.is_finite() && gamma > 0.0 {
        (PERCEPTUAL_GAMMA / gamma).max(1.0)
    } else {
        PERCEPTUAL_GAMMA
    }
}

/// Fill `out` with `effect` at `ctx.t`.
pub fn render(effect: &Effect, ctx: &RenderCtx, image: Option<&DecodedImage>, out: &mut [Rgb<u8>]) {
    let n = out.len();
    if n == 0 {
        return;
    }
    let t = ctx.t.max(0.0);
    match effect {
        Effect::Rainbow {
            spread,
            saturation,
            reverse,
        } => {
            let turn = (t / RAINBOW_CYCLE_SECS).rem_euclid(1.0) as f32;
            let base = if *reverse { -turn } else { turn };
            let spread = finite_or(*spread, 1.0);
            let white = 1.0 - *saturation as f32 / 255.0;
            for (i, px) in out.iter_mut().enumerate() {
                let c = hue_to_rgb(base + spread * pos(i, n));
                *px = lerp_rgb(c, Rgb([255; 3]), white);
            }
        }
        Effect::Breathe { color, colors, min } => {
            let palette = palette_or(colors, color);
            let cycles = t / BREATHE_PERIOD_SECS;
            let phase = cycles.fract();
            let level = ctx.shape(0.5 - 0.5 * (TAU * phase).cos());
            let min = *min as f64 / 255.0;
            // The next colour blends in around the darkest point of the breath.
            let k = cycles.floor() as usize;
            let c = if palette.len() > 1 {
                let blend = smoothstep((phase / BREATHE_COLOR_BLEND) as f32);
                let prev = palette[(k + palette.len() - 1) % palette.len()];
                lerp_rgb(Rgb(prev), Rgb(palette[k % palette.len()]), blend)
            } else {
                Rgb(palette[0])
            };
            out.fill(scale(c, (min + (1.0 - min) * level) as f32));
        }
        Effect::Pulse { color, colors } => {
            let palette = palette_or(colors, color);
            let cycles = t / PULSE_PERIOD_SECS;
            let p = cycles.fract();
            // Switch colour while dark (end of the decay).
            let c = palette[cycles.floor() as usize % palette.len()];
            let level = if p < PULSE_ATTACK {
                smoothstep((p / PULSE_ATTACK) as f32) as f64
            } else {
                (-(p - PULSE_ATTACK) * PULSE_DECAY).exp()
            };
            out.fill(scale(Rgb(c), level as f32));
        }
        Effect::Gradient {
            colors,
            scroll,
            spread,
            reverse,
        } => match colors.len() {
            0 => out.fill(BLACK),
            1 => out.fill(Rgb(colors[0])),
            _ => {
                let spread = finite_or(*spread, 1.0).clamp(0.05, 20.0);
                if *scroll {
                    // Cyclic: the last stop blends back into the first.
                    let mut offset = (t / GRADIENT_SCROLL_SECS).rem_euclid(1.0) as f32;
                    if *reverse {
                        offset = -offset;
                    }
                    for (i, px) in out.iter_mut().enumerate() {
                        let x = (pos(i, n) * spread + offset).rem_euclid(1.0);
                        *px = palette_cyclic(colors, x);
                    }
                } else {
                    for (i, px) in out.iter_mut().enumerate() {
                        let mut f = if n == 1 {
                            0.5
                        } else {
                            i as f32 / (n - 1) as f32
                        };
                        if *reverse {
                            f = 1.0 - f;
                        }
                        // Repeats mirror (A→B→A…) so there is no hard edge.
                        let m = (f * spread).rem_euclid(2.0);
                        *px = palette_linear(colors, if m > 1.0 { 2.0 - m } else { m });
                    }
                }
            }
        },
        Effect::Fade { colors, hold } => {
            let palette = palette_of(colors);
            let steps = t / FADE_STEP_SECS;
            let k = steps.floor() as usize;
            let hold = (*hold as f32 / 255.0).min(0.95);
            let f = steps.fract() as f32;
            let blend = if f < hold {
                0.0
            } else {
                smoothstep((f - hold) / (1.0 - hold))
            };
            let a = palette[k % palette.len()];
            let b = palette[(k + 1) % palette.len()];
            out.fill(lerp_rgb(Rgb(a), Rgb(b), blend));
        }
        Effect::Twinkle {
            colors,
            density,
            background,
        } => {
            let palette = palette_of(colors);
            let bg = Rgb(*background);
            let salt = hash(ctx.salt ^ 0x5bd1_e995);
            for (i, px) in out.iter_mut().enumerate() {
                // Each LED has its own clock offset and rate, so twinkles
                // never sync up; each cycle decides afresh whether it lights.
                let h = hash(i as u32 ^ salt);
                let offset = (h & 0xffff) as f64 / 65536.0;
                let rate = 0.6 + ((h >> 16) & 0xff) as f64 / 255.0 * 0.8;
                let clock = t / TWINKLE_SECS * rate + offset;
                let cycle = clock.floor() as u64 as u32;
                let h2 = hash(h ^ cycle.wrapping_mul(0x9e37_79b9));
                if (h2 & 0xff) >= *density as u32 {
                    *px = bg;
                    continue;
                }
                // Quick rise, slower fall (TwinkleFox's 1/3 : 2/3 shape).
                let ph = clock.fract();
                let tri = if ph < 1.0 / 3.0 {
                    ph * 3.0
                } else {
                    1.0 - (ph - 1.0 / 3.0) * 1.5
                };
                let level = ctx.shape(smoothstep(tri as f32) as f64);
                let c = palette[(h2 >> 8) as usize % palette.len()];
                *px = lerp_rgb(bg, Rgb(c), level as f32);
            }
        }
        Effect::Comet {
            color,
            tail,
            bounce,
            background,
        } => {
            let bg = Rgb(*background);
            let tail = finite_or(*tail, 0.3).clamp(0.02, 2.0) as f64;
            let head = (1.0 / n as f64).max(COMET_MIN_HEAD);
            // Head position along the path; one unit = one strip length.
            let s = t / COMET_SECS;
            for (i, px) in out.iter_mut().enumerate() {
                let x = (i as f64 + 0.5) / n as f64;
                // Path distance since the head last passed this LED, and
                // until it next does. Bouncing visits x going out and 2 - x
                // coming back, so the tail follows the head around the turn.
                let (behind, ahead) = if *bounce {
                    (
                        (s - x).rem_euclid(2.0).min((s - (2.0 - x)).rem_euclid(2.0)),
                        (x - s).rem_euclid(2.0).min((2.0 - x - s).rem_euclid(2.0)),
                    )
                } else {
                    let b = (s - x).rem_euclid(1.0);
                    (b, 1.0 - b)
                };
                // The tail fades evenly in perceived brightness over `tail`.
                // The leading edge is plain coverage (linear light) over one
                // head width, so the head glides between LEDs.
                let d = (behind - head * 0.5).max(0.0);
                let mut level = ctx.shape(1.0 - d / tail);
                if ahead < head {
                    level = level.max(1.0 - ahead / head);
                }
                *px = lerp_rgb(bg, Rgb(*color), level as f32);
            }
        }
        Effect::Chase {
            colors,
            background,
            spacing,
            size,
        } => {
            let palette = palette_of(colors);
            let spacing = (*spacing).max(2) as f64;
            let size = (*size as f64).clamp(1.0, spacing - 1.0);
            let head = t * CHASE_LEDS_PER_SEC;
            let bg = rgb_f32(*background);
            for (i, px) in out.iter_mut().enumerate() {
                // Segments cover [head + m*spacing, + size); this LED covers
                // [i, i + 1). Partial cover = partial brightness (smooth).
                let rel = i as f64 - head;
                let m = (rel / spacing).floor();
                let r = rel - m * spacing;
                let own = overlap(r, r + 1.0, 0.0, size) as f32;
                let next = overlap(r, r + 1.0, spacing, spacing + size) as f32;
                let ca = rgb_f32(palette[(m as i64).rem_euclid(palette.len() as i64) as usize]);
                let cb = rgb_f32(palette[(m as i64 + 1).rem_euclid(palette.len() as i64) as usize]);
                let mut c = [0.0f32; 3];
                for ch in 0..3 {
                    c[ch] = bg[ch] + own * (ca[ch] - bg[ch]) + next * (cb[ch] - bg[ch]);
                }
                *px = Rgb(c.map(|v| v.round().clamp(0.0, 255.0) as u8));
            }
        }
        Effect::Flow { colors, scale } => {
            let palette = palette_of(colors);
            let scale = finite_or(*scale, 2.0).clamp(0.1, 20.0) as f64;
            let y = t * FLOW_EVOLVE;
            let drift = t * FLOW_DRIFT;
            let cycle = t * FLOW_CYCLE;
            let salt = hash(ctx.salt ^ 0x27d4_eb2f);
            for (i, px) in out.iter_mut().enumerate() {
                let x = (pos(i, n) as f64 + drift) * scale;
                let v = (2.0 * value_noise(x, y, salt)
                    + value_noise(x * 2.0 + 17.3, y * 2.0 + 5.1, salt))
                    / 3.0;
                // Noise clusters around 0.5; stretch it so every colour shows.
                let u = (v as f64 * 1.6 + cycle).rem_euclid(1.0) as f32;
                *px = palette_cyclic(palette, u);
            }
        }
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

/// Position of LED `i` of `n` as a fraction of the strip, for cyclic effects.
fn pos(i: usize, n: usize) -> f32 {
    i as f32 / n as f32
}

fn finite_or(v: f32, fallback: f32) -> f32 {
    if v.is_finite() { v } else { fallback }
}

fn smoothstep(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// `colors`, or white when empty.
fn palette_of(colors: &[[u8; 3]]) -> &[[u8; 3]] {
    if colors.is_empty() {
        &WHITE_PALETTE
    } else {
        colors
    }
}

/// `colors`, or just `single` when empty (effects that started with one colour).
fn palette_or<'a>(colors: &'a [[u8; 3]], single: &'a [u8; 3]) -> &'a [[u8; 3]] {
    if colors.is_empty() {
        std::slice::from_ref(single)
    } else {
        colors
    }
}

/// `x` in 0..=1 from the first stop to the last.
fn palette_linear(colors: &[[u8; 3]], x: f32) -> Rgb<u8> {
    let k = colors.len();
    if k == 1 {
        return Rgb(colors[0]);
    }
    let x = x.clamp(0.0, 1.0) * (k - 1) as f32;
    let j = (x.floor() as usize).min(k - 2);
    lerp_rgb(Rgb(colors[j]), Rgb(colors[j + 1]), x - j as f32)
}

/// `x` in 0..1 around a loop of stops (the last blends back into the first).
fn palette_cyclic(colors: &[[u8; 3]], x: f32) -> Rgb<u8> {
    let k = colors.len();
    let x = x.rem_euclid(1.0) * k as f32;
    let j = (x.floor() as usize).min(k - 1);
    lerp_rgb(Rgb(colors[j]), Rgb(colors[(j + 1) % k]), x - j as f32)
}

fn overlap(a0: f64, a1: f64, b0: f64, b1: f64) -> f64 {
    (a1.min(b1) - a0.max(b0)).max(0.0)
}

fn rgb_f32(c: [u8; 3]) -> [f32; 3] {
    c.map(|v| v as f32)
}

/// Integer hash (lowbias32): well-mixed bits from consecutive inputs.
fn hash(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    x
}

/// Smooth 2D value noise in 0..=1 (lattice values, smootherstep blending).
fn value_noise(x: f64, y: f64, salt: u32) -> f32 {
    let (xf, yf) = (x.floor(), y.floor());
    let (ix, iy) = (xf as i64 as u32, yf as i64 as u32);
    let corner = |dx: u32, dy: u32| {
        let h = hash(ix.wrapping_add(dx) ^ hash(iy.wrapping_add(dy) ^ salt));
        (h >> 8) as f32 / (1u32 << 24) as f32
    };
    let fade = |v: f64| {
        let v = v as f32;
        v * v * v * (v * (v * 6.0 - 15.0) + 10.0)
    };
    let (u, v) = (fade(x - xf), fade(y - yf));
    let top = corner(0, 0) + (corner(1, 0) - corner(0, 0)) * u;
    let bottom = corner(0, 1) + (corner(1, 1) - corner(0, 1)) * u;
    top + (bottom - top) * v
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

fn scale(color: Rgb<u8>, level: f32) -> Rgb<u8> {
    let level = level.clamp(0.0, 1.0);
    Rgb(color.0.map(|c| (c as f32 * level).round() as u8))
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

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [u8; 3] = [255, 0, 0];
    const BLUE: [u8; 3] = [0, 0, 255];

    fn all_effects() -> Vec<Effect> {
        vec![
            Effect::Rainbow {
                spread: 1.0,
                saturation: 200,
                reverse: true,
            },
            Effect::Breathe {
                color: [0, 128, 255],
                colors: vec![RED, BLUE],
                min: 20,
            },
            Effect::Pulse {
                color: RED,
                colors: vec![],
            },
            Effect::Gradient {
                colors: vec![RED, [0, 255, 0], BLUE],
                scroll: true,
                spread: 2.0,
                reverse: true,
            },
            Effect::Gradient {
                colors: vec![RED, BLUE],
                scroll: false,
                spread: 1.5,
                reverse: false,
            },
            Effect::Fade {
                colors: vec![RED, BLUE],
                hold: 64,
            },
            Effect::Twinkle {
                colors: vec![RED, BLUE],
                density: 128,
                background: [5, 5, 5],
            },
            Effect::Comet {
                color: RED,
                tail: 0.3,
                bounce: true,
                background: [0, 0, 0],
            },
            Effect::Comet {
                color: RED,
                tail: 0.3,
                bounce: false,
                background: [0, 0, 0],
            },
            Effect::Chase {
                colors: vec![RED, BLUE],
                background: [0, 0, 0],
                spacing: 4,
                size: 2,
            },
            Effect::Flow {
                colors: vec![RED, BLUE, [0, 255, 0]],
                scale: 2.0,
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

    fn draw(effect: &Effect, t: f64, len: usize) -> Vec<Rgb<u8>> {
        let mut out = vec![Rgb([7, 7, 7]); len];
        render(effect, &RenderCtx::at(t), None, &mut out);
        out
    }

    fn max_step(a: &[Rgb<u8>], b: &[Rgb<u8>]) -> u8 {
        a.iter()
            .zip(b)
            .flat_map(|(p, q)| (0..3).map(move |c| p[c].abs_diff(q[c])))
            .max()
            .unwrap_or(0)
    }

    #[test]
    fn every_effect_fills_any_length_deterministically() {
        let img = test_image();
        for effect in all_effects() {
            for len in [1usize, 30, 300] {
                let run = || {
                    let mut out = vec![Rgb([7, 7, 7]); len];
                    for step in 0..120 {
                        let t = step as f64 / 60.0;
                        render(&effect, &RenderCtx::at(t), Some(&img), &mut out);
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
    fn effects_change_gradually_between_frames() {
        // At 60 fps no LED should jump by much per frame. Pulse's attack is
        // meant to snap; a comet head crosses an LED in a few frames, so up
        // to ~1/3 of full scale per frame is expected there.
        for effect in all_effects() {
            if matches!(effect, Effect::Pulse { .. } | Effect::Image { .. }) {
                continue;
            }
            let mut prev = draw(&effect, 1.0, 60);
            for step in 1..600 {
                let t = 1.0 + step as f64 / 60.0;
                let next = draw(&effect, t, 60);
                let jump = max_step(&prev, &next);
                assert!(jump <= 100, "{effect:?} jumped {jump} at t={t}");
                prev = next;
            }
        }
    }

    #[test]
    fn rainbow_cycles_on_a_single_pixel() {
        let e = Effect::Rainbow {
            spread: 1.0,
            saturation: 255,
            reverse: false,
        };
        assert_eq!(draw(&e, 0.0, 1)[0], Rgb([255, 0, 0]));
        assert_eq!(draw(&e, RAINBOW_CYCLE_SECS / 3.0, 1)[0], Rgb([0, 255, 0]));
        let reversed = Effect::Rainbow {
            spread: 1.0,
            saturation: 255,
            reverse: true,
        };
        assert_eq!(
            draw(&reversed, RAINBOW_CYCLE_SECS / 3.0, 1)[0],
            Rgb([0, 0, 255])
        );
        let pastel = Effect::Rainbow {
            spread: 1.0,
            saturation: 0,
            reverse: false,
        };
        assert_eq!(draw(&pastel, 1.0, 1)[0], Rgb([255, 255, 255]));
    }

    #[test]
    fn rainbow_spans_the_strip_regardless_of_length() {
        let e = Effect::Rainbow {
            spread: 1.0,
            saturation: 255,
            reverse: false,
        };
        let short = draw(&e, 0.0, 6);
        let long = draw(&e, 0.0, 300);
        assert_eq!(short[2], long[100]);
        assert_eq!(short[0], long[0]);
    }

    #[test]
    fn breathe_moves_between_min_and_full_and_cycles_colours() {
        let e = Effect::Breathe {
            color: [200, 100, 0],
            colors: vec![],
            min: 51,
        };
        assert_eq!(draw(&e, 0.0, 1)[0], Rgb([40, 20, 0]));
        assert_eq!(
            draw(&e, BREATHE_PERIOD_SECS / 2.0, 1)[0],
            Rgb([200, 100, 0])
        );

        let e = Effect::Breathe {
            color: [0, 0, 0],
            colors: vec![RED, BLUE],
            min: 0,
        };
        assert_eq!(draw(&e, BREATHE_PERIOD_SECS * 0.5, 1)[0], Rgb(RED));
        assert_eq!(draw(&e, BREATHE_PERIOD_SECS * 1.5, 1)[0], Rgb(BLUE));
        assert_eq!(draw(&e, BREATHE_PERIOD_SECS * 2.5, 1)[0], Rgb(RED));
    }

    #[test]
    fn breathe_fade_is_perceptually_shaped() {
        let e = Effect::Breathe {
            color: [255, 255, 255],
            colors: vec![],
            min: 0,
        };
        // A quarter of the way is half the sine; shaped it is well below half.
        let quarter = draw(&e, BREATHE_PERIOD_SECS / 4.0, 1)[0][0];
        assert!(quarter < 70, "{quarter}");
        let mut linear = [BLACK];
        let ctx = RenderCtx {
            curve: 1.0,
            ..RenderCtx::at(BREATHE_PERIOD_SECS / 4.0)
        };
        render(&e, &ctx, None, &mut linear);
        assert_eq!(linear[0][0], 128);
    }

    #[test]
    fn envelope_gamma_does_not_stack_with_output_gamma() {
        assert_eq!(envelope_gamma(1.0), PERCEPTUAL_GAMMA);
        assert_eq!(envelope_gamma(2.2), 1.0);
        assert_eq!(envelope_gamma(3.0), 1.0);
        assert!((envelope_gamma(1.1) - 2.0).abs() < 1e-6);
    }

    #[test]
    fn pulse_attacks_then_decays_and_cycles_colours() {
        let e = Effect::Pulse {
            color: [255, 255, 255],
            colors: vec![],
        };
        let at = |t: f64| draw(&e, t, 1)[0][0];
        let peak = at(PULSE_ATTACK * PULSE_PERIOD_SECS);
        assert_eq!(peak, 255);
        assert!(at(0.5) < peak);
        assert!(at(1.0) < at(0.5));

        let e = Effect::Pulse {
            color: [0, 0, 0],
            colors: vec![RED, BLUE],
        };
        let peak = PULSE_ATTACK * PULSE_PERIOD_SECS;
        assert_eq!(draw(&e, peak, 1)[0], Rgb(RED));
        assert_eq!(draw(&e, PULSE_PERIOD_SECS + peak, 1)[0], Rgb(BLUE));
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
    fn static_gradient_hits_both_ends_and_mirrors_repeats() {
        let g = |spread, reverse| Effect::Gradient {
            colors: vec![RED, BLUE],
            scroll: false,
            spread,
            reverse,
        };
        let out = draw(&g(1.0, false), 10.0, 5);
        assert_eq!(out[0], Rgb(RED));
        assert_eq!(out[4], Rgb(BLUE));
        assert_eq!(out[2], Rgb([128, 0, 128]));

        let out = draw(&g(1.0, true), 0.0, 5);
        assert_eq!(out[0], Rgb(BLUE));
        assert_eq!(out[4], Rgb(RED));

        // Twice along the strip: red → blue → red.
        let out = draw(&g(2.0, false), 0.0, 5);
        assert_eq!(out[0], Rgb(RED));
        assert_eq!(out[2], Rgb(BLUE));
        assert_eq!(out[4], Rgb(RED));
    }

    #[test]
    fn scrolling_gradient_moves_both_ways() {
        let g = |reverse| Effect::Gradient {
            colors: vec![RED, BLUE],
            scroll: true,
            spread: 1.0,
            reverse,
        };
        let quarter = GRADIENT_SCROLL_SECS / 4.0;
        // Forward: the colour at LED 25 moves to LED 0.
        assert_eq!(
            draw(&g(false), quarter, 100)[0],
            draw(&g(false), 0.0, 100)[25]
        );
        assert_eq!(
            draw(&g(true), quarter, 100)[25],
            draw(&g(true), 0.0, 100)[0]
        );
    }

    #[test]
    fn fade_holds_then_blends_to_the_next_colour() {
        let e = Effect::Fade {
            colors: vec![RED, BLUE],
            hold: 128,
        };
        assert_eq!(draw(&e, 0.0, 3)[0], Rgb(RED));
        assert_eq!(draw(&e, FADE_STEP_SECS * 0.45, 3)[0], Rgb(RED));
        let mid = draw(&e, FADE_STEP_SECS * 0.75, 3)[0];
        assert!(mid[0] > 0 && mid[2] > 0, "{mid:?}");
        assert_eq!(draw(&e, FADE_STEP_SECS, 3)[1], Rgb(BLUE));
        assert_eq!(draw(&e, FADE_STEP_SECS * 2.0, 1)[0], Rgb(RED));
    }

    #[test]
    fn twinkle_density_controls_how_many_light() {
        let lit = |density| {
            let e = Effect::Twinkle {
                colors: vec![[255, 255, 255]],
                density,
                background: [0, 0, 0],
            };
            (0..60)
                .flat_map(|f| draw(&e, 3.0 + f as f64 * 0.1, 200))
                .filter(|p| p[0] > 0)
                .count()
        };
        assert_eq!(lit(0), 0);
        let (some, many) = (lit(60), lit(220));
        assert!(some > 0 && many > some * 2, "{some} {many}");

        // Different salts give different patterns.
        let e = Effect::Twinkle {
            colors: vec![[255, 255, 255]],
            density: 128,
            background: [0, 0, 0],
        };
        let mut a = vec![BLACK; 50];
        let mut b = vec![BLACK; 50];
        render(&e, &RenderCtx::at(4.0), None, &mut a);
        render(
            &e,
            &RenderCtx {
                salt: 9,
                ..RenderCtx::at(4.0)
            },
            None,
            &mut b,
        );
        assert_ne!(a, b);
    }

    #[test]
    fn comet_head_moves_and_leaves_a_fading_tail() {
        let e = Effect::Comet {
            color: [255, 255, 255],
            tail: 0.3,
            bounce: false,
            background: [0, 0, 0],
        };
        // Halfway across: the head is near LED 50, the tail behind it.
        let out = draw(&e, COMET_SECS * 0.5, 100);
        let brightest = (0..100).max_by_key(|&i| out[i][0]).unwrap();
        assert!((48..=50).contains(&brightest), "{brightest}");
        assert!(out[40][0] > out[30][0]);
        assert!(out[30][0] > 0);
        assert_eq!(out[10][0], 0, "beyond the tail");
        assert_eq!(out[60][0], 0, "ahead of the head");
    }

    #[test]
    fn bouncing_comet_tail_follows_the_turn() {
        let e = Effect::Comet {
            color: [255, 255, 255],
            tail: 0.3,
            bounce: true,
            background: [0, 0, 0],
        };
        // Just after bouncing off the far end, heading back: the tail is
        // bunched at the end, not wrapped to the start.
        let out = draw(&e, COMET_SECS * 1.1, 100);
        assert!(out[95][0] > 0);
        assert_eq!(out[5][0], 0);
        let brightest = (0..100).max_by_key(|&i| out[i][0]).unwrap();
        assert!((88..=91).contains(&brightest), "{brightest}");
    }

    #[test]
    fn chase_segments_glide_and_keep_their_colour() {
        let e = Effect::Chase {
            colors: vec![RED, BLUE],
            background: [0, 0, 0],
            spacing: 4,
            size: 1,
        };
        let out = draw(&e, 0.0, 8);
        assert_eq!(out[0], Rgb(RED));
        assert_eq!(out[4], Rgb(BLUE));
        assert_eq!(out[1], BLACK);
        // Half an LED later, the light is split across two LEDs.
        let out = draw(&e, 0.5 / CHASE_LEDS_PER_SEC, 8);
        assert_eq!(out[0], Rgb([128, 0, 0]));
        assert_eq!(out[1], Rgb([128, 0, 0]));
        // One LED later the red segment has moved on.
        let out = draw(&e, 1.0 / CHASE_LEDS_PER_SEC, 8);
        assert_eq!(out[1], Rgb(RED));
        assert_eq!(out[5], Rgb(BLUE));
    }

    #[test]
    fn flow_uses_the_palette_and_changes_over_time() {
        let e = Effect::Flow {
            colors: vec![RED, BLUE],
            scale: 2.0,
        };
        let a = draw(&e, 1.0, 60);
        let b = draw(&e, 5.0, 60);
        assert_ne!(a, b);
        // Only blends of red and blue, never green.
        assert!(a.iter().chain(&b).all(|p| p[1] == 0));
    }

    #[test]
    fn empty_palettes_fall_back_instead_of_panicking() {
        for e in [
            Effect::Fade {
                colors: vec![],
                hold: 0,
            },
            Effect::Twinkle {
                colors: vec![],
                density: 255,
                background: [0, 0, 0],
            },
            Effect::Chase {
                colors: vec![],
                background: [0, 0, 0],
                spacing: 0,
                size: 0,
            },
            Effect::Flow {
                colors: vec![],
                scale: f32::NAN,
            },
            Effect::Gradient {
                colors: vec![],
                scroll: true,
                spread: f32::INFINITY,
                reverse: false,
            },
        ] {
            draw(&e, 2.0, 10);
        }
    }

    #[test]
    fn missing_image_renders_black() {
        let e = Effect::Image {
            asset: "nope".into(),
            interpolate: true,
        };
        let mut out = vec![Rgb([9, 9, 9]); 4];
        render(&e, &RenderCtx::at(1.0), None, &mut out);
        assert!(out.iter().all(|p| *p == BLACK));
    }
}
