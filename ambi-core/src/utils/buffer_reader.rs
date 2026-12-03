/// Read-only view over a tightly packed RGB888 frame (3 bytes per pixel, row-major).
///
/// Camera buffers must be decoded to RGB before they get here (see
/// `WebCapture::process_next_frame`). Raw MJPEG/YUYV/NV12 bytes are not pixels.
pub struct BufferReader<'a> {
    buffer: &'a [u8],
    width: u32,
    height: u32,
    /// Camera pixels per buffer pixel (the frame was decoded at 1/scale).
    scale: u32,
}

impl<'a> BufferReader<'a> {
    pub const BYTES_PER_PIXEL: usize = 3;

    pub fn new(buffer: &'a [u8], width: u32, height: u32) -> Self {
        debug_assert!(
            buffer.len() >= width as usize * height as usize * Self::BYTES_PER_PIXEL,
            "RGB buffer too small: {} bytes for {width}x{height}",
            buffer.len()
        );
        Self {
            buffer,
            width,
            height,
            scale: 1,
        }
    }

    /// Mark the buffer as decoded at `1/scale` of the camera's resolution, so
    /// pixel sizes from the config (which are in camera pixels) get divided.
    pub fn with_scale(mut self, scale: u32) -> Self {
        self.scale = scale.max(1);
        self
    }

    pub fn scale(&self) -> u32 {
        self.scale
    }

    pub fn get_pixel(&self, x: u32, y: u32) -> Option<(u8, u8, u8)> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let index = (y as usize * self.width as usize + x as usize) * Self::BYTES_PER_PIXEL;
        let px = self.buffer.get(index..index + Self::BYTES_PER_PIXEL)?;
        Some((px[0], px[1], px[2]))
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_rgb_pixels_and_rejects_out_of_bounds() {
        // 2x2 frame
        let data = [
            1, 2, 3, 4, 5, 6, //
            7, 8, 9, 10, 11, 12,
        ];
        let reader = BufferReader::new(&data, 2, 2);
        assert_eq!(reader.get_pixel(0, 0), Some((1, 2, 3)));
        assert_eq!(reader.get_pixel(1, 0), Some((4, 5, 6)));
        assert_eq!(reader.get_pixel(1, 1), Some((10, 11, 12)));
        assert_eq!(reader.get_pixel(2, 0), None);
        assert_eq!(reader.get_pixel(0, 2), None);
    }
}
