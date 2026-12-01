use crate::config::{EdgeMapping, LedMapping};
use crate::frame_processing::SampleLayout;
use image::Rgb;

pub fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    let t = t.clamp(0.0, 1.0);
    (a as f32 + (b as f32 - a as f32) * t)
        .round()
        .clamp(0.0, 255.0) as u8
}

pub fn lerp_rgb(a: Rgb<u8>, b: Rgb<u8>, t: f32) -> Rgb<u8> {
    Rgb([
        lerp_u8(a[0], b[0], t),
        lerp_u8(a[1], b[1], t),
        lerp_u8(a[2], b[2], t),
    ])
}

fn sample_at(samples: &[Rgb<u8>], pos: f32) -> Rgb<u8> {
    if samples.is_empty() {
        return Rgb([0, 0, 0]);
    }
    let max_i = (samples.len() - 1) as f32;
    let pos = pos.clamp(0.0, max_i);
    let i0 = pos.floor() as usize;
    let i1 = (i0 + 1).min(samples.len() - 1);
    let frac = pos - i0 as f32;
    lerp_rgb(samples[i0], samples[i1], frac)
}

/// Map a 1D sample row onto a LED span. Inclusive ranges, clamped indexes, reverse LED order supported.
pub fn apply_mapping(samples: &[Rgb<u8>], mapping: &LedMapping, pixels: &mut [Rgb<u8>]) {
    if pixels.is_empty() {
        return;
    }

    let sign = if mapping.led_end >= mapping.led_start {
        1
    } else {
        -1
    };
    let led_n = (mapping.led_end - mapping.led_start).unsigned_abs() as usize + 1;
    let map_min = mapping.map_start.min(mapping.map_end);
    let map_n = (mapping.map_end - mapping.map_start).unsigned_abs() as usize + 1;

    for i in 0..led_n {
        let t = if led_n == 1 {
            0.0
        } else {
            i as f32 / (led_n - 1) as f32
        };
        let sample_pos = map_min as f32 + t * map_n.saturating_sub(1) as f32;
        let color = sample_at(samples, sample_pos);
        let led_i = mapping.led_start + sign * i as i32;
        if led_i < 0 {
            continue;
        }
        if let Some(pixel) = pixels.get_mut(led_i as usize) {
            *pixel = color;
        }
    }
}

pub fn apply_mappings(samples: &[Rgb<u8>], mappings: &[LedMapping], pixels: &mut [Rgb<u8>]) {
    for mapping in mappings {
        apply_mapping(samples, mapping, pixels);
    }
}

pub fn average_mapped(samples: &[Rgb<u8>], mappings: &[LedMapping]) -> Rgb<u8> {
    if samples.is_empty() || mappings.is_empty() {
        return Rgb([0, 0, 0]);
    }

    let mut r = 0u32;
    let mut g = 0u32;
    let mut b = 0u32;
    let mut n = 0u32;
    for mapping in mappings {
        let lo = mapping.map_start.min(mapping.map_end).max(0) as usize;
        let hi = mapping.map_start.max(mapping.map_end).max(0) as usize;
        if samples.is_empty() {
            continue;
        }
        let hi = hi.min(samples.len() - 1);
        let lo = lo.min(hi);
        for sample in &samples[lo..=hi] {
            r += sample[0] as u32;
            g += sample[1] as u32;
            b += sample[2] as u32;
            n += 1;
        }
    }
    if n == 0 {
        return Rgb([0, 0, 0]);
    }
    Rgb([(r / n) as u8, (g / n) as u8, (b / n) as u8])
}

/// The samples for one edge of the frame, clamped to what was actually produced.
fn edge_samples<'a>(
    samples: &'a [Rgb<u8>],
    layout: &SampleLayout,
    mapping: &EdgeMapping,
) -> &'a [Rgb<u8>] {
    let range = layout.edge_range(mapping.edge);
    let end = range.end.min(samples.len());
    let start = range.start.min(end);
    &samples[start..end]
}

