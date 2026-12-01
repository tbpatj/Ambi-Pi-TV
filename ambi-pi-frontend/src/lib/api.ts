import type {
	CaptureSamples,
	CaptureView,
	ControlMode,
	CreateDeviceRequest,
	DevicePatch,
	LEDDevice,
	LEDDeviceType,
	PreviewKind,
	SourceConfig
} from '$lib/types/ledDevice';

const DEFAULT_API_BASE = 'http://127.0.0.1:3001';

export function apiBase(): string {
	if (typeof localStorage !== 'undefined') {
		const stored = localStorage.getItem('ambiPiApiBase');
		if (stored) return stored.replace(/\/$/, '');
	}
	const env = import.meta.env.VITE_API_BASE;
	if (typeof env === 'string' && env.length > 0) return env.replace(/\/$/, '');
	return DEFAULT_API_BASE;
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
		throw new Error(message);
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
		connected: raw.connected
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

export function getHealth(): Promise<{ ok: boolean; onPi: boolean }> {
	return request('/api/health');
}

export function listCaptures(): Promise<CaptureView[]> {
	return request<CaptureView[]>('/api/captures');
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
