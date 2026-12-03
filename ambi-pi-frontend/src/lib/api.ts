import type {
	AnimationAsset,
	CameraView,
	CaptureConfig,
	CaptureFormat,
	CapturePatch,
	CaptureSamples,
	CaptureView,
	ControlMode,
	CreateDeviceRequest,
	DevicePatch,
	LEDDevice,
	LEDDeviceType,
	NoVideoConfig,
	Playback,
	PlaybackState,
	PreviewKind,
	SignalDetection,
	SourceConfig
} from '$lib/types/ledDevice';

// Same origin by default: in production the Rust server serves this app and
// the API together, and in `pnpm dev` Vite proxies /api to the local server
// (see vite.config.ts). Override with VITE_API_BASE or the `ambiPiApiBase`
// localStorage key to talk to another server, e.g. a Pi on the network.
const DEFAULT_API_BASE = '';

export function apiBase(): string {
	if (typeof localStorage !== 'undefined') {
		const stored = localStorage.getItem('ambiPiApiBase');
		if (stored) return stored.replace(/\/$/, '');
	}
	const env = import.meta.env.VITE_API_BASE;
	if (typeof env === 'string' && env.length > 0) return env.replace(/\/$/, '');
	return DEFAULT_API_BASE;
}

/** A failed API call; `status` is the HTTP status (0 when the server couldn't be reached). */
export class ApiError extends Error {
	constructor(
		message: string,
		readonly status: number
	) {
		super(message);
		this.name = 'ApiError';
	}
}

async function request<T>(path: string, init?: RequestInit): Promise<T> {
	const headers = new Headers(init?.headers);
	if (init?.body && !headers.has('Content-Type')) {
		headers.set('Content-Type', 'application/json');
	}
	const response = await fetch(`${apiBase()}${path}`, { ...init, headers });
	if (response.status === 204) {
		return undefined as T;
	}
	let body: unknown = null;
	const text = await response.text();
	if (text) {
		try {
			body = JSON.parse(text);
		} catch {
			body = text;
		}
	}
	if (!response.ok) {
		const message =
			body && typeof body === 'object' && 'error' in body
				? String((body as { error: unknown }).error)
				: response.statusText;
		throw new ApiError(message, response.status);
	}
	return body as T;
}

interface DeviceResponse {
	id: string;
	name: string;
	type?: string;
	protocol?: string;
	pin?: number;
	ledCount?: number;
	led_count?: number;
	brightness: number;
	powered: boolean;
	icon?: string;
	selectedSource?: string;
	selected_source?: string;
	sources?: SourceConfig[];
	controlMode?: string;
	control_mode?: string;
	connected: boolean;
	noVideo?: NoVideoConfig;
	no_video?: NoVideoConfig;
	lastAmbientSource?: string | null;
	last_ambient_source?: string | null;
	smoothing?: number;
	gamma?: number;
	playback?: {
		state: PlaybackState;
		sinceMs?: number;
		since_ms?: number;
		sourceId?: string | null;
		source_id?: string | null;
	} | null;
}

const DEFAULT_NO_VIDEO: NoVideoConfig = { action: { kind: 'off' }, auto_off_after_secs: null };

function mapPlayback(raw: DeviceResponse['playback']): Playback | null {
	if (!raw) return null;
	return {
		state: raw.state,
		sinceMs: raw.sinceMs ?? raw.since_ms ?? 0,
		sourceId: raw.sourceId ?? raw.source_id ?? null
	};
}

export function mapDevice(raw: DeviceResponse): LEDDevice {
	return {
		id: raw.id,
		name: raw.name,
		pin: raw.pin ?? 0,
		ledCount: raw.ledCount ?? raw.led_count ?? 0,
		protocol: (raw.protocol ?? 'ws2812b').toLowerCase() as LEDDeviceType,
		type: (raw.type ?? 'addressable') as LEDDevice['type'],
		icon: raw.icon ?? 'tv',
		powered: raw.powered,
		brightness: raw.brightness,
		selectedSource: raw.selectedSource ?? raw.selected_source ?? '',
		sources: raw.sources ?? [],
		controlMode: (raw.controlMode ?? raw.control_mode ?? 'follow') as ControlMode,
		connected: raw.connected,
		noVideo: raw.noVideo ?? raw.no_video ?? DEFAULT_NO_VIDEO,
		lastAmbientSource: raw.lastAmbientSource ?? raw.last_ambient_source ?? null,
		smoothing: raw.smoothing ?? 0,
		gamma: raw.gamma ?? 1,
		playback: mapPlayback(raw.playback)
	};
}

