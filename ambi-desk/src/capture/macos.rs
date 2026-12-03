//! macOS: ScreenCaptureKit. The stream is configured with the output size
//! the Pi asked for, so the window server scales each frame on the GPU and
//! only that small BGRA image is copied to us.
//!
//! Needs the Screen Recording permission (System Settings → Privacy &
//! Security → Screen Recording) for whatever runs this: Terminal while
//! developing, the app itself once bundled.

use super::{DisplayInfo, LatestFrame, bgra_to_rgb};
use screencapturekit::cm::CMSampleBufferExt;
use screencapturekit::cm::SCFrameStatus;
use screencapturekit::cv::CVPixelBufferLockFlags;
use screencapturekit::prelude::*;
use std::sync::Arc;

fn displays() -> Result<Vec<SCDisplay>, String> {
    let content = SCShareableContent::get().map_err(|e| {
        format!(
            "can't list displays ({e}). Allow Screen Recording for this app in System \
             Settings → Privacy & Security → Screen Recording, then restart it"
        )
    })?;
    Ok(content.displays())
}

pub fn list_displays() -> Result<Vec<DisplayInfo>, String> {
    // SCK lists the main display first.
    Ok(displays()?
        .iter()
        .enumerate()
        .map(|(index, d)| DisplayInfo {
            index,
            id: d.display_id().to_string(),
            name: format!("Display {} ({}x{})", d.display_id(), d.width(), d.height()),
            width: d.width(),
            height: d.height(),
            primary: index == 0,
        })
        .collect())
}

struct Output {
    latest: LatestFrame,
}

impl SCStreamOutputTrait for Output {
    fn did_output_sample_buffer(&self, sample: CMSampleBuffer, of_type: SCStreamOutputType) {
        if !matches!(of_type, SCStreamOutputType::Screen) {
            return;
        }
        // Idle = nothing changed on screen; keep the previous frame.
        if !matches!(sample.frame_status(), Some(SCFrameStatus::Complete) | None) {
            return;
        }
        let Some(pixels) = sample.pixel_buffer() else {
            return;
        };
        let Ok(guard) = pixels.lock(CVPixelBufferLockFlags::READ_ONLY) else {
            return;
        };
        let (width, height, stride) = (guard.width(), guard.height(), guard.bytes_per_row());
        // SAFETY: the buffer stays locked read-only (by `guard`) for the
        // whole time we read it, and we copy out before the guard drops.
        let Some(bgra) = (unsafe { guard.as_slice() }) else {
            return;
        };
        if stride < width * 4 || bgra.len() < stride * height {
            return;
        }
        self.latest.set(super::Frame {
            width: width as u32,
            height: height as u32,
            rgb: bgra_to_rgb(bgra, width, height, stride),
        });
    }
}

pub struct Capturer {
    stream: SCStream,
    latest: LatestFrame,
    pub display: DisplayInfo,
}

impl Capturer {
    /// Capture `display` (index from [`list_displays`]; `None` = main
    /// display) at `width`x`height` (`None` = native size), at most `fps`.
    pub fn start(
        display: Option<usize>,
        size: Option<(u32, u32)>,
        fps: u32,
    ) -> Result<Self, String> {
        let all = displays()?;
        let index = display.unwrap_or(0);
        let sc_display = all
            .get(index)
            .ok_or_else(|| format!("no display {index} (there are {})", all.len()))?;
        let info = list_displays()?
            .into_iter()
            .nth(index)
            .ok_or("display list changed")?;
        let (width, height) = size.unwrap_or((info.width, info.height));

        let filter = SCContentFilter::create()
            .with_display(sc_display)
            .with_excluding_windows(&[])
            .build()
            .map_err(|e| format!("can't capture {}: {e}", info.name))?;
        let config = SCStreamConfiguration::new()
            .with_width(width)
            .with_height(height)
            .with_pixel_format(PixelFormat::BGRA)
            .with_shows_cursor(false)
            // Fill the requested size exactly, like a camera at that
            // resolution would; the Pi's settings are in these pixels.
            .with_scales_to_fit(true)
            .with_queue_depth(3)
            .with_minimum_frame_interval(&CMTime::new(1, fps.clamp(1, 240) as i32));

        let latest = LatestFrame::default();
        let mut stream = SCStream::new(&filter, &config)
            .map_err(|e| format!("can't start capturing {}: {e}", info.name))?;
        stream
            .add_output_handler(
                Output {
                    latest: latest.clone(),
                },
                SCStreamOutputType::Screen,
            )
            .map_err(|e| format!("can't attach the frame handler: {e}"))?;
        stream
            .start_capture()
            .map_err(|e| format!("can't start capturing {}: {e}", info.name))?;
        Ok(Self {
            stream,
            latest,
            display: info,
        })
    }

    pub fn latest(&self) -> Option<Arc<super::Frame>> {
        self.latest.get()
    }
}

impl Drop for Capturer {
    fn drop(&mut self) {
        let _ = self.stream.stop_capture();
    }
}
