/**
 * Shared loading for the per-mapping pages under /device/[id]/sync/[sourceId]:
 * the device, the mapping (capture source) being looked at, and its video input.
 */
import { listCaptures } from '$lib/api';
import { deviceStore } from '$lib/stores/deviceStore';
import type { CaptureView } from '$lib/types/ledDevice';
import { fromStore } from 'svelte/store';

export function createSyncSourceState(ids: () => { deviceId: string; sourceId: string }) {
	const devices = fromStore(deviceStore);

	let captures = $state<CaptureView[]>([]);
	let capturesLoading = $state(true);
	let capturesError = $state('');
	let devicesLoaded = $state(false);

	const device = $derived(devices.current.ledDevices[ids().deviceId]);
	const source = $derived(
		device?.sources.find((s) => s.id === ids().sourceId && s.type === 'capture')
	);
	const capture = $derived(captures.find((c) => c.id === source?.capture_id) ?? null);

	async function loadCaptures() {
		capturesLoading = true;
		capturesError = '';
		try {
			captures = await listCaptures();
		} catch (error) {
			capturesError = error instanceof Error ? error.message : 'Could not load video inputs';
		} finally {
			capturesLoading = false;
		}
	}

	async function load() {
		await Promise.all([
			loadCaptures(),
			deviceStore
				.refresh()
				.catch(() => {})
				.finally(() => (devicesLoaded = true))
		]);
	}

	return {
		get device() {
			return device;
		},
		get source() {
			return source;
		},
		get capture() {
			return capture;
		},
		get captures() {
			return captures;
		},
		get capturesLoading() {
			return capturesLoading;
		},
		get capturesError() {
			return capturesError;
		},
		/** True once loading finished, so "not found" can be told apart from "loading". */
		get loaded() {
			return devicesLoaded && !capturesLoading;
		},
		load,
		loadCaptures
	};
}
