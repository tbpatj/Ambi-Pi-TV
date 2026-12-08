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
	/** LEDs (fractional) from `led_start` to where the screen begins; they hold the start colour. */
	pad_start?: number;
	/** Same at the `led_end` end. */
	pad_end?: number;
}

export type RGB = [number, number, number];

/** What an animation source draws. All fields optional; the server fills defaults. */
export type AnimationEffect =
	| { kind: 'rainbow'; spread?: number; saturation?: number; reverse?: boolean }
	/** `colors` (when set) cycle one per breath; `color` is the single-colour form. */
	| { kind: 'breathe'; color?: RGB; colors?: RGB[]; min?: number }
	| { kind: 'pulse'; color?: RGB; colors?: RGB[] }
	| { kind: 'gradient'; colors?: RGB[]; scroll?: boolean; spread?: number; reverse?: boolean }
	/** `hold` 0–255: share of each step spent on a colour before blending on. */
	| { kind: 'fade'; colors?: RGB[]; hold?: number }
	/** `density` 0–255: how many LEDs twinkle at once. */
	| { kind: 'twinkle'; colors?: RGB[]; density?: number; background?: RGB }
	/** `tail`: fraction of the strip. */
	| { kind: 'comet'; color?: RGB; tail?: number; bounce?: boolean; background?: RGB }
	/** `spacing` / `size` in LEDs. */
	| { kind: 'chase'; colors?: RGB[]; background?: RGB; spacing?: number; size?: number }
	/** `scale`: roughly how many blobs along the strip. */
	| { kind: 'flow'; colors?: RGB[]; scale?: number }
	| { kind: 'image'; asset?: string; interpolate?: boolean };

export type EffectKind = AnimationEffect['kind'];

export interface SourceConfig {
	id: string;
	type: 'capture' | 'solid' | 'animation';
	capture_id?: string;
	animation_id?: string;
	color?: RGB;
	/** Animation sources: what to draw. */
	effect?: AnimationEffect;
	/** Animation sources: playback rate, 1 = normal (0–100). */
	speed?: number;
	mappings?: LedMapping[];
	edge_mappings?: EdgeMapping[];
}

/** What a strip shows while its capture has no video. */
export type NoVideoAction = { kind: 'off' } | { kind: 'source'; id: string } | { kind: 'last' };

export interface NoVideoConfig {
	action: NoVideoAction;
	/** Go dark this long after the fallback starts. `null` = never. */
	auto_off_after_secs: number | null;
}

export type PlaybackState = 'syncing' | 'no_video_fallback' | 'auto_off' | 'source' | 'manual';

