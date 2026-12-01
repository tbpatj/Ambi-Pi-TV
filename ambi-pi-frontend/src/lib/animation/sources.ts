/**
 * Ambient (non-capture) sources: built-in effects, static glow and PNG
 * animations. Creating, picking, saving and deleting them, plus friendly
 * labels. TV mappings live in `$lib/calibration/sources`.
 */
import { calibratedSources } from '$lib/calibration/sources';
import { deviceStore } from '$lib/stores/deviceStore';
import type {
	AnimationEffect,
	DevicePatch,
	EffectKind,
	LEDDevice,
	RGB,
	SourceConfig
} from '$lib/types/ledDevice';

/** A card on the device page: a built-in effect, static glow, or one image asset. */
export type AmbientKey = Exclude<EffectKind, 'image'> | 'solid';

export const PRESETS: { key: AmbientKey; label: string }[] = [
	{ key: 'rainbow', label: 'Rainbow' },
	{ key: 'breathe', label: 'Breathe' },
	{ key: 'pulse', label: 'Pulse' },
	{ key: 'fire', label: 'Fire' },
	{ key: 'gradient', label: 'Gradient' },
	{ key: 'solid', label: 'Static glow' }
];

const EFFECT_LABELS: Record<EffectKind, string> = {
	rainbow: 'Rainbow',
	breathe: 'Breathe',
	pulse: 'Pulse',
	fire: 'Fire',
	gradient: 'Gradient',
	image: 'Image'
};

export const WHITE: RGB = [255, 255, 255];
export const MAX_GRADIENT_STOPS = 6;

/** Effect with every field filled in, so editors always have a value to show. */
export function defaultEffect(kind: EffectKind, asset = ''): AnimationEffect {
	switch (kind) {
		case 'rainbow':
			return { kind, spread: 1 };
		case 'breathe':
			return { kind, color: WHITE, min: 0 };
		case 'pulse':
			return { kind, color: WHITE };
		case 'fire':
			return { kind, cooling: 55, sparking: 120 };
		case 'gradient':
			return {
				kind,
				colors: [
					[255, 0, 0],
					[0, 0, 255]
				],
				scroll: false
			};
		case 'image':
			return { kind, asset, interpolate: true };
	}
}

/** The source's effect with defaults filled in (old configs may lack `effect`). */
export function effectOf(source: SourceConfig): AnimationEffect {
	const effect = source.effect ?? { kind: 'rainbow' };
	return { ...defaultEffect(effect.kind), ...effect } as AnimationEffect;
}

export function isAmbient(source: SourceConfig): boolean {
	return source.type !== 'capture';
}

export function ambientSources(device: LEDDevice | undefined): SourceConfig[] {
	return device?.sources.filter(isAmbient) ?? [];
}

/** Short friendly name: "Rainbow", "Static glow", "Image · breathe". */
export function sourceLabel(source: SourceConfig): string {
	if (source.type === 'solid') return 'Static glow';
	if (source.type === 'capture') return source.capture_id ?? source.id;
	const effect = effectOf(source);
	if (effect.kind === 'image') return `Image · ${effect.asset || '—'}`;
	return EFFECT_LABELS[effect.kind];
}

/** Ambient sources with labels, made unique by appending the id when two match. */
export function ambientOptions(device: LEDDevice | undefined): { id: string; label: string }[] {
	const sources = ambientSources(device);
	const labels = sources.map(sourceLabel);
	return sources.map((source, i) => ({
		id: source.id,
		label:
			labels.filter((l) => l === labels[i]).length > 1 ? `${labels[i]} (${source.id})` : labels[i]
	}));
}

/** The device's existing source for a card, if there is one. */
export function findAmbientSource(
	device: LEDDevice | undefined,
	key: AmbientKey | 'image',
	asset?: string
): SourceConfig | undefined {
	return ambientSources(device).find((s) => {
		if (key === 'solid') return s.type === 'solid';
		if (s.type !== 'animation') return false;
		const effect = effectOf(s);
		if (effect.kind !== key) return false;
		return key !== 'image' || (effect.kind === 'image' && effect.asset === asset);
	});
}

