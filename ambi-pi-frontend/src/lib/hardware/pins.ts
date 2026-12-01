/**
 * GPIO pins that can drive an addressable (ws281x) strip, and which ones can
 * run together. Mirrors ambi-pi-server/src/device/peripheral.rs; keep the two
 * in sync. The server stays the source of truth and rejects bad combinations.
 */
import type { LEDDevice, LEDDeviceType } from '$lib/types/ledDevice';

export type Peripheral = 'pwm0' | 'pwm1' | 'pcm' | 'spi';

export interface PinOption {
	/** BCM GPIO number, as stored on the device. */
	gpio: number;
	/** Physical pin on the 40-pin header. */
	header: number;
	peripheral: Peripheral;
}

/** Ordered by how commonly they're used; GPIO 18 is the usual default. */
export const ADDRESSABLE_PINS: PinOption[] = [
	{ gpio: 18, header: 12, peripheral: 'pwm0' },
	{ gpio: 12, header: 32, peripheral: 'pwm0' },
	{ gpio: 13, header: 33, peripheral: 'pwm1' },
	{ gpio: 19, header: 35, peripheral: 'pwm1' },
	{ gpio: 21, header: 40, peripheral: 'pcm' },
	{ gpio: 10, header: 19, peripheral: 'spi' }
];

const PERIPHERAL_LABEL: Record<Peripheral, string> = {
	pwm0: 'PWM',
	pwm1: 'PWM',
	pcm: 'PCM',
	spi: 'SPI'
};

export function pinOption(gpio: number | null | undefined): PinOption | undefined {
	return ADDRESSABLE_PINS.find((p) => p.gpio === gpio);
}

/**
 * Whether two strips can run at once. PWM0/PWM1 share one PWM block, and PWM
 * and PCM both need the one safe DMA channel, so any two non-SPI strips
 * conflict. SPI uses no DMA and pairs with any one of the others.
 */
export function peripheralsConflict(a: Peripheral, b: Peripheral): boolean {
	return (a === 'spi') === (b === 'spi');
}

/** The other device a pin would clash with, if any. */
export function pinConflict(
	gpio: number,
	others: Pick<LEDDevice, 'name' | 'pin'>[]
): Pick<LEDDevice, 'name' | 'pin'> | undefined {
	const option = pinOption(gpio);
	if (!option) return undefined;
	return others.find((d) => {
		const theirs = pinOption(d.pin);
		return theirs !== undefined && peripheralsConflict(option.peripheral, theirs.peripheral);
	});
}

/**
 * Dropdown options for the data pin. Pins that clash with another device are
 * disabled and say which device is in the way.
 */
export function pinDropdownOptions(
	others: Pick<LEDDevice, 'name' | 'pin'>[],
	/** Short labels ("GPIO 18") for narrow one-line selects. */
	compact = false
) {
	return ADDRESSABLE_PINS.map((p) => {
		const clash = pinConflict(p.gpio, others);
		const base = compact
			? `GPIO ${p.gpio}`
			: `GPIO ${p.gpio} · pin ${p.header} (${PERIPHERAL_LABEL[p.peripheral]})`;
		const suffix = clash ? (compact ? ' (in use)' : ` · used by ${clash.name}`) : '';
		return { value: p.gpio, text: base + suffix, disabled: clash !== undefined };
	});
}

/** "Header pin 12 · PWM", for a detail line under the pin selector. */
export function pinDescription(gpio: number | null | undefined): string {
	const p = pinOption(gpio);
	return p ? `Header pin ${p.header} · ${PERIPHERAL_LABEL[p.peripheral]}` : 'Not set';
}

/** First pin that doesn't clash with another device, or null if none is free. */
export function firstFreePin(others: Pick<LEDDevice, 'name' | 'pin'>[]): number | null {
	return ADDRESSABLE_PINS.find((p) => !pinConflict(p.gpio, others))?.gpio ?? null;
}

export const LED_TYPE_OPTIONS: { value: LEDDeviceType; text: string; short: string }[] = [
	{ value: 'ws2812b', text: 'WS2812B (NeoPixel)', short: 'WS2812B' },
	{ value: 'ws2811', text: 'WS2811', short: 'WS2811' },
	{ value: 'sk6812', text: 'SK6812 (RGB)', short: 'SK6812' }
];