export function listDevices(): Promise<LEDDevice[]> {
	return request<DeviceResponse[]>('/api/devices').then((devices) => devices.map(mapDevice));
}

export function getDevice(id: string): Promise<LEDDevice> {
	return request<DeviceResponse>(`/api/devices/${id}`).then(mapDevice);
}

export function createDevice(body: CreateDeviceRequest): Promise<LEDDevice> {
	return request<DeviceResponse>('/api/devices', {
		method: 'POST',
		body: JSON.stringify(body)
	}).then(mapDevice);
}

export function patchDevice(id: string, patch: DevicePatch): Promise<LEDDevice> {
	return request<DeviceResponse>(`/api/devices/${id}`, {
		method: 'PATCH',
		body: JSON.stringify(patch)
	}).then(mapDevice);
}

export function deleteDevice(id: string): Promise<void> {
	return request<void>(`/api/devices/${id}`, { method: 'DELETE' });
}

export function previewDevice(id: string, kind: PreviewKind): Promise<LEDDevice> {
	return request<DeviceResponse>(`/api/devices/${id}/preview`, {
		method: 'POST',
		body: JSON.stringify({ kind })
	}).then(mapDevice);
}

export function setControlMode(id: string, mode: ControlMode): Promise<LEDDevice> {
	return request<DeviceResponse>(`/api/devices/${id}/control-mode`, {
		method: 'PUT',
		body: JSON.stringify({ mode })
	}).then(mapDevice);
}

/**
 * Fire-and-forget control-mode change that survives the page unloading
 * (closing the tab/app or a full reload), when normal cleanup code never runs.
 */
export function setControlModeOnUnload(id: string, mode: ControlMode): void {
	try {
		void fetch(`${apiBase()}/api/devices/${id}/control-mode`, {
			method: 'PUT',
			headers: { 'Content-Type': 'application/json' },
			body: JSON.stringify({ mode }),
			keepalive: true
		}).catch(() => {});
	} catch {
		// Nothing more we can do while the page is going away.
	}
}

export function getHealth(): Promise<{ ok: boolean; onPi: boolean }> {
	return request('/api/health');
}

export function listCaptures(): Promise<CaptureView[]> {
	return request<CaptureView[]>('/api/captures');
}

/** Cameras the server can see, each with the input using it (if any). */
export function listCameras(): Promise<CameraView[]> {
	return request<CameraView[]>('/api/cameras');
}

/** Add an input; the server opens its camera straight away (409 if the id or camera is taken). */
export function createCapture(config: CaptureConfig): Promise<void> {
	return request<void>('/api/captures', { method: 'POST', body: JSON.stringify(config) });
}

/** Processor/detection changes apply live; camera or fps changes reopen the camera. */
export function patchCapture(id: string, patch: CapturePatch): Promise<void> {
	return request<void>(`/api/captures/${encodeURIComponent(id)}`, {
		method: 'PATCH',
		body: JSON.stringify(patch)
	});
}

/** 409 while a TV mapping still uses the input. */
export function deleteCapture(id: string): Promise<void> {
	return request<void>(`/api/captures/${encodeURIComponent(id)}`, { method: 'DELETE' });
}

export function getCapture(id: string): Promise<CaptureView> {
	return request<CaptureView>(`/api/captures/${encodeURIComponent(id)}`);
}

/** Formats the input's camera offers. Can take a moment for an idle input
 * (the server opens the camera briefly to ask). */
export function getCaptureFormats(id: string): Promise<CaptureFormat[]> {
	return request<CaptureFormat[]>(`/api/captures/${encodeURIComponent(id)}/formats`);
}

/**
 * Ask the server to run this input (open its camera and process frames) for
 * the next 15 s, for a page showing its live picture. Idle inputs use no
 * camera or CPU, so pages must call this, and renew it, to see live data.
 * Prefer `watchCapture` from `$lib/capture/watch`, which renews it for you.
 */
export function requestCaptureWatch(id: string): Promise<CaptureView> {
	return request<CaptureView>(`/api/captures/${encodeURIComponent(id)}/watch`, {
		method: 'POST'
	});
}

