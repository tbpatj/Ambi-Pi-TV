//! Platforms without a capture backend yet (Linux): everything fails with a
//! clear message, so the rest of the app still builds and tests here.

use super::{DisplayInfo, Frame};
use std::sync::Arc;

const UNSUPPORTED: &str = "screen capture is only implemented for macOS and Windows";

pub fn list_displays() -> Result<Vec<DisplayInfo>, String> {
    Err(UNSUPPORTED.into())
}

pub struct Capturer {
    pub display: DisplayInfo,
}

impl Capturer {
    pub fn start(
        _display: Option<usize>,
        _size: Option<(u32, u32)>,
        _fps: u32,
    ) -> Result<Self, String> {
        Err(UNSUPPORTED.into())
    }

    pub fn latest(&self) -> Option<Arc<Frame>> {
        None
    }
}
