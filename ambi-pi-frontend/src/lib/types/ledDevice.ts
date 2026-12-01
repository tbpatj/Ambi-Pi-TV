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

/** Screen edge. Seen from the front: top/bottom run left→right, left/right run top→bottom. */
export type ScreenEdge = 'top' | 'bottom' | 'left' | 'right';

/**
 * Maps a fraction of one screen edge onto a run of LEDs. Stored as 0–1 so
 * changing the capture's processing (iterations, sample size, padding) never
 * needs a remap. `led_start` sits at `edge_start`, `led_end` at `edge_end`.
 */
export interface EdgeMapping {
	edge: ScreenEdge;
	edge_start: number;
	edge_end: number;
	led_start: number;
	led_end: number;
}

export interface SourceConfig {
	id: string;
	type: 'capture' | 'solid' | 'animation';
	capture_id?: string;
	animation_id?: string;
	color?: [number, number, number];
	mappings?: LedMapping[];
	edge_mappings?: EdgeMapping[];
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

export type CaptureSampleLayout = {
	top_start: number;
	top_end: number;
	bottom_start: number;
	bottom_end: number;
	left_start: number;
	left_end: number;
	right_start: number;
	right_end: number;
};

/** A configured video input (camera / capture card) and whether it's running. */
export interface CaptureView {
	id: string;
	camera_index: number;
	fps: number;
	processor: {
		iterations: { x: number; y: number };
		sample_size: { x: number; y: number };
		padding: { x: number; y: number };
	};
	live: boolean;
	layout: CaptureSampleLayout;
}

/** Latest processed edge colours for a capture. */
export interface CaptureSamples {
	samples: [number, number, number][] | null;
	layout: CaptureSampleLayout;
	live: boolean;
}
