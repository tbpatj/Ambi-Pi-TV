//! Screen capture, already shrunk on the GPU to the size the Pi asked for.
//!
//! Each platform module provides the same small API:
//!
//! - `list_displays() -> Result<Vec<DisplayInfo>, String>`
//! - `Capturer::start(display, width, height, fps) -> Result<Capturer, String>`
//! - `Capturer::latest(&self) -> Option<Arc<Frame>>`: the newest frame
//!
//! Frames arrive in the background (a ScreenCaptureKit callback on macOS, a
//! duplication thread on Windows); the send loop just takes the latest one.

use std::sync::{Arc, Mutex};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::{Capturer, list_displays};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use self::windows::{Capturer, list_displays};

#[cfg(not(any(target_os = "macos", windows)))]
mod unsupported;
#[cfg(not(any(target_os = "macos", windows)))]
pub use unsupported::{Capturer, list_displays};

/// One captured frame as tightly packed RGB888, `width * height * 3` bytes,
/// ready for [`ambi_core::BufferReader`].
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct DisplayInfo {
    /// Position in the list; what `--display` takes.
    pub index: usize,
    /// Stable id the Pi saves its choice by: the display ID on macOS, the
    /// device name (e.g. `DISPLAY2`) on Windows.
    pub id: String,
    pub name: String,
    /// Native size in pixels.
    pub width: u32,
    pub height: u32,
    pub primary: bool,
}

impl DisplayInfo {
    pub fn to_link(&self) -> ambi_core::link::LinkDisplay {
        ambi_core::link::LinkDisplay {
            id: self.id.clone(),
            name: self.name.clone(),
            width: self.width,
            height: self.height,
            primary: self.primary,
        }
    }
}

/// The newest frame, written by the capture callback/thread and read by the
/// send loop.
#[derive(Clone, Default)]
pub(crate) struct LatestFrame(Arc<Mutex<Option<Arc<Frame>>>>);

impl LatestFrame {
    pub fn set(&self, frame: Frame) {
        if let Ok(mut slot) = self.0.lock() {
            *slot = Some(Arc::new(frame));
        }
    }

    pub fn get(&self) -> Option<Arc<Frame>> {
        self.0.lock().ok()?.clone()
    }
}

/// Convert BGRA rows (with `stride` bytes per row, which may include
/// padding) into tightly packed RGB.
pub(crate) fn bgra_to_rgb(src: &[u8], width: usize, height: usize, stride: usize) -> Vec<u8> {
    let mut rgb = Vec::with_capacity(width * height * 3);
    for row in src.chunks(stride).take(height) {
        for px in row[..width * 4].chunks_exact(4) {
            rgb.extend_from_slice(&[px[2], px[1], px[0]]);
        }
    }
    rgb
}

/// Shrink (or stretch) packed RGB from `sw`x`sh` to exactly `dw`x`dh` by
/// averaging each destination pixel's source area. Used on Windows after
/// the GPU has halved the frame down to just above the target size, so the
/// source is at most twice the destination and this stays cheap.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn resize_area(src: &[u8], sw: usize, sh: usize, dw: usize, dh: usize) -> Vec<u8> {
    if (sw, sh) == (dw, dh) {
        return src.to_vec();
    }
    let mut out = Vec::with_capacity(dw * dh * 3);
    for dy in 0..dh {
        let y0 = dy * sh / dh;
        let y1 = ((dy + 1) * sh).div_ceil(dh).clamp(y0 + 1, sh);
        for dx in 0..dw {
            let x0 = dx * sw / dw;
            let x1 = ((dx + 1) * sw).div_ceil(dw).clamp(x0 + 1, sw);
            let mut sum = [0u32; 3];
            for y in y0..y1 {
                for px in src[(y * sw + x0) * 3..(y * sw + x1) * 3].chunks_exact(3) {
                    for c in 0..3 {
                        sum[c] += px[c] as u32;
                    }
                }
            }
            let n = ((y1 - y0) * (x1 - x0)) as u32;
            out.extend(sum.map(|s| (s / n) as u8));
        }
    }
    out
}

#[cfg_attr(not(windows), allow(dead_code))]
/// The smallest mip level of a `w`x`h` texture that is still at least
/// `target` in both directions (level 0 if the target is larger than `w`x`h`).
pub(crate) fn pick_level(w: u32, h: u32, target: (u32, u32)) -> (u32, (u32, u32)) {
    let mut level = 0;
    let (mut lw, mut lh) = (w, h);
    while lw / 2 >= target.0.max(1) && lh / 2 >= target.1.max(1) {
        lw /= 2;
        lh /= 2;
        level += 1;
    }
    (level, (lw.max(1), lh.max(1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn area_resize_averages_blocks_and_keeps_exact_size() {
        // 4x2 → 2x1: each output pixel averages a 2x2 block.
        let src = [
            0, 0, 0, 100, 100, 100, 10, 20, 30, 10, 20, 30, //
            100, 100, 100, 200, 200, 200, 10, 20, 30, 10, 20, 30,
        ];
        assert_eq!(resize_area(&src, 4, 2, 2, 1), vec![100, 100, 100, 10, 20, 30]);
        // Non-integer ratio still yields the exact requested size.
        let src = vec![50u8; 7 * 5 * 3];
        let out = resize_area(&src, 7, 5, 4, 3);
        assert_eq!(out.len(), 4 * 3 * 3);
        assert!(out.iter().all(|&v| v == 50));
    }

    #[test]
    fn bgra_rows_with_padding_become_packed_rgb() {
        // 2x2 image, 12-byte stride (4 bytes of padding per row).
        let src = [
            1, 2, 3, 255, 4, 5, 6, 255, 0, 0, 0, 0, //
            7, 8, 9, 255, 10, 11, 12, 255, 0, 0, 0, 0,
        ];
        assert_eq!(
            bgra_to_rgb(&src, 2, 2, 12),
            vec![3, 2, 1, 6, 5, 4, 9, 8, 7, 12, 11, 10]
        );
    }

    #[test]
    fn picks_the_smallest_mip_still_covering_the_target() {
        assert_eq!(pick_level(3840, 2160, (320, 180)), (3, (480, 270)));
        assert_eq!(pick_level(1920, 1080, (320, 180)), (2, (480, 270)));
        assert_eq!(pick_level(1920, 1080, (1920, 1080)), (0, (1920, 1080)));
        assert_eq!(pick_level(1920, 1080, (4000, 3000)), (0, (1920, 1080)));
    }
}
