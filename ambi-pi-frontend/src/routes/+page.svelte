<script lang="ts">
	import { goto } from '$app/navigation';
	import LedDeviceCard from '$lib/components/cards/LedDeviceCard.svelte';
	import { createCapture, listCameras, listCaptures } from '$lib/api';
	import { STATUS_STYLES, captureStatus } from '$lib/calibration/status';
	import { captureUsers, isUsbLink, newCaptureConfig, newUsbLinkConfig } from '$lib/capture/inputs';
	import Button from '$lib/components/input/Button.svelte';
	import SettingRow from '$lib/components/layout/SettingRow.svelte';
	import NoDeviceFoundSection from '$lib/components/pages/add-device/dashboard/NoDeviceFoundSection.svelte';
	import { deviceStore } from '$lib/stores/deviceStore';
	import type { CameraView, CaptureConfig, CaptureView } from '$lib/types/ledDevice';
	import { onMount } from 'svelte';

	let deviceIds = $derived(Object.keys($deviceStore.ledDevices));
	const devices = $derived(Object.values($deviceStore.ledDevices));

	// ── Inputs ────────────────────────────────────────────────────────────────
	// Configured inputs come from the config; cameras the server can see but no
	// input uses yet are listed after them with a + to set one up, and so is
	// the computer over USB until it has an input.
	let captures = $state<CaptureView[]>([]);
	let cameras = $state<CameraView[]>([]);
	let inputsLoaded = $state(false);
	let inputsError = $state('');

	async function loadInputs() {
		const [capturesResult, camerasResult] = await Promise.allSettled([
			listCaptures(),
			listCameras()
		]);
		if (capturesResult.status === 'fulfilled') {
			captures = capturesResult.value;
			inputsError = '';
		} else {
			inputsError = 'Couldn’t load video inputs';
		}
		// Older servers have no camera list; just show the configured inputs.
		cameras = camerasResult.status === 'fulfilled' ? camerasResult.value : [];
		inputsLoaded = true;
	}

	// The server matches cameras to inputs by name (numbers can shift).
	const cameraName = (capture: CaptureView) =>
		(isUsbLink(capture) ? 'Computer over USB' : null) ??
		capture.camera_name ??
		cameras.find((c) => c.capture_id === capture.id)?.name ??
		`Camera ${capture.camera_index}`;
	const newCameras = $derived(cameras.filter((camera) => !camera.capture_id));
	const hasUsbLink = $derived(captures.some(isUsbLink));

	/** Which "set up" row is busy or failed: `camera-<index>` or `usb`. */
	let adding = $state<string | null>(null);
	let addError = $state<{ key: string; message: string } | null>(null);

	const addInput = async (key: string, config: CaptureConfig) => {
		adding = key;
		addError = null;
		try {
			await createCapture(config);
			goto(`/input/${encodeURIComponent(config.id)}`);
		} catch (error) {
			addError = {
				key,
				message: error instanceof Error ? error.message : 'Could not add the input'
			};
			adding = null;
		}
	};
	const takenIds = () => captures.map((c) => c.id);

	onMount(() => {
		void deviceStore.refresh().catch((error) => console.error(error));
		void loadInputs();
	});

	const togglePower = async (deviceId: string, event?: MouseEvent) => {
		event?.preventDefault();
		event?.stopPropagation();
		const device = $deviceStore.ledDevices[deviceId];
		if (!device) return;
		try {
			await deviceStore.patch(deviceId, { powered: !device.powered });
		} catch (error) {
			console.error(error);
		}
	};
</script>

