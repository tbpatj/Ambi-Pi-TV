//! Stand-in for `camera.rs` in builds without the "camera" feature (the Pi
//! Zero build). Same API: no cameras are ever found and none can be opened,
//! so camera inputs stay idle and report why.

use super::{CaptureFormat, CaptureSlot, DetectedCamera, FrameSignal};
use crate::config::{CapturePixelFormat, CaptureResolution, SignalDetection};
use ambi_core::FrameProcessor;

const NOT_BUILT: &str = "camera support isn't built into this version (use the USB link input)";

pub fn detect_cameras() -> Result<Vec<DetectedCamera>, &'static str> {
    Ok(Vec::new())
}

pub fn probe_formats(
    _camera_index: u32,
    _camera_name: Option<&str>,
) -> Result<Vec<CaptureFormat>, &'static str> {
    Err(NOT_BUILT)
}

pub struct WebCapture;

impl WebCapture {
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        _id: &str,
        _camera_index: u32,
        _camera_name: Option<String>,
        _fps: u32,
        _resolution: Option<CaptureResolution>,
        _format: Option<CapturePixelFormat>,
        _processor: FrameProcessor,
        _detection: SignalDetection,
        _keep_retrying: bool,
        _frames: FrameSignal,
    ) -> Result<CaptureSlot, &'static str> {
        Err(NOT_BUILT)
    }
}