/// Map a fraction-of-edge range onto a run of LEDs.
///
/// LED `led_start` gets the colour at `edge_start`, `led_end` at `edge_end`, and
/// everything between is interpolated, so it works whether there are more LEDs
/// than samples or fewer, and in either direction.
pub fn apply_edge_mapping(
    samples: &[Rgb<u8>],
    layout: &SampleLayout,
    mapping: &EdgeMapping,
    pixels: &mut [Rgb<u8>],
) {
    let edge = edge_samples(samples, layout, mapping);
    if edge.is_empty() || pixels.is_empty() {
        return;
    }
    let sign = if mapping.led_end >= mapping.led_start {
        1
    } else {
        -1
    };
    let led_n = (mapping.led_end - mapping.led_start).unsigned_abs() as usize + 1;
    let last = (edge.len() - 1) as f32;
    let (f0, f1) = (
        mapping.edge_start.clamp(0.0, 1.0),
        mapping.edge_end.clamp(0.0, 1.0),
    );

    for i in 0..led_n {
        let t = if led_n == 1 {
            0.0
        } else {
            i as f32 / (led_n - 1) as f32
        };
        let fraction = f0 + (f1 - f0) * t;
        let color = sample_at(edge, fraction * last);
        let led_i = mapping.led_start + sign * i as i32;
        if led_i < 0 {
            continue;
        }
        if let Some(pixel) = pixels.get_mut(led_i as usize) {
            *pixel = color;
        }
    }
}

pub fn apply_edge_mappings(
    samples: &[Rgb<u8>],
    layout: &SampleLayout,
    mappings: &[EdgeMapping],
    pixels: &mut [Rgb<u8>],
) {
    for mapping in mappings {
        apply_edge_mapping(samples, layout, mapping, pixels);
    }
}

