use crate::utils::buffer_reader::BufferReader;

pub fn get_average_color(
    frame: &BufferReader,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
) -> (u8, u8, u8) {
    let mut r_sum: u64 = 0;
    let mut g_sum: u64 = 0;
    let mut b_sum: u64 = 0;
    let mut count: u64 = 0;

    for py in y..(y + height).min(frame.height()) {
        for px in x..(x + width).min(frame.width()) {
            let pixel = frame.get_pixel(px, py);
            if let Some(pixel) = pixel {
                r_sum += pixel.0 as u64;
                g_sum += pixel.1 as u64;
                b_sum += pixel.2 as u64;
                count += 1;
            }
        }
    }
    if count == 0 {
        return (0, 0, 0);
    }
    (
        (r_sum / count) as u8,
        (g_sum / count) as u8,
        (b_sum / count) as u8,
    )
}
