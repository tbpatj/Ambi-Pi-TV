//! Which Raspberry Pi peripheral drives an addressable (ws281x) strip on a given pin.
//!
//! This is platform-independent so the rules are validated (and tested) on every
//! machine, not only on the Pi. The rules come from the bundled `rpi_ws281x`
//! driver (`ws2811.c`: `check_hwver_and_gpionum` / `set_driver_mode`):
//!
//! | Peripheral | GPIO   | Controller channel | DMA      |
//! |------------|--------|--------------------|----------|
//! | PWM0       | 12, 18 | 0                  | 10       |
//! | PWM1       | 13, 19 | 1                  | 10       |
//! | PCM        | 21     | 0                  | 10       |
//! | SPI        | 10     | 0                  | none     |
//!
//! Each strip gets its own `ws2811_t` controller. Two controllers must not drive
//! the same hardware block or share a DMA channel, so:
//!
//! - PWM0 and PWM1 are two channels of *one* PWM block. Running them as two
//!   separate controllers would have each re-initialise the block and fight.
//!   (Driving both needs a single shared controller; not implemented yet.)
//! - PWM and PCM both need DMA. We only use DMA 10, the channel the driver
//!   documents as safe. Picking another channel blindly can corrupt the SD card
//!   (see the driver README's DMA warning), so PCM and PWM are not combined.
//! - SPI uses the kernel `spidev` driver and no DMA, so it combines with any one
//!   of the others.
//!
//! Net result: up to two addressable strips at once, one on SPI (GPIO 10) plus
//! one on PWM0, PWM1 or PCM.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Ws281xPeripheral {
    Pwm0,
    Pwm1,
    Pcm,
    Spi,
}

/// The only DMA channel we use. Documented as safe by rpi_ws281x.
pub const WS281X_DMA_CHANNEL: i32 = 10;

/// GPIO pins (BCM numbering) that can drive an addressable strip on 40-pin Pis.
pub const ADDRESSABLE_PINS: [u8; 6] = [10, 12, 13, 18, 19, 21];

impl Ws281xPeripheral {
    pub fn for_pin(pin: u8) -> Option<Self> {
        match pin {
            12 | 18 => Some(Self::Pwm0),
            13 | 19 => Some(Self::Pwm1),
            21 => Some(Self::Pcm),
            10 => Some(Self::Spi),
            _ => None,
        }
    }

    /// Index into the `ws2811_t.channel[]` array. PWM1 must use channel 1
    /// (with channel 0 left empty); everything else uses channel 0.
    pub fn channel(self) -> usize {
        match self {
            Self::Pwm1 => 1,
            _ => 0,
        }
    }

    fn uses_pwm_block(self) -> bool {
        matches!(self, Self::Pwm0 | Self::Pwm1)
    }

    fn uses_dma(self) -> bool {
        !matches!(self, Self::Spi)
    }

    /// Whether two strips on these peripherals can run at the same time.
    pub fn conflicts_with(self, other: Self) -> bool {
        self == other
            || (self.uses_pwm_block() && other.uses_pwm_block())
            || (self.uses_dma() && other.uses_dma())
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Pwm0 => "PWM0",
            Self::Pwm1 => "PWM1",
            Self::Pcm => "PCM",
            Self::Spi => "SPI",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Ws281xPeripheral::*;
    use super::*;

    #[test]
    fn pins_map_to_driver_peripherals() {
        assert_eq!(Ws281xPeripheral::for_pin(18), Some(Pwm0));
        assert_eq!(Ws281xPeripheral::for_pin(12), Some(Pwm0));
        assert_eq!(Ws281xPeripheral::for_pin(13), Some(Pwm1));
        assert_eq!(Ws281xPeripheral::for_pin(19), Some(Pwm1));
        assert_eq!(Ws281xPeripheral::for_pin(21), Some(Pcm));
        assert_eq!(Ws281xPeripheral::for_pin(10), Some(Spi));
        assert_eq!(Ws281xPeripheral::for_pin(17), None);
        for pin in ADDRESSABLE_PINS {
            assert!(Ws281xPeripheral::for_pin(pin).is_some());
        }
    }

    #[test]
    fn only_spi_combines_with_a_dma_peripheral() {
        for p in [Pwm0, Pwm1, Pcm] {
            assert!(!p.conflicts_with(Spi), "{p:?} + SPI should be allowed");
            assert!(!Spi.conflicts_with(p));
        }
        assert!(Pwm0.conflicts_with(Pwm1));
        assert!(Pwm0.conflicts_with(Pcm));
        assert!(Pwm1.conflicts_with(Pcm));
        assert!(Spi.conflicts_with(Spi));
        assert!(Pwm0.conflicts_with(Pwm0));
    }

    #[test]
    fn pwm1_uses_channel_one() {
        assert_eq!(Pwm1.channel(), 1);
        assert_eq!(Pwm0.channel(), 0);
        assert_eq!(Pcm.channel(), 0);
        assert_eq!(Spi.channel(), 0);
    }
}