/// Average colour over every sample covered by `mappings` (raw) and
/// `edge_mappings`. Used for single-colour (non-addressable) strips.
pub fn average_all(
    samples: &[Rgb<u8>],
    layout: &SampleLayout,
    mappings: &[LedMapping],
    edge_mappings: &[EdgeMapping],
) -> Rgb<u8> {
    let mut sum = [0u32; 3];
    let mut n = 0u32;
    let mut add = |slice: &[Rgb<u8>]| {
        for s in slice {
            for c in 0..3 {
                sum[c] += s[c] as u32;
            }
            n += 1;
        }
    };
    if !samples.is_empty() {
        for m in mappings {
            let hi = m.map_start.max(m.map_end).max(0) as usize;
            let hi = hi.min(samples.len() - 1);
            let lo = (m.map_start.min(m.map_end).max(0) as usize).min(hi);
            add(&samples[lo..=hi]);
        }
    }
    for m in edge_mappings {
        let edge = edge_samples(samples, layout, m);
        if edge.is_empty() {
            continue;
        }
        let last = (edge.len() - 1) as f32;
        let a = m.edge_start.clamp(0.0, 1.0) * last;
        let b = m.edge_end.clamp(0.0, 1.0) * last;
        let lo = a.min(b).floor() as usize;
        let hi = (a.max(b).ceil() as usize).min(edge.len() - 1);
        add(&edge[lo..=hi]);
    }
    if n == 0 {
        return Rgb([0, 0, 0]);
    }
    Rgb([(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame_processing::edge_type::EdgeType;

    fn rgb(r: u8, g: u8, b: u8) -> Rgb<u8> {
        Rgb([r, g, b])
    }

    #[test]
    fn upsample_lerps_between_inclusive_samples() {
        let samples = [rgb(0, 0, 0), rgb(100, 0, 0)];
        let mut pixels = vec![rgb(0, 0, 0); 5];
        apply_mapping(
            &samples,
            &LedMapping {
                led_start: 0,
                led_end: 4,
                map_start: 0,
                map_end: 1,
            },
            &mut pixels,
        );
        assert_eq!(pixels[0], rgb(0, 0, 0));
        assert_eq!(pixels[2], rgb(50, 0, 0));
        assert_eq!(pixels[4], rgb(100, 0, 0));
    }

    #[test]
    fn downsample_still_lerps() {
        let samples = [rgb(0, 0, 0), rgb(100, 0, 0), rgb(200, 0, 0)];
        let mut pixels = vec![rgb(0, 0, 0); 2];
        apply_mapping(
            &samples,
            &LedMapping {
                led_start: 0,
                led_end: 1,
                map_start: 0,
                map_end: 2,
            },
            &mut pixels,
        );
        assert_eq!(pixels[0], rgb(0, 0, 0));
        assert_eq!(pixels[1], rgb(200, 0, 0));
    }

    #[test]
    fn reverse_led_range() {
        let samples = [rgb(10, 0, 0), rgb(20, 0, 0)];
        let mut pixels = vec![rgb(0, 0, 0); 2];
        apply_mapping(
            &samples,
            &LedMapping {
                led_start: 1,
                led_end: 0,
                map_start: 0,
                map_end: 1,
            },
            &mut pixels,
        );
        assert_eq!(pixels[1], rgb(10, 0, 0));
        assert_eq!(pixels[0], rgb(20, 0, 0));
    }

    #[test]
    fn clamps_out_of_range_leds_and_samples() {
        let samples = [rgb(9, 9, 9)];
        let mut pixels = vec![rgb(0, 0, 0); 3];
        apply_mapping(
            &samples,
            &LedMapping {
                led_start: -2,
                led_end: 10,
                map_start: -5,
                map_end: 99,
            },
            &mut pixels,
        );
        assert_eq!(pixels, vec![rgb(9, 9, 9), rgb(9, 9, 9), rgb(9, 9, 9)]);
    }

    #[test]
    fn inclusive_map_span_uses_plus_one() {
        let samples = [rgb(0, 0, 0), rgb(0, 0, 0), rgb(255, 0, 0)];
        let mut pixels = vec![rgb(0, 0, 0); 3];
        apply_mapping(
            &samples,
            &LedMapping {
                led_start: 0,
                led_end: 2,
                map_start: 0,
                map_end: 2,
            },
            &mut pixels,
        );
        assert_eq!(pixels[2], rgb(255, 0, 0));
    }

    fn edge_frame() -> (Vec<Rgb<u8>>, SampleLayout) {
        // iterations x=5 (top/bottom), y=3 (left/right). Bottom ramps 0..=200 red.
        let layout = SampleLayout::from_iterations(5, 3);
        let mut samples = vec![rgb(0, 0, 0); layout.len()];
        for (i, v) in [0u8, 50, 100, 150, 200].iter().enumerate() {
            samples[layout.bottom_start + i] = rgb(*v, 0, 0);
        }
        (samples, layout)
    }

    fn edge_map(edge: EdgeType, f0: f32, f1: f32, l0: i32, l1: i32) -> EdgeMapping {
        EdgeMapping {
            edge,
            edge_start: f0,
            edge_end: f1,
            led_start: l0,
            led_end: l1,
        }
    }

    #[test]
    fn edge_mapping_follows_the_split_strip_example() {
        // LEDs 0..=2 run bottom-middle -> bottom-right,
        // LEDs 4..=6 run bottom-left -> bottom-middle.
        let (samples, layout) = edge_frame();
        let mut pixels = vec![rgb(9, 9, 9); 7];
        apply_edge_mappings(
            &samples,
            &layout,
            &[
                edge_map(EdgeType::Bottom, 0.5, 1.0, 0, 2),
                edge_map(EdgeType::Bottom, 0.0, 0.5, 4, 6),
            ],
            &mut pixels,
        );
        assert_eq!(
            &pixels[0..3],
            &[rgb(100, 0, 0), rgb(150, 0, 0), rgb(200, 0, 0)]
        );
        assert_eq!(pixels[3], rgb(9, 9, 9), "unmapped LED untouched");
        assert_eq!(
            &pixels[4..7],
            &[rgb(0, 0, 0), rgb(50, 0, 0), rgb(100, 0, 0)]
        );
    }

    #[test]
    fn edge_mapping_survives_iteration_changes() {
        // Same fractions against a denser layout still hit the same screen spots.
        let layout = SampleLayout::from_iterations(9, 3);
        let mut samples = vec![rgb(0, 0, 0); layout.len()];
        for i in 0..9 {
            samples[layout.bottom_start + i] = rgb((i * 25) as u8, 0, 0);
        }
        let mut pixels = vec![rgb(0, 0, 0); 3];
        apply_edge_mapping(
            &samples,
            &layout,
            &edge_map(EdgeType::Bottom, 0.5, 1.0, 0, 2),
            &mut pixels,
        );
        assert_eq!(pixels, vec![rgb(100, 0, 0), rgb(150, 0, 0), rgb(200, 0, 0)]);
    }

    #[test]
    fn reversed_leds_and_reversed_edge_both_work() {
        let (samples, layout) = edge_frame();
        let mut a = vec![rgb(0, 0, 0); 5];
        let mut b = vec![rgb(0, 0, 0); 5];
        apply_edge_mapping(
            &samples,
            &layout,
            &edge_map(EdgeType::Bottom, 0.0, 1.0, 4, 0),
            &mut a,
        );
        apply_edge_mapping(
            &samples,
            &layout,
            &edge_map(EdgeType::Bottom, 1.0, 0.0, 0, 4),
            &mut b,
        );
        assert_eq!(a, b);
        assert_eq!(a[0], rgb(200, 0, 0));
        assert_eq!(a[4], rgb(0, 0, 0));
    }

    #[test]
    fn average_all_covers_edge_ranges() {
        let (samples, layout) = edge_frame();
        let avg = average_all(
            &samples,
            &layout,
            &[],
            &[edge_map(EdgeType::Bottom, 0.0, 1.0, 0, 0)],
        );
        assert_eq!(avg, rgb(100, 0, 0));
    }
}