/** What the strip is drawing right now (server-side, updated every tick). */
export interface Playback {
	state: PlaybackState;
	sinceMs: number;
	/** Source being drawn, or null when dark / manual. */
	sourceId: string | null;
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
	noVideo: NoVideoConfig;
	/** Last non-capture source the user selected (server-maintained). */
	lastAmbientSource: string | null;
	/** 0 = off, up to 0.99. */
	smoothing: number;
	/** 1 = off; ~2.2 suits WS281x. */
	gamma: number;
	playback: Playback | null;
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
	noVideo?: NoVideoConfig;
	smoothing?: number;
	gamma?: number;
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

export interface Xy {
	x: number;
	y: number;
}

/** Darkens dim samples so near-black areas don't glow (server `DeadzoneConfig`). */
export interface DeadzoneConfig {
	threshold: number;
	decrease: number;
	power: number;
}

/** Shape of the picture inside the frame, e.g. 2.39 × 1 for a letterboxed film. */
export interface AspectRatio {
	width: number;
	height: number;
}

/** How a capture samples the frame edges. PATCHed as a whole object. */
export interface ProcessorConfig {
	/** Samples along the top/bottom (x) and left/right (y) edges. */
	iterations: Xy;
	/** Size in pixels of the patch each sample averages. */
	sample_size: Xy;
	/** Inset in pixels from the frame edge. */
	padding: Xy;
	/** Missing on older servers. */
	deadzone?: DeadzoneConfig;
	/** Only the centred area of this shape is sampled; `null`/missing = full frame. */
	aspect_ratio?: AspectRatio | null;
}

/** A camera resolution in pixels. */
export interface CaptureResolution {
	width: number;
	height: number;
}

/** Pixel format to ask the camera for: `mjpeg` is compressed by the capture
 * card, `yuyv` is uncompressed (skips the card's encoder; usually small sizes only). */
export type CapturePixelFormat = 'mjpeg' | 'yuyv';

/** One format a camera offers, or the one it's delivering. */
export interface CaptureFormat {
	width: number;
	height: number;
	fps: number;
	/** e.g. "MJPEG", "YUYV", "NV12". */
	format: string;
}

/** Where an input's frames come from. Missing = a camera (older servers). */
export type CaptureInput =
	| { kind: 'camera' }
	/** The desktop companion (ambi-desk) over USB; the Pi is a USB serial gadget.
	 * `display` is a {@link LinkDisplay} id; missing = the computer's main display. */
	| { kind: 'usb_link'; port?: string; display?: string | null };

/** A display the computer offers over the USB link. */
export interface LinkDisplay {
	id: string;
	name: string;
	width: number;
	height: number;
	primary: boolean;
}

/** What `POST /api/captures` takes. */
export interface CaptureConfig {
	id: string;
	input?: CaptureInput;
	camera_index: number;
	/** The camera's OS name; the server opens the camera by this name. */
	camera_name?: string | null;
	fps: number;
	/** `null`/missing = the camera's default (fastest) format. */
	resolution?: CaptureResolution | null;
	/** `null`/missing = automatic. */
	format?: CapturePixelFormat | null;
	processor: ProcessorConfig;
	detection?: SignalDetection;
}

export interface CapturePatch {
	input?: CaptureInput;
	/** Without `camera_name`, the saved name is cleared. */
	camera_index?: number;
	camera_name?: string;
	fps?: number;
	/** `null` goes back to the camera's default. Box size and padding are
	 * rescaled to match unless `processor` is sent too. */
	resolution?: CaptureResolution | null;
	/** `null` goes back to automatic. */
	format?: CapturePixelFormat | null;
	processor?: ProcessorConfig;
	detection?: SignalDetection;
}

/** A camera the server's OS can see; `capture_id` is the input using it. */
export interface CameraView {
	index: number;
	name: string;
	description: string;
	capture_id: string | null;
}

/** A configured video input (camera / capture card) and whether it's running. */
export interface CaptureView {
	id: string;
	input?: CaptureInput;
	camera_index: number;
	/** `null` on inputs saved before cameras were remembered by name. */
	camera_name?: string | null;
	fps: number;
	resolution?: CaptureResolution | null;
	format?: CapturePixelFormat | null;
	processor: ProcessorConfig;
	/** What the camera is delivering while open; missing on older servers. */
	active_format?: CaptureFormat | null;
	/** USB link inputs: the computer's displays, once its companion has connected. */
	displays?: LinkDisplay[];
	/** Whether the input is running. Inputs are idle until a device syncs from them or a page watches them. */
	running?: boolean;
	/** Whether the camera is open and delivering frames. */
	live: boolean;
	layout: CaptureSampleLayout;
	detection?: SignalDetection;
	signal?: SignalStatus;
}

/** A learned no-signal screen: the average colour of each edge's samples. */
export interface NoSignalFingerprint {
	name: string;
	top: RGB[];
	bottom: RGB[];
	left: RGB[];
	right: RGB[];
}

/** How a capture decides there's no video. PATCHed as a whole object. */
export interface SignalDetection {
	no_signal_fingerprints: NoSignalFingerprint[];
	builtin_color_bars: boolean;
	match_tolerance: number;
	detect_black: boolean;
	black_threshold: number;
	/** Missing on older servers. */
	black_after_ms?: number;
	/** `null` = frozen-picture detection off. */
	frozen_after_secs: number | null;
	enter_after_ms: number;
	exit_after_ms: number;
}

export type SignalReason = 'stale' | 'fingerprint' | 'black' | 'frozen';

export interface SignalStatus {
	state: 'live' | 'no_signal';
	reason: SignalReason | null;
	since_ms: number;
}

/** A custom PNG animation: each row a frame, each column a strip position. */
export interface AnimationAsset {
	name: string;
	width: number;
	height: number;
}

/** Latest processed edge colours for a capture. */
export interface CaptureSamples {
	samples: [number, number, number][] | null;
	layout: CaptureSampleLayout;
	running?: boolean;
	live: boolean;
	signal?: SignalStatus;
}