{#snippet setupRow(
	key: string,
	icon: string,
	label: string,
	detail: string,
	divider: boolean,
	makeConfig: () => CaptureConfig
)}
	<div class="flex items-center gap-3 px-4 py-3 {divider ? 'border-t border-white/5' : ''}">
		<span
			class="flex size-9 shrink-0 items-center justify-center rounded-lg bg-slate-800 text-slate-400"
		>
			<span class="material-symbols-outlined text-[20px]!">{icon}</span>
		</span>
		<span class="min-w-0 flex-1">
			<span class="block truncate text-sm font-semibold text-slate-300">{label}</span>
			{#if addError?.key === key}
				<span class="block text-xs text-red-400">{addError.message}</span>
			{:else}
				<span class="block truncate text-xs text-slate-500">{detail}</span>
			{/if}
		</span>
		<button
			type="button"
			onclick={() => addInput(key, makeConfig())}
			disabled={adding !== null}
			class="bg-primary/15 hover:bg-primary/25 flex size-9 shrink-0 items-center justify-center rounded-lg text-blue-300 transition-colors disabled:opacity-50"
			aria-label="Set up {label} as an input"
			title="Set up as an input"
		>
			<span class="material-symbols-outlined text-[20px]! {adding === key ? 'animate-spin' : ''}"
				>{adding === key ? 'progress_activity' : 'add'}</span
			>
		</button>
	</div>
{/snippet}

<div class="bg-background-dark relative mx-auto flex min-h-screen w-full max-w-md flex-col">
	<header
		class="bg-background-dark/95 sticky top-0 z-10 flex items-center justify-between px-4 pt-4 pb-2 backdrop-blur"
	>
		<h1 class="text-2xl font-bold text-white">Home</h1>
		<a
			href="/settings"
			class="flex size-11 items-center justify-end text-slate-400 transition-colors hover:text-white"
			aria-label="Settings"
			title="Settings"
		>
			<span class="material-symbols-outlined text-[22px]!">settings</span>
		</a>
	</header>

	<main class="flex flex-1 flex-col gap-6 px-4 pt-4 pb-8">
		{#if deviceIds.length > 0}
			<section>
				<h2 class="px-1 pb-2 text-xs font-semibold tracking-wider text-slate-500 uppercase">
					Devices
				</h2>
				<div class="flex flex-col gap-4">
					{#each deviceIds as deviceId (deviceId)}
						{@const device = $deviceStore.ledDevices[deviceId]}
						<LedDeviceCard
							id={deviceId}
							deviceName={device.name}
							icon={device.icon ?? 'devices'}
							powered={device.powered}
							connected={device.connected}
							ledCount={device.ledCount}
							onPower={(event) => togglePower(deviceId, event)}
						/>
					{/each}
				</div>
			</section>
		{:else}
			<div class="flex flex-1 flex-col justify-center">
				<NoDeviceFoundSection />
			</div>
		{/if}

		<section>
			<h2 class="px-1 pb-2 text-xs font-semibold tracking-wider text-slate-500 uppercase">
				Inputs
			</h2>
			{#if !inputsLoaded}
				<div class="h-16 animate-pulse rounded-2xl bg-slate-900/60"></div>
			{:else if inputsError}
				<p class="rounded-2xl bg-slate-900/80 px-4 py-3.5 text-sm text-red-400">{inputsError}</p>
			{:else}
				<div class="overflow-hidden rounded-2xl bg-slate-900/80">
					{#each captures as capture, i (capture.id)}
						{@const status = captureStatus(capture)}
						{@const users = new Set(captureUsers(devices, capture.id).map((u) => u.device.id)).size}
						<SettingRow
							icon={isUsbLink(capture)
								? 'computer'
								: status.tone === 'off'
									? 'videocam_off'
									: 'videocam'}
							label={capture.id}
							detail="{cameraName(capture)} · {users
								? `${users} device${users === 1 ? '' : 's'}`
								: 'Not used'}"
							href="/input/{encodeURIComponent(capture.id)}"
							divider={i > 0}
						>
							<span
								class="flex shrink-0 items-center gap-1 rounded-full px-2 py-0.5 text-[10px] font-bold uppercase {STATUS_STYLES[
									status.tone
								].box}"
							>
								<span class="size-1.5 rounded-full {STATUS_STYLES[status.tone].dot}"></span>
								{status.label}
							</span>
						</SettingRow>
					{/each}
					{#each newCameras as camera, i (camera.index)}
						{@render setupRow(
							`camera-${camera.index}`,
							'videocam',
							camera.name,
							`Camera ${camera.index} · Not set up`,
							captures.length > 0 || i > 0,
							() => newCaptureConfig(camera, takenIds())
						)}
					{/each}
					{#if !hasUsbLink}
						{@render setupRow(
							'usb',
							'computer',
							'Computer (USB)',
							'Screen colours from ambi-desk · Not set up',
							captures.length > 0 || newCameras.length > 0,
							() => newUsbLinkConfig(takenIds())
						)}
					{/if}
				</div>
			{/if}
		</section>

		<div class="mt-auto">
			<Button onclick={() => goto('/add-device')} icon="add">Add device</Button>
		</div>
	</main>
</div>
