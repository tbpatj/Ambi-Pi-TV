<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import {
		activeSyncSource,
		calibratedSources,
		selectSyncSource,
		stopSync
	} from '$lib/calibration/sources';
	import { deviceStore } from '$lib/stores/deviceStore';
	import {
		brightnessToPercent,
		percentToBrightness,
		type SourceConfig
	} from '$lib/types/ledDevice';
	import { onMount } from 'svelte';

	const deviceId = $derived(page.params.id ?? '');
	const device = $derived($deviceStore.ledDevices[deviceId]);
	let loaded = $state(false);
	let brightnessPercent = $state(0);
	let saving = $state(false);

	$effect(() => {
		if (device) {
			brightnessPercent = brightnessToPercent(device.brightness);
		}
	});

	onMount(() => {
		void deviceStore.refresh().finally(() => {
			loaded = true;
		});
	});

	const togglePower = async () => {
		if (!device) return;
		saving = true;
		try {
			await deviceStore.patch(device.id, { powered: !device.powered });
		} catch (error) {
			console.error(error);
		} finally {
			saving = false;
		}
	};

	// A device is calibrated once it has a capture source with TV edge mappings
	// (what the calibration wizard saves). A strip can hold several, one per
	// input or layout; the dropdown picks which one drives it.
	const syncSources = $derived(calibratedSources(device));
	const activeSync = $derived(activeSyncSource(device));
	const OFF = '__off';
	const NEW = '__new';

	/** Dropdown label: the input name, plus the source id when one input has several. */
	const syncLabel = (source: SourceConfig) => {
		const sameInput = syncSources.filter((s) => s.capture_id === source.capture_id).length;
		return sameInput > 1 ? `${source.capture_id} (${source.id})` : (source.capture_id ?? source.id);
	};

	const chooseSync = async (e: Event) => {
		const select = e.currentTarget as HTMLSelectElement;
		const value = select.value;
		if (!device) return;
		if (value === NEW) {
			// Snap back so the select doesn't show "New" if they back out.
			select.value = activeSync?.id ?? OFF;
			goto(`/device/${device.id}/calibrate?new=1`);
			return;
		}
		saving = true;
		try {
			if (value === OFF) {
				await stopSync(device);
			} else {
				await selectSyncSource(device, value);
			}
		} catch (error) {
			console.error(error);
			select.value = activeSync?.id ?? OFF;
		} finally {
			saving = false;
		}
	};

	const commitBrightness = async () => {
		if (!device) return;
		saving = true;
		try {
			await deviceStore.patch(device.id, {
				brightness: percentToBrightness(brightnessPercent)
			});
		} catch (error) {
			console.error(error);
		} finally {
			saving = false;
		}
	};
</script>

<div
	class="relative mx-auto flex min-h-screen w-full max-w-[480px] flex-col overflow-x-hidden border-x border-gray-800/20 shadow-2xl"