function uniqueId(device: LEDDevice, base: string): string {
	const ids = new Set(device.sources.map((s) => s.id));
	const slug = base.toLowerCase().replace(/[^a-z0-9-]+/g, '-');
	let id = slug;
	for (let n = 2; ids.has(id); n++) id = `${slug}-${n}`;
	return id;
}

function newAmbientSource(device: LEDDevice, key: AmbientKey | 'image', asset = ''): SourceConfig {
	if (key === 'solid') {
		return { type: 'solid', id: uniqueId(device, 'solid-white'), color: WHITE, mappings: [] };
	}
	return {
		type: 'animation',
		id: uniqueId(device, key === 'image' ? `anim-image-${asset}` : `anim-${key}`),
		speed: 1,
		mappings: [],
		effect: defaultEffect(key, asset)
	};
}

/**
 * `playback` updates on the server's next tick, so a response right after a
 * change can still show the old state. Fetch again shortly after.
 */
export function refreshSoon(delayMs = 250) {
	setTimeout(() => void deviceStore.refresh().catch(() => {}), delayMs);
}

/**
 * Show a card's effect: reuse the device's source for it or add one with
 * defaults, select it and follow it. This stops TV sync.
 */
export async function selectAmbient(
	device: LEDDevice,
	key: AmbientKey | 'image',
	asset?: string
): Promise<string> {
	const existing = findAmbientSource(device, key, asset);
	const source = existing ?? newAmbientSource(device, key, asset);
	const patch: DevicePatch = { selectedSource: source.id };
	if (!existing) patch.sources = [...device.sources, source];
	await selectAndFollow(device.id, patch);
	return source.id;
}

/**
 * The device's source for a card, creating it with defaults if needed, without
 * selecting it. Returns the source id and the source list to save (unchanged
 * when it already existed). Used to pick a no-video fallback while syncing.
 */
export function ensureAmbientSource(
	device: LEDDevice,
	key: AmbientKey | 'image',
	asset?: string
): { id: string; sources: SourceConfig[] } {
	const existing = findAmbientSource(device, key, asset);
	if (existing) return { id: existing.id, sources: device.sources };
	const source = newAmbientSource(device, key, asset);
	return { id: source.id, sources: [...device.sources, source] };
}

/** Select an existing source by id and follow it. */
export async function selectSourceById(device: LEDDevice, id: string) {
	await selectAndFollow(device.id, { selectedSource: id });
}

async function selectAndFollow(deviceId: string, patch: DevicePatch) {
	const updated = await deviceStore.patch(deviceId, patch);
	if (updated.controlMode !== 'follow') await deviceStore.setControlMode(deviceId, 'follow');
	refreshSoon();
}

/** Replace one source (same id) on the device. */
export async function saveSource(device: LEDDevice, source: SourceConfig) {
	await deviceStore.patch(device.id, {
		sources: device.sources.map((s) => (s.id === source.id ? source : s))
	});
	refreshSoon();
}

/**
 * Remove an ambient source. If it was selected, switch to the last ambient
 * source, another ambient source, a TV mapping, or a white fill, in that order.
 * The server drops no-video references to it.
 */
export async function deleteAmbientSource(device: LEDDevice, id: string) {
	let sources = device.sources.filter((s) => s.id !== id);
	if (device.selectedSource !== id) {
		await deviceStore.patch(device.id, { sources });
		return;
	}
	const remaining = { ...device, sources };
	const next =
		sources.find((s) => s.id === device.lastAmbientSource && isAmbient(s)) ??
		sources.find(isAmbient) ??
		calibratedSources(remaining)[0];
	let selected = next?.id;
	if (!selected) {
		const white = newAmbientSource(remaining, 'solid');
		sources = [...sources, white];
		selected = white.id;
	}
	await deviceStore.patch(device.id, { sources, selectedSource: selected });
	refreshSoon();
}

export function rgbToHex([r, g, b]: RGB): string {
	return `#${[r, g, b].map((v) => v.toString(16).padStart(2, '0')).join('')}`;
}

export function hexToRgb(hex: string): RGB {
	const n = parseInt(hex.replace('#', ''), 16);
	return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

export function rgbCss([r, g, b]: RGB): string {
	return `rgb(${r} ${g} ${b})`;
}
