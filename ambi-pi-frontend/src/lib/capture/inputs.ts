/**
 * Helpers for video inputs (server "captures"): defaults for a new input, and
 * which devices' TV mappings use one.
 */
import type {
	AspectRatio,
	CameraView,
	CaptureConfig,
	CaptureFormat,
	CaptureResolution,
	LEDDevice,
	ProcessorConfig
} from '$lib/types/ledDevice';

/** Same as the server's `ProcessorConfig::default_tv`. */
export const DEFAULT_PROCESSOR: ProcessorConfig = {
	iterations: { x: 60, y: 40 },
	sample_size: { x: 40, y: 40 },
	padding: { x: 0, y: 0 },
	deadzone: { threshold: 70, decrease: 38, power: 3 },
	aspect_ratio: null
};

export const FPS_OPTIONS = [15, 24, 30, 60];

export interface ResolutionOption {
	/** `"auto"` or `"<width>x<height>"`. */
	value: string;
	label: string;
	resolution: CaptureResolution | null;
}

export const resolutionKey = (r: CaptureResolution | null | undefined) =>
	r ? `${r.width}x${r.height}` : 'auto';

/** Common sizes offered even when the camera doesn't list them (some
 * cameras, and macOS, list few or none). The server tries the chosen size
 * once and falls back to the camera default if it's refused. */
export const PRESET_RESOLUTIONS: CaptureResolution[] = [
	{ width: 1920, height: 1080 },
	{ width: 1280, height: 720 },
	{ width: 960, height: 540 },
	{ width: 640, height: 480 },
	{ width: 640, height: 360 }
];

/** "Camera default", then every size the camera lists plus the presets (and
 * the saved size), largest first. */
export function resolutionOptions(
	formats: CaptureFormat[],
	saved: CaptureResolution | null | undefined
): ResolutionOption[] {
	const sizes = new Map<string, CaptureResolution>();
	const add = (r: CaptureResolution) =>
		sizes.set(resolutionKey(r), { width: r.width, height: r.height });
	formats.forEach(add);
	PRESET_RESOLUTIONS.forEach(add);
	if (saved) add(saved);
	const sorted = [...sizes.values()].sort((a, b) => b.width * b.height - a.width * a.height);
	return [
		{ value: 'auto', label: 'Camera default', resolution: null },
		...sorted.map((r) => ({
			value: resolutionKey(r),
			label: `${r.width}×${r.height}`,
			resolution: r
		}))
	];
}

const slug = (text: string) =>
	text
		.toLowerCase()
		.replace(/[^a-z0-9]+/g, '-')
		.replace(/^-+|-+$/g, '')
		.slice(0, 32) || 'input';

/** A new input for a detected camera, with an id no other input uses. */
export function newCaptureConfig(camera: CameraView, takenIds: string[]): CaptureConfig {
	const base = slug(camera.name);
	let id = base;
	for (let n = 2; takenIds.includes(id); n++) id = `${base}-${n}`;
	return {
		id,
		camera_index: camera.index,
		camera_name: camera.name,
		fps: 30,
		processor: structuredClone(DEFAULT_PROCESSOR)
	};
}

export interface CaptureUser {
	device: LEDDevice;
	sourceId: string;
}

/** Every TV mapping (device + source) that reads from this input. */
export function captureUsers(devices: LEDDevice[], captureId: string): CaptureUser[] {
	return devices.flatMap((device) =>
		device.sources
			.filter((s) => s.type === 'capture' && s.capture_id === captureId)
			.map((s) => ({ device, sourceId: s.id }))
	);
}

// ── Aspect ratio ──────────────────────────────────────────────────────────────

/** Picture shapes offered in the pickers; `null` samples the full frame. */
export const ASPECT_PRESETS: {
	key: string;
	label: string;
	short: string;
	value: AspectRatio | null;
}[] = [
	{ key: 'full', label: 'Full frame', short: 'Full', value: null },
	{ key: '16:9', label: '16:9 (TV)', short: '16:9', value: { width: 16, height: 9 } },
	{ key: '1.85:1', label: '1.85:1 (film)', short: '1.85:1', value: { width: 1.85, height: 1 } },
	{
		key: '2.39:1',
		label: '2.39:1 (wide film)',
		short: '2.39:1',
		value: { width: 2.39, height: 1 }
	},
	{ key: '4:3', label: '4:3 (classic)', short: '4:3', value: { width: 4, height: 3 } }
];

const trim = (n: number) => String(Number(n.toFixed(2)));

/** Stable key for a ratio: a preset's key, or `w:h` for a custom one. */
export function aspectKey(value: AspectRatio | null | undefined): string {
	if (!value) return 'full';
	const ratio = value.width / value.height;
	const preset = ASPECT_PRESETS.find(
		(p) => p.value && Math.abs(p.value.width / p.value.height - ratio) < 0.005
	);
	return preset?.key ?? `${trim(value.width)}:${trim(value.height)}`;
}

/** Options for a picker, including the current value when it's a custom ratio. */
export function aspectOptions(current: AspectRatio | null | undefined, compact = false) {
	const options = ASPECT_PRESETS.map((p) => ({
		value: p.key,
		label: compact ? p.short : p.label,
		ratio: p.value
	}));
	const key = aspectKey(current);
	if (!options.some((o) => o.value === key)) {
		options.push({ value: key, label: compact ? key : `${key} (custom)`, ratio: current ?? null });
	}
	return options;
}
