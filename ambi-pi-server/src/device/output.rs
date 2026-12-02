use crate::config::DeviceConfig;
use image::Rgb;

pub fn scale_pixel(pixel: Rgb<u8>, brightness: u8, powered: bool) -> Rgb<u8> {
    if !powered {
        return Rgb([0, 0, 0]);
    }
    if brightness == 255 {
        return pixel;
    }
    let scale = brightness as u16;
    Rgb([
        ((pixel[0] as u16 * scale) / 255) as u8,
        ((pixel[1] as u16 * scale) / 255) as u8,
        ((pixel[2] as u16 * scale) / 255) as u8,
    ])
}

pub trait LedOutput: Send {
    fn render(&mut self, pixels: &[Rgb<u8>], brightness: u8, powered: bool);
}

pub struct NullOutput;

impl LedOutput for NullOutput {
    fn render(&mut self, _pixels: &[Rgb<u8>], _brightness: u8, _powered: bool) {}
}

pub fn create_output(device: &DeviceConfig, hardware: bool) -> Box<dyn LedOutput> {
    if !hardware {
        return Box::new(NullOutput);
    }

    #[cfg(all(feature = "rpi", target_os = "linux"))]
    {
        return rpi::create(device);
    }

    #[cfg(not(all(feature = "rpi", target_os = "linux")))]
    {
        let _ = device;
        Box::new(NullOutput)
    }
}

#[cfg(all(feature = "rpi", target_os = "linux"))]
mod rpi {
    use super::{LedOutput, NullOutput, scale_pixel};
    use crate::config::{DeviceConfig, DeviceKind, LedProtocol};
    use crate::device::peripheral::{WS281X_DMA_CHANNEL, Ws281xPeripheral};
    use image::Rgb;

    pub fn create(device: &DeviceConfig) -> Box<dyn LedOutput> {
        match device.device_type {
            DeviceKind::Addressable => match Ws281xOutput::new(device) {
                Ok(output) => Box::new(output),
                Err(err) => {
                    eprintln!("ws281x init failed: {err}; using null output");
                    Box::new(NullOutput)
                }
            },
            DeviceKind::NonAddressable => match PwmRgbOutput::new(device) {
                Ok(output) => Box::new(output),
                Err(err) => {
                    eprintln!("pwm rgb init failed: {err}; using null output");
                    Box::new(NullOutput)
                }
            },
        }
    }

    struct Ws281xOutput {
        controller: rs_ws281x::Controller,
        channel: usize,
    }

    // SAFETY: `Controller` holds raw pointers into the C library's ws2811_t,
    // which makes it !Send. This output exclusively owns the controller (the
    // pointers aren't shared or aliased anywhere else), only touches it via
    // `&mut self`, and rpi_ws281x has no thread affinity, so moving it to the
    // render thread is sound. It is still not Sync.
    unsafe impl Send for Ws281xOutput {}

    fn strip_type(protocol: LedProtocol) -> Result<rs_ws281x::StripType, String> {
        use rs_ws281x::StripType;
        match protocol {
            // WS2812B and SK6812 (RGB) are GRB on the wire.
            LedProtocol::Ws2812b => Ok(StripType::Ws2812),
            LedProtocol::Sk6812 => Ok(StripType::Sk6812),
            // Most WS2811 pixel strings are RGB. Some are BRG/GRB; if colours come
            // out swapped this is the line to change (or make it configurable).
            LedProtocol::Ws2811 => Ok(StripType::Ws2811Rgb),
            LedProtocol::Apa102 => Err("APA102 is not supported by rpi_ws281x".into()),
        }
    }

