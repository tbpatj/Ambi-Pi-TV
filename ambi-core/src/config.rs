//! Settings for `FrameProcessor`. Serialized as part of the Pi's
//! `config.json`, so field names and serde attributes are a stored format.

use serde::{Deserialize, Serialize};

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

/// Shape of the picture inside the captured frame, e.g. 2.39 × 1 for a
/// letterboxed film. Only the centred area of this shape is sampled.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct AspectRatio {
    pub width: f32,
    pub height: f32,
}

impl AspectRatio {
    pub fn validate(&self) -> Result<(), &'static str> {
        let ok = self.width.is_finite()
            && self.height.is_finite()
            && self.width > 0.0
            && self.height > 0.0
            && (0.2..=10.0).contains(&(self.width / self.height));
        if ok {
            Ok(())
        } else {
            Err(
                "aspect_ratio: width and height must be positive, with a ratio between 1:5 and 10:1",
            )
        }
    }
}

/// A frame size in pixels: what a camera delivers, or the size the desktop
/// companion asks the GPU to shrink the screen to. `sample_size` and
/// `padding` are in pixels of this size.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct CaptureResolution {
    pub width: u32,
    pub height: u32,
}

impl CaptureResolution {
    pub fn validate(&self) -> Result<(), &'static str> {
        if (1..=7680).contains(&self.width) && (1..=4320).contains(&self.height) {
            Ok(())
        } else {
            Err("resolution: width must be 1-7680 and height 1-4320")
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
    /// `null` = sample the full frame.
    #[serde(default)]
    pub aspect_ratio: Option<AspectRatio>,
}

impl ProcessorConfig {
    pub fn default_tv() -> Self {
        Self {
            iterations: Xy { x: 60, y: 40 },
            sample_size: Xy { x: 40, y: 40 },
            padding: Xy { x: 0, y: 0 },
            deadzone: DeadzoneConfig::default(),
            aspect_ratio: None,
        }
    }
}
