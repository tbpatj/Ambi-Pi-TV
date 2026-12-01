/**
 * Saving, switching and deleting a strip's TV mappings (capture sources with
 * edge mappings). Shared by the device page, the calibration wizard and the
 * per-mapping menu so they all follow the same rules.
 */
import { deviceStore } from '$lib/stores/deviceStore';
import type { LEDDevice, SourceConfig } from '$lib/types/ledDevice';
import { toEdgeMappings, type Segment } from './mapping';

/** Capture sources that have been calibrated onto the TV edges. */
export function calibratedSources(device: LEDDevice | undefined): SourceConfig[] {
	return (
		device?.sources.filter((s) => s.type === 'capture' && (s.edge_mappings?.length ?? 0) > 0) ?? []
	);
}

/** The mapping currently driving the strip, if it is syncing at all. */
export function activeSyncSource(device: LEDDevice | undefined): SourceConfig | null {
	if (!device || device.controlMode !== 'follow') return null;
	return calibratedSources(device).find((s) => s.id === device.selectedSource) ?? null;
}

/** An unused `sync-<captureId>` id, suffixed with -2, -3… when taken. */
export function nextSyncSourceId(device: LEDDevice, captureId: string): string {
	const ids = new Set(device.sources.map((s) => s.id));
	let id = `sync-${captureId}`;
	for (let n = 2; ids.has(id); n++) id = `sync-${captureId}-${n}`;
	return id;
}

/**
 * Create or replace a TV mapping. Pass `id` to overwrite that source; leave it
 * out to add a new one. With `select`, the strip switches to it and follows.
 */
export async function saveSyncSource(
	device: LEDDevice,
	opts: { id?: string | null; captureId: string; segments: Segment[]; select?: boolean }
): Promise<string> {
	const id = opts.id ?? nextSyncSourceId(device, opts.captureId);
	const source: SourceConfig = {
		type: 'capture',
		id,
		capture_id: opts.captureId,
		// The calibration owns this source's mapping; drop raw index mappings.
		mappings: [],
		edge_mappings: toEdgeMappings(opts.segments)
	};
	const exists = device.sources.some((s) => s.id === id);
	const sources = exists
		? device.sources.map((s) => (s.id === id ? source : s))
		: [...device.sources, source];

	await deviceStore.patch(device.id, {
		sources,
		...(opts.select ? { selectedSource: id } : {})
	});
	if (opts.select) await deviceStore.setControlMode(device.id, 'follow');
	return id;
}

/** Point an existing mapping at a different video input, keeping its zones. */
export async function setSyncSourceInput(device: LEDDevice, id: string, captureId: string) {
	await deviceStore.patch(device.id, {
		sources: device.sources.map((s) => (s.id === id ? { ...s, capture_id: captureId } : s))
	});
}

/** Switch the strip to a mapping and make it follow the TV. */
export async function selectSyncSource(device: LEDDevice, id: string) {
	await deviceStore.patch(device.id, { selectedSource: id });
	await deviceStore.setControlMode(device.id, 'follow');
}

const WHITE_FILL: SourceConfig = {
	id: 'solid-white',
	type: 'solid',
	color: [255, 255, 255],
	mappings: []
};

/**
 * Sources plus the one to select when the strip stops syncing: another
 * non-capture source if there is one, otherwise a plain white fill (the strip
 * always needs a selected source).
 */
function withFallback(sources: SourceConfig[]): { sources: SourceConfig[]; selected: string } {
	const fallback = sources.find((s) => s.type !== 'capture');
	if (fallback) return { sources, selected: fallback.id };
	return { sources: [...sources, WHITE_FILL], selected: WHITE_FILL.id };
}

/** Stop syncing with the TV. */
export async function stopSync(device: LEDDevice) {
	const { sources, selected } = withFallback(device.sources);
	await deviceStore.patch(device.id, {
		...(sources !== device.sources ? { sources } : {}),
		selectedSource: selected
	});
}

/** Remove a mapping. If it was driving the strip, the strip stops syncing. */
export async function deleteSyncSource(device: LEDDevice, id: string) {
	const remaining = device.sources.filter((s) => s.id !== id);
	if (device.selectedSource !== id) {
		await deviceStore.patch(device.id, { sources: remaining });
		return;
	}
	const { sources, selected } = withFallback(remaining);
	await deviceStore.patch(device.id, { sources, selectedSource: selected });
}
