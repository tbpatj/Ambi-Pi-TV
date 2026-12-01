export type LEDDeviceType = 'ws2812b' | 'ws2811' | 'sk6812' | 'apa102';
export type DeviceKind = 'addressable' | 'non_addressable';
export type ControlMode = 'follow' | 'manual';
export type PreviewKind = 'fill_white' | 'orientation';

export interface LedMapping {
	led_start: number;
	led_end: number;
	map_start: number;
	map_end: number;
}

export interface SourceConfig {
	id: string;
	type: 'capture' | 'solid' | 'animation';
	capture_id?: string;
	animation_id?: string;
	color?: [number, number, number];
	mappings?: LedMapping[];
}

export interface LEDDevice {
	id: string;
	name: string;
	pin: number;
	ledCount: number;
	protocol: LEDDeviceType;
	type: DeviceKind;
	icon?: string;
	powered: boolean;
	brightness: number;
	selectedSource: string;
	sources: SourceConfig[];
	controlMode: ControlMode;
	connected: boolean;
	animation?: LEDAnimation | null;
}

export interface LEDAnimation {
	id: string;
	name: string;
	speed: number;
}

export interface CreateDeviceRequest {
	id?: string;
	name?: string;
	pin: number;
	ledCount: number;
	protocol?: LEDDeviceType;
	icon?: string;
	brightness?: number;
	powered?: boolean;
	sources?: SourceConfig[];
}

export interface DevicePatch {
	name?: string;
	brightness?: number;
	powered?: boolean;
	selectedSource?: string;
	sources?: SourceConfig[];
	type?: DeviceKind;
	pin?: number;
	ledCount?: number;
	protocol?: LEDDeviceType;
	icon?: string;
}

export function brightnessToPercent(value: number): number {
	return Math.round((value / 255) * 100);
}

export function percentToBrightness(percent: number): number {
	return Math.max(0, Math.min(255, Math.round((percent / 100) * 255)));
}