    impl Ws281xOutput {
        fn new(device: &DeviceConfig) -> Result<Self, String> {
            let pin = device
                .pin
                .ok_or_else(|| "addressable device is missing pin".to_string())?;
            let peripheral = Ws281xPeripheral::for_pin(pin)
                .ok_or_else(|| format!("GPIO {pin} can't drive a ws281x strip"))?;
            let channel = peripheral.channel();
            let count = device.pixel_count().max(1);

            let mut builder = rs_ws281x::ControllerBuilder::new();
            builder
                .freq(800_000)
                // Ignored by the SPI driver; PWM/PCM use it. See device::peripheral.
                .dma(WS281X_DMA_CHANNEL)
                .channel(
                    channel,
                    rs_ws281x::ChannelBuilder::new()
                        .pin(pin as i32)
                        .count(count as i32)
                        .strip_type(strip_type(device.protocol)?)
                        .brightness(255)
                        .build(),
                );
            // For PWM1 (channel 1), channel 0 stays zeroed (count 0), which is the
            // driver's "PWM1 only" case. ControllerBuilder::new() zeroes both.
            let controller = builder.build().map_err(|err| err.to_string())?;
            println!(
                "ws281x '{}': GPIO {pin} via {} (channel {channel}), {count} LEDs, {:?}",
                device.id,
                peripheral.label(),
                device.protocol
            );
            Ok(Self {
                controller,
                channel,
            })
        }
    }

    impl LedOutput for Ws281xOutput {
        fn render(&mut self, pixels: &[Rgb<u8>], brightness: u8, powered: bool) {
            let leds = self.controller.leds_mut(self.channel);
            for (i, led) in leds.iter_mut().enumerate() {
                let color = pixels
                    .get(i)
                    .copied()
                    .map(|pixel| scale_pixel(pixel, brightness, powered))
                    .unwrap_or(Rgb([0, 0, 0]));
                // rs_ws281x RawColor is [u8; 4] laid out as the C lib's
                // little-endian 0xWWRRGGBB, i.e. [B, G, R, W]. The strip type
                // (e.g. GRB) reorders on the wire inside the C lib.
                *led = [color[2], color[1], color[0], 0];
            }
            if let Err(err) = self.controller.render() {
                eprintln!("ws281x render failed: {err}");
            }
        }
    }

    impl Drop for Ws281xOutput {
        fn drop(&mut self) {
            let count = self.controller.leds_mut(self.channel).len();
            self.render(&vec![Rgb([0, 0, 0]); count], 0, false);
        }
    }

    struct PwmRgbOutput {
        r: rppal::gpio::OutputPin,
        g: rppal::gpio::OutputPin,
        b: rppal::gpio::OutputPin,
    }

    impl PwmRgbOutput {
        fn new(device: &DeviceConfig) -> Result<Self, String> {
            let pins = device
                .pins
                .ok_or_else(|| "non-addressable device is missing pins".to_string())?;
            let gpio = rppal::gpio::Gpio::new().map_err(|err| err.to_string())?;
            Ok(Self {
                r: gpio
                    .get(pins.r)
                    .map_err(|err| err.to_string())?
                    .into_output(),
                g: gpio
                    .get(pins.g)
                    .map_err(|err| err.to_string())?
                    .into_output(),
                b: gpio
                    .get(pins.b)
                    .map_err(|err| err.to_string())?
                    .into_output(),
            })
        }
    }

    impl LedOutput for PwmRgbOutput {
        fn render(&mut self, pixels: &[Rgb<u8>], brightness: u8, powered: bool) {
            let color = pixels
                .first()
                .copied()
                .map(|pixel| scale_pixel(pixel, brightness, powered))
                .unwrap_or(Rgb([0, 0, 0]));
            let _ = self.r.set_pwm_frequency(1_000.0, color[0] as f64 / 255.0);
            let _ = self.g.set_pwm_frequency(1_000.0, color[1] as f64 / 255.0);
            let _ = self.b.set_pwm_frequency(1_000.0, color[2] as f64 / 255.0);
        }
    }

    impl Drop for PwmRgbOutput {
        fn drop(&mut self) {
            self.render(&[Rgb([0, 0, 0])], 0, false);
        }
    }
}
