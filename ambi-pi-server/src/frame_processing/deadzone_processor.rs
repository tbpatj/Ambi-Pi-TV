use image::Rgb;

/// Darkens dim colours so near-black content turns the LEDs off instead of
/// glowing a muddy grey.
///
/// The curve works on HSV *value* (`max(r, g, b)`). Changing only V while
/// keeping hue and saturation fixed is the same as scaling all three RGB
/// channels by `new_v / v`, so we do that directly in integer RGB. This avoids
/// the old HSV round-trip, which quantised hue to 256 steps and truncated on
/// every conversion, shifting colours and adding frame-to-frame jitter.
#[derive(Clone, Debug)]
pub struct DeadzoneProcessor {
    threshold: i32,
    decrease: f32,
    power: f32,
    lut: [u8; 256],
}

impl DeadzoneProcessor {
    pub fn new() -> Self {
        let mut processor = DeadzoneProcessor {
            threshold: 70,
            decrease: 38.0,
            power: 3.0,
            lut: [0u8; 256],
        };
        processor.rebuild_lut();
        processor
    }

    pub fn set_parameters(&mut self, threshold: i32, decrease: f32, power: f32) {
        if self.threshold != threshold
            || (self.decrease - decrease).abs() > 0.001
            || (self.power - power).abs() > 0.001
        {
            self.threshold = threshold;
            self.decrease = decrease;
            self.power = power;
            self.rebuild_lut();
        }
    }

    /// Apply the deadzone curve to every pixel in place.
    pub fn process(&self, pixels: &mut [Rgb<u8>]) {
        for pixel in pixels.iter_mut() {
            *pixel = self.apply(*pixel);
        }
    }

    #[inline]
    fn apply(&self, pixel: Rgb<u8>) -> Rgb<u8> {
        let [r, g, b] = pixel.0;
        let v = r.max(g).max(b);
        let new_v = self.lut[v as usize];
        if v == 0 || new_v == v {
            return pixel;
        }
        // Rounded integer scale by new_v / v. new_v <= v, so this never overflows u8.
        let (v, new_v) = (v as u32, new_v as u32);
        let scale = |c: u8| ((c as u32 * new_v + v / 2) / v) as u8;
        Rgb([scale(r), scale(g), scale(b)])
    }

    fn rebuild_lut(&mut self) {
        let threshold = self.threshold.clamp(0, 256);
        for i in 0..256 {
            self.lut[i] = if (i as i32) < threshold {
                let factor = (threshold - i as i32) as f32 / threshold as f32;
                let decrease = self.decrease * factor.powf(self.power);
                (i as i32 - decrease as i32).clamp(0, 255) as u8
            } else {
                i as u8
            };
        }
    }
}

impl Default for DeadzoneProcessor {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bright_colours_pass_through_unchanged() {
        let dz = DeadzoneProcessor::new();
        let mut px = vec![Rgb([200, 100, 50]), Rgb([255, 255, 255]), Rgb([70, 10, 0])];
        let before = px.clone();
        dz.process(&mut px);
        assert_eq!(px, before);
    }

    #[test]
    fn black_stays_black_and_dim_goes_darker() {
        let dz = DeadzoneProcessor::new();
        let mut px = vec![Rgb([0, 0, 0]), Rgb([30, 30, 30])];
        dz.process(&mut px);
        assert_eq!(px[0], Rgb([0, 0, 0]));
        assert!(px[1][0] < 30);
    }

    #[test]
    fn dimming_preserves_hue_ratios() {
        let dz = DeadzoneProcessor::new();
        // Pure-ish orange at low brightness: r = 2g, b = 0.
        let mut px = vec![Rgb([30, 15, 0])];
        dz.process(&mut px);
        let [r, g, b] = px[0].0;
        assert!(r < 30, "should be darkened, got {r}");
        assert_eq!(b, 0);
        // Ratio kept within rounding.
        assert!((r as i32 - 2 * g as i32).abs() <= 1, "r={r} g={g}");
    }

    #[test]
    fn output_is_stable_for_identical_input() {
        // Same input must give the same output every frame (no drift / jitter).
        let dz = DeadzoneProcessor::new();
        let mut a = vec![Rgb([45, 20, 33]); 4];
        let mut b = a.clone();
        dz.process(&mut a);
        dz.process(&mut b);
        assert_eq!(a, b);
    }
}
