import {
	createDevice as createDeviceApi,
	deleteDevice as deleteDeviceApi,
	listDevices,
	patchDevice as patchDeviceApi,
	previewDevice as previewDeviceApi,
	setControlMode as setControlModeApi
} from '$lib/api';
import type { ControlMode, CreateDeviceRequest, DevicePatch, LEDDevice, PreviewKind } from '$lib/types/ledDevice';
import { writable } from 'svelte/store';

interface DeviceStore {
	devices: string[];
	ledDevices: { [id: string]: LEDDevice };
}

function applyDevices(devices: LEDDevice[]): DeviceStore {
	return {
		devices: devices.map((device) => device.id),
		ledDevices: Object.fromEntries(devices.map((device) => [device.id, device]))
	};
}

function createDeviceStore() {
	const { subscribe, set, update } = writable<DeviceStore>({
		devices: [],
		ledDevices: {}
	});

	async function refresh() {
		const devices = await listDevices();
		set(applyDevices(devices));
		return devices;
	}

	return {
		subscribe,
		set,
		update,
		refresh,
		async create(body: CreateDeviceRequest) {
			const device = await createDeviceApi(body);
			await refresh();
			return device;
		},
		async patch(id: string, patch: DevicePatch) {
			const device = await patchDeviceApi(id, patch);
			await refresh();
			return device;
		},
		async remove(id: string) {
			await deleteDeviceApi(id);
			await refresh();
		},
		async preview(id: string, kind: PreviewKind) {
			const device = await previewDeviceApi(id, kind);
			await refresh();
			return device;
		},
		async setControlMode(id: string, mode: ControlMode) {
			const device = await setControlModeApi(id, mode);
			await refresh();
			return device;
		}
	};
}

export const deviceStore = createDeviceStore();
