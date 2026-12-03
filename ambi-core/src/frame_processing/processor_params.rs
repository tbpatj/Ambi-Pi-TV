use crate::config::AspectRatio;
use crate::utils::Vec2;

#[derive(Clone, Debug)]
pub struct ProcessorParams {
    //a sort of offset from the edges of the frame that is used to determine where the edge samples are taken from.
    pub padding: Vec2<i32>,
    //size of the box that is used to sample the colors around the edge
    pub sample_size: Vec2<i32>,
    pub iterations: Vec2<i32>,
    /// Shape of the picture inside the frame; only that centred area is sampled.
    pub aspect_ratio: Option<AspectRatio>,
}

impl ProcessorParams {
    pub fn new(i: (i32, i32), s: (i32, i32), p: (i32, i32)) -> Self {
        Self {
            iterations: i.into(),
            sample_size: s.into(),
            padding: p.into(),
            aspect_ratio: None,
        }
    }

    /// The same params for a frame decoded at `1/factor` size: box size and
    /// padding are in camera pixels, so divide them (boxes at least 1 px).
    pub fn downscaled(&self, factor: u32) -> Self {
        if factor <= 1 {
            return self.clone();
        }
        let f = factor as f64;
        let div = |v: i32| (v as f64 / f).round() as i32;
        let mut p = self.clone();
        p.sample_size = crate::utils::Vec2::new(
            div(self.sample_size.x).max(1),
            div(self.sample_size.y).max(1),
        );
        p.padding = crate::utils::Vec2::new(div(self.padding.x), div(self.padding.y));
        p
    }

    /// Bars to skip on each side so sampling covers only the picture area:
    /// top/bottom bars (y) when the picture is wider than the frame, left/right
    /// bars (x) when it's narrower. Zero without an aspect ratio.
    pub fn picture_inset(&self, frame: Vec2<i32>) -> Vec2<i32> {
        let Some(aspect) = self.aspect_ratio else {
            return Vec2::new(0, 0);
        };
        if frame.x <= 0 || frame.y <= 0 {
            return Vec2::new(0, 0);
        }
        let target = (aspect.width / aspect.height) as f64;
        let (w, h) = (frame.x as f64, frame.y as f64);
        if target > w / h {
            let bar = ((h - w / target) / 2.0).round() as i32;
            Vec2::new(0, bar.max(0))
        } else {
            let bar = ((w - h * target) / 2.0).round() as i32;
            Vec2::new(bar.max(0), 0)
        }
    }
}