>
	<div
		class="bg-background-light dark:bg-background-dark sticky top-0 z-50 flex items-center justify-between p-4 pb-2"
	>
		<div class="flex size-12 shrink-0 items-center text-gray-900 dark:text-white">
			<button onclick={() => goto('/')} class="flex items-center" aria-label="Back">
				<span class="material-symbols-outlined cursor-pointer">arrow_back_ios</span>
			</button>
		</div>
		<div class="flex flex-1 flex-col items-center">
			<h2 class="text-lg leading-tight font-bold tracking-tight text-gray-900 dark:text-white">
				{device?.name ?? 'Device'}
			</h2>
			<span class="text-primary text-[10px] font-bold tracking-widest uppercase">
				{#if device}
					{device.connected ? 'Connected' : 'Disconnected'} • {device.ledCount} LEDs
				{:else if loaded}
					Not found
				{:else}
					Loading
				{/if}
			</span>
		</div>
		<div class="flex w-12 items-center justify-end">
			<button
				class="flex h-12 cursor-pointer items-center justify-center rounded-lg bg-transparent p-0 text-gray-900 dark:text-white"
			>
				<span class="material-symbols-outlined">settings</span>
			</button>
		</div>
	</div>
	{#if device}
		<div class="flex flex-col items-center gap-8 px-4 py-6">
			<div class="group relative">
				<div
					class="bg-primary/20 group-hover:bg-primary/30 absolute -inset-4 rounded-full blur-2xl transition-all"
				></div>
				<button
					onclick={togglePower}
					disabled={saving}
					class={`border-primary bg-background-dark relative flex size-32 items-center justify-center rounded-full border-4 ${
						device.powered ? 'shadow-[0_0_30px_rgba(19,91,236,0.5)]' : 'opacity-60 shadow-none'
					}`}
				>
					<span
						class={`material-symbols-outlined text-5xl font-bold ${device.powered ? 'text-primary' : 'text-gray-400'}`}
						>power_settings_new</span
					>
				</button>
			</div>
			<div class="@container w-full">
				<div
					class="relative flex w-full flex-col items-start justify-between gap-3 rounded-2xl border border-gray-100 bg-white/5 p-4 dark:border-white/10 dark:bg-white/5"
				>
					<div class="flex w-full shrink-[3] items-center justify-between">
						<div class="flex items-center gap-2">
							<span class="material-symbols-outlined text-primary">light_mode</span>
							<p class="text-base leading-normal font-medium text-gray-900 dark:text-white">
								Brightness
							</p>
						</div>
						<p class="text-primary text-sm leading-normal font-bold">{brightnessPercent}%</p>
					</div>
					<div class="flex h-6 w-full items-center gap-4">
						<input
							type="range"
							min="0"
							max="100"
							bind:value={brightnessPercent}
							onpointerup={commitBrightness}
							onchange={commitBrightness}
							class="accent-primary h-2 w-full"
						/>
					</div>
				</div>
			</div>
		</div>
		<div>
			<h2
				class="px-4 pt-5 pb-3 text-[22px] leading-tight font-bold tracking-[-0.015em] text-gray-900 dark:text-white"
			>
				Sync Mode
			</h2>
			{#if syncSources.length > 0}
				<div class="px-4 pb-2">
					<div class="border-primary/30 bg-primary/5 flex flex-col gap-3 rounded-xl border p-5">
						<div class="flex items-center gap-2">
							<span class="material-symbols-outlined text-primary">sync</span>
							<p class="text-base leading-tight font-bold text-gray-900 dark:text-white">
								Sync with TV Content
							</p>
						</div>
						<div class="flex items-center gap-2">
							<div class="relative min-w-0 flex-1">
								<select
									value={activeSync?.id ?? OFF}
									onchange={chooseSync}
									disabled={saving}
									aria-label="TV sync input"
									class="focus:border-primary h-11 w-full cursor-pointer appearance-none truncate rounded-lg border border-white/10 bg-[#192233] pr-10 pl-3 text-sm text-white outline-none"
								>
									<option value={OFF}>Off</option>
									{#each syncSources as source (source.id)}
										<option value={source.id}>{syncLabel(source)}</option>
									{/each}
									<option value={NEW}>+ New…</option>
								</select>
								<span
									class="material-symbols-outlined pointer-events-none absolute top-1/2 right-3 -translate-y-1/2 text-[20px]! text-[#92a4c9]"
									>expand_more</span
								>
							</div>
							<button
								type="button"
								onclick={() =>
									activeSync &&
									goto(`/device/${device.id}/sync/${encodeURIComponent(activeSync.id)}`)}
								disabled={!activeSync}
								class="flex size-11 shrink-0 items-center justify-center rounded-lg border border-white/10 bg-[#192233] text-[#92a4c9] transition-colors hover:text-white disabled:cursor-not-allowed disabled:opacity-40"
								aria-label="Manage the selected TV mapping"
								title="Manage the selected TV mapping"
							>
								<span class="material-symbols-outlined text-[20px]!">tune</span>
							</button>
						</div>
					</div>
				</div>
			{:else}
				<div class="px-4">
					<button
						onclick={() => goto(`/device/${device.id}/calibrate`)}
						class="bg-primary hover:bg-primary/90 flex w-full items-center justify-between rounded-xl p-4 text-white shadow-lg transition-all active:scale-[0.98]"
					>
						<div class="flex items-center gap-3">
							<div class="relative size-9">
								<span class="material-symbols-outlined text-3xl! leading-none">tv</span>
								<span
									class="material-symbols-outlined bg-primary absolute -right-1 -bottom-1 flex size-[18px] items-center justify-center rounded-full text-[14px]! leading-none"
									>settings</span
								>
							</div>
							<div class="text-left">
								<p class="text-sm leading-none font-bold">Calibrate TV Screen</p>
								<p class="mt-1 text-[11px] font-semibold tracking-wider uppercase opacity-80">
									Required for Sync Mode
								</p>
							</div>
						</div>
						<span class="material-symbols-outlined">chevron_right</span>
					</button>
				</div>
			{/if}
		</div>
		<div class="flex flex-col">
			<h2
				class="px-4 pt-5 pb-3 text-[22px] leading-tight font-bold tracking-[-0.015em] text-gray-900 dark:text-white"
			>
				Animations
			</h2>
			<div class="custom-scrollbar flex gap-4 overflow-x-auto px-4 pb-4">
				<div
					class="group flex h-40 w-32 flex-shrink-0 cursor-pointer flex-col items-center justify-between rounded-xl border border-gray-100 bg-white p-3 dark:border-white/10 dark:bg-white/5"
				>
					<div
						class="glow-rainbow h-20 w-full rounded-lg opacity-80 shadow-lg transition-opacity group-hover:opacity-100"
					></div>
					<p class="mt-2 text-sm font-bold text-gray-900 dark:text-white">Rainbow</p>
					<span class="text-primary text-[10px] font-bold uppercase">Active</span>
				</div>
				<div
					class="flex h-40 w-32 flex-shrink-0 cursor-pointer flex-col items-center justify-between rounded-xl border border-gray-100 bg-white p-3 dark:border-white/10 dark:bg-white/5"
				>
					<div
						class="flex h-20 w-full items-center justify-center rounded-lg bg-blue-500 shadow-[0_0_15px_rgba(59,130,246,0.5)]"
					>
						<span class="material-symbols-outlined text-3xl text-white">favorite</span>
					</div>
					<p class="mt-2 text-sm font-bold text-gray-900 dark:text-white">Pulse</p>
					<span class="text-[10px] font-bold text-gray-500 uppercase">Preset</span>
				</div>
				<div
					class="flex h-40 w-32 flex-shrink-0 cursor-pointer flex-col items-center justify-between rounded-xl border border-gray-100 bg-white p-3 dark:border-white/10 dark:bg-white/5"
				>
					<div
						class="flex h-20 w-full items-center justify-center rounded-lg bg-gradient-to-t from-red-600 to-orange-400 shadow-[0_0_15px_rgba(239,68,68,0.5)]"
					>
						<span class="material-symbols-outlined text-3xl text-white">local_fire_department</span>
					</div>
					<p class="mt-2 text-sm font-bold text-gray-900 dark:text-white">Fire</p>
					<span class="text-[10px] font-bold text-gray-500 uppercase">Preset</span>
				</div>
				<div
					class="flex h-40 w-32 flex-shrink-0 cursor-pointer flex-col items-center justify-between rounded-xl border border-gray-100 bg-white p-3 dark:border-white/10 dark:bg-white/5"
				>
					<div class="flex h-20 w-full items-center justify-center rounded-lg bg-white/20">
						<span class="material-symbols-outlined text-3xl text-white">wb_sunny</span>
					</div>
					<p class="mt-2 text-sm font-bold text-gray-900 dark:text-white">Static Glow</p>
					<span class="text-[10px] font-bold text-gray-500 uppercase">Custom</span>
				</div>
			</div>
		</div>
		<div class="mb-10">
			<h2
				class="px-4 pt-5 pb-3 text-[22px] leading-tight font-bold tracking-[-0.015em] text-gray-900 dark:text-white"
			>
				No Video Input Behavior
			</h2>
			<div class="flex flex-col gap-4 px-4">
				<div class="flex flex-col gap-1.5">
					<label class="px-1 text-sm font-medium text-gray-500 dark:text-gray-400"
						>Fallback Animation</label
					>
					<div class="relative">
						<select
							class="focus:ring-primary w-full appearance-none rounded-xl border border-gray-100 bg-white px-4 py-3 text-gray-900 focus:border-transparent focus:ring-2 dark:border-white/10 dark:bg-white/5 dark:text-white"
						>
							<option>Static Glow</option>
							<option>Breathing</option>
							<option>Off</option>
							<option>Last Animation</option>
						</select>
						<span
							class="material-symbols-outlined pointer-events-none absolute top-3 right-4 text-gray-400"
							>expand_more</span
						>
					</div>
				</div>
				<div class="flex flex-col gap-1.5">
					<label class="px-1 text-sm font-medium text-gray-500 dark:text-gray-400"
						>Auto-off Timer</label
					>
					<div class="relative">
						<select
							class="focus:ring-primary w-full appearance-none rounded-xl border border-gray-100 bg-white px-4 py-3 text-gray-900 focus:border-transparent focus:ring-2 dark:border-white/10 dark:bg-white/5 dark:text-white"
						>
							<option>Never</option>
							<option>15 mins</option>
							<option>30 mins</option>
							<option>1 hour</option>
							<option>2 hours</option>
						</select>
						<span
							class="material-symbols-outlined pointer-events-none absolute top-3 right-4 text-gray-400"
							>schedule</span
						>
					</div>
				</div>
			</div>
		</div>
	{:else if loaded}
		<p class="px-6 py-12 text-center text-slate-500">This device was not found on the server.</p>
	{/if}
	<div class="h-10"></div>
</div>

<style>
	.glow-rainbow {
		background: linear-gradient(
			90deg,
			#ff0000,
			#ff7f00,
			#ffff00,
			#00ff00,
			#0000ff,
			#4b0082,
			#8b00ff
		);
	}
	.custom-scrollbar::-webkit-scrollbar {
		display: none;
	}
	.custom-scrollbar {
		-ms-overflow-style: none;
		scrollbar-width: none;
	}
</style>