/** Replace a capture's no-signal detection settings (send the whole object). */
export function patchCaptureDetection(id: string, detection: SignalDetection): Promise<void> {
	return request<void>(`/api/captures/${encodeURIComponent(id)}`, {
		method: 'PATCH',
		body: JSON.stringify({ detection })
	});
}

/**
 * Learn what the capture shows right now as a no-signal screen. Takes about a
 * second (the server averages ~1 s of frames). 409 when the capture isn't
 * running or already has 16; 500 when no frames arrive.
 */
export function learnNoSignalScreen(id: string, name?: string): Promise<CaptureView> {
	return request<CaptureView>(`/api/captures/${encodeURIComponent(id)}/fingerprints`, {
		method: 'POST',
		body: JSON.stringify(name ? { name } : {})
	});
}

export function deleteNoSignalScreen(id: string, index: number): Promise<CaptureView> {
	return request<CaptureView>(`/api/captures/${encodeURIComponent(id)}/fingerprints/${index}`, {
		method: 'DELETE'
	});
}

export function listAnimationAssets(): Promise<AnimationAsset[]> {
	return request<AnimationAsset[]>('/api/animation-assets');
}

/** Upload a PNG animation as raw bytes. The server sanitises the name; same name replaces. */
export function uploadAnimationAsset(name: string, png: Blob): Promise<AnimationAsset> {
	return request<AnimationAsset>(`/api/animation-assets?name=${encodeURIComponent(name)}`, {
		method: 'POST',
		headers: { 'Content-Type': 'image/png' },
		body: png
	});
}

export function deleteAnimationAsset(name: string): Promise<void> {
	return request<void>(`/api/animation-assets/${encodeURIComponent(name)}`, { method: 'DELETE' });
}

export function getCaptureSamples(id: string): Promise<CaptureSamples> {
	return request<CaptureSamples>(`/api/captures/${encodeURIComponent(id)}/samples`);
}

/**
 * Overwrite a strip's pixels. The server switches the strip to manual control
 * until `setControlMode(id, 'follow')` is called.
 */
export function setPixels(id: string, pixels: [number, number, number][]): Promise<LEDDevice> {
	return request<DeviceResponse>(`/api/devices/${encodeURIComponent(id)}/pixels`, {
		method: 'PUT',
		body: JSON.stringify({ pixels })
	}).then(mapDevice);
}

// --- Software updates (see ambi-pi-server/src/update.rs) -------------------

/** `stable`: full releases only. `beta`: prereleases too. */
export type UpdateChannel = 'stable' | 'beta';

export interface UpdateStatus {
	version: string;
	/** Rust target triple, e.g. aarch64-unknown-linux-gnu. */
	target: string;
	/** Unix seconds the running version was installed. */
	installedAt: number | null;
	/** False for builds without a release repo or signing key. */
	configured: boolean;
	repo: string | null;
	previousVersion: string | null;
	canRollBack: boolean;
	lastRollback: { from: string; to: string | null; at: number; reason: string } | null;
	busy: boolean;
	/** Unix ms the server process started; changes on every restart. */
	startedAtMs: number;
	channel: UpdateChannel;
}

export interface UpdateCheck {
	currentVersion: string;
	latestVersion: string;
	updateAvailable: boolean;
	publishedAt: string | null;
	notes: string | null;
	url: string;
	channel: UpdateChannel;
	/** The newest release is a beta. */
	prerelease: boolean;
}

export function getUpdateStatus(): Promise<UpdateStatus> {
	return request<UpdateStatus>('/api/update');
}

/** Ask GitHub for the latest release. Doesn't install anything. */
export function checkForUpdate(): Promise<UpdateCheck> {
	return request<UpdateCheck>('/api/update/check', { method: 'POST' });
}

/** Download, verify and install the latest release, then restart the server. */
export function applyUpdate(): Promise<{ installed: string; restarting: boolean }> {
	return request('/api/update/apply', { method: 'POST' });
}

/** Choose stable or beta releases. Installs nothing. */
export function setUpdateChannel(channel: UpdateChannel): Promise<UpdateStatus> {
	return request<UpdateStatus>('/api/update/channel', {
		method: 'POST',
		body: JSON.stringify({ channel })
	});
}

/** Swap back to the previously installed version, then restart the server. */
export function rollBackUpdate(): Promise<{ restored: string | null; restarting: boolean }> {
	return request('/api/update/rollback', { method: 'POST' });
}
