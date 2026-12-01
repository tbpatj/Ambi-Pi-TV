<script lang="ts">
	/**
	 * Device settings: everything the add-device wizard sets, as one-line rows
	 * that save as soon as they change, plus TV mappings and deleting the device.
	 */
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { calibratedSources } from '$lib/calibration/sources';
	import { mappingStatus } from '$lib/calibration/status';
	import BreadCrumb from '$lib/components/layout/BreadCrumb.svelte';
	import SettingRow from '$lib/components/layout/SettingRow.svelte';
	import { LED_TYPE_OPTIONS, pinDescription, pinDropdownOptions } from '$lib/hardware/pins';
	import { deviceStore } from '$lib/stores/deviceStore';
	import type { DevicePatch, LEDDeviceType } from '$lib/types/ledDevice';
	import { onMount } from 'svelte';

	const deviceId = $derived(page.params.id ?? '');
	const device = $derived($deviceStore.ledDevices[deviceId]);
	let loaded = $state(false);

	onMount(() => {
		void deviceStore
			.refresh()
			.catch(() => {})
			.finally(() => (loaded = true));
	});

	const otherDevices = $derived(
		Object.values($deviceStore.ledDevices).filter((d) => d.id !== deviceId)
	);
	const pinOptions = $derived(pinDropdownOptions(otherDevices, true));
	const mappings = $derived(calibratedSources(device));

	// Text fields keep a local draft and save on change (blur / Enter), so the
	// value doesn't jump around while typing. Re-seeded when the device changes.
	let nameDraft = $state('');
	let ledCountDraft = $state('');
	$effect(() => {
		if (!device) return;
		nameDraft = device.name;
		ledCountDraft = String(device.ledCount);
	});

	// Per-row save state: which row is saving, and any error to show under it.
	let savingKey = $state<string | null>(null);
	let errors = $state<Record<string, string>>({});

	const save = async (key: string, patch: DevicePatch) => {
		if (!device) return;
		savingKey = key;
		errors = { ...errors, [key]: '' };
		try {
			await deviceStore.patch(device.id, patch);
		} catch (error) {
			errors = {
				...errors,
				[key]: error instanceof Error ? error.message : 'Could not save'
			};
			// Put the field back to what the server has.
			nameDraft = device.name;
			ledCountDraft = String(device.ledCount);
		} finally {
			savingKey = null;
		}
	};

	const saveName = () => {
		const name = nameDraft.trim();
		if (!device || name === device.name) return;
		if (!name) {
			errors = { ...errors, name: 'Name can’t be empty' };
			nameDraft = device.name;
			return;
		}
		void save('name', { name });
	};

	const MAX_LEDS = 1000;
	const saveLedCount = () => {
		if (!device) return;
		const count = Number(ledCountDraft);
		if (count === device.ledCount) return;
		if (!Number.isInteger(count) || count < 1 || count > MAX_LEDS) {
			errors = { ...errors, ledCount: `Enter a whole number from 1 to ${MAX_LEDS}` };
			ledCountDraft = String(device.ledCount);
			return;
		}
		void save('ledCount', { ledCount: count });
	};

	/** Highest LED index any TV mapping uses, to warn when the strip is shortened. */
	const highestMappedLed = $derived(
		Math.max(
			-1,
			...mappings.flatMap((s) => (s.edge_mappings ?? []).flatMap((m) => [m.led_start, m.led_end]))
		)
	);
	const ledCountWarning = $derived(
		device && highestMappedLed >= device.ledCount
			? `TV zones use LEDs up to ${highestMappedLed}, but the strip now ends at LED ${device.ledCount - 1}. Reconfigure the mapping to use the new length.`
			: ''
	);

	const pinDetail = $derived(pinDescription(device?.pin));

	const GAMMA = [
		{ value: 1, label: 'Off (1.0)' },
		{ value: 2.2, label: 'Standard (2.2)' },
		{ value: 2.8, label: 'Strong (2.8)' }
	];
	const gammaOptions = $derived(
		!device || GAMMA.some((o) => o.value === device.gamma)
			? GAMMA
			: [...GAMMA, { value: device.gamma, label: `Custom (${device.gamma.toFixed(1)})` }]
	);

	// Delete asks for a second tap instead of a modal (STYLE_GUIDE → Destructive actions).
	let confirmingDelete = $state(false);
	let deleting = $state(false);
	let deleteError = $state('');

	const onDelete = async () => {
		if (!device) return;
		if (!confirmingDelete) {
			confirmingDelete = true;
			return;
		}
		deleting = true;
		deleteError = '';
		try {
			await deviceStore.remove(device.id);
			goto('/');
		} catch (error) {
			deleteError = error instanceof Error ? error.message : 'Could not delete the device';
			deleting = false;
		}
	};

	const input =
		'focus:ring-primary h-10 rounded-lg bg-slate-800 px-3 text-sm text-white outline-none placeholder:text-slate-500 focus:ring-2 disabled:opacity-50';
	const select =
		'focus:ring-primary h-10 w-full cursor-pointer appearance-none truncate rounded-lg bg-slate-800 pr-8 pl-3 text-sm text-white outline-none focus:ring-2 disabled:opacity-50';
</script>

{#snippet sectionLabel(text: string)}
	<h2 class="px-1 pb-2 text-xs font-semibold tracking-wider text-slate-500 uppercase">{text}</h2>
{/snippet}

{#snippet chevronDown()}
	<span
		class="material-symbols-outlined pointer-events-none absolute top-1/2 right-2 -translate-y-1/2 text-[18px]! text-slate-400"
		>expand_more</span
	>
{/snippet}

<div class="bg-background-dark relative mx-auto flex min-h-screen w-full max-w-md flex-col">
	<BreadCrumb onBack={() => goto(`/device/${deviceId}`)} title="Settings" />

	{#if !device}
		<p class="px-6 py-12 text-center text-slate-500">
			{loaded ? 'This device was not found on the server.' : 'Loading…'}
		</p>
	{:else}
		<main class="flex flex-1 flex-col gap-6 px-4 pt-2 pb-8">
			<section>
				{@render sectionLabel('Device')}
				<div class="overflow-hidden rounded-2xl bg-slate-900/80">
					<SettingRow icon="badge" label="Name" for="setting-name" error={errors.name}>
						<input
							id="setting-name"
							type="text"
							bind:value={nameDraft}
							onchange={saveName}
							onkeydown={(e) => e.key === 'Enter' && (e.currentTarget as HTMLInputElement).blur()}
							disabled={savingKey === 'name'}
							maxlength="40"
							class="{input} w-40"
						/>
					</SettingRow>
				</div>
			</section>

			<section>
				{@render sectionLabel('LED strip')}
				<div class="overflow-hidden rounded-2xl bg-slate-900/80">
					<SettingRow icon="memory" label="LED type" for="setting-type" error={errors.protocol}>
						<div class="relative w-32">
							<select
								id="setting-type"
								value={device.protocol}
								onchange={(e) =>
									save('protocol', {
										protocol: (e.currentTarget as HTMLSelectElement).value as LEDDeviceType
									})}
								disabled={savingKey === 'protocol'}
								class={select}
							>
								{#each LED_TYPE_OPTIONS as option (option.value)}
									<option value={option.value}>{option.short}</option>
								{/each}
							</select>
							{@render chevronDown()}
						</div>
					</SettingRow>
					<SettingRow
						icon="settings_input_component"
						label="Data pin"
						detail={pinDetail}
						for="setting-pin"
						error={errors.pin}
						divider
					>
						<div class="relative w-32">
							<select
								id="setting-pin"
								value={device.pin}
								onchange={(e) =>
									save('pin', { pin: Number((e.currentTarget as HTMLSelectElement).value) })}
								disabled={savingKey === 'pin'}
								class={select}
							>
								{#each pinOptions as option (option.value)}
									<option value={option.value} disabled={option.disabled}>{option.text}</option>
								{/each}
							</select>
							{@render chevronDown()}
						</div>
					</SettingRow>
					<SettingRow
						icon="straighten"
						label="LED count"
						for="setting-led-count"
						error={errors.ledCount}
						divider
					>
						<input
							id="setting-led-count"
							type="number"
							inputmode="numeric"
							min="1"
							max={MAX_LEDS}
							bind:value={ledCountDraft}
							onchange={saveLedCount}
							onkeydown={(e) => e.key === 'Enter' && (e.currentTarget as HTMLInputElement).blur()}
							disabled={savingKey === 'ledCount'}
							class="{input} w-24 text-right font-mono [&::-webkit-inner-spin-button]:hidden [&::-webkit-outer-spin-button]:hidden"
						/>
					</SettingRow>
					<SettingRow
						icon="contrast"
						label="Gamma"
						detail="Truer dark colours"
						for="setting-gamma"
						error={errors.gamma}
						divider
					>
						<div class="relative w-36">
							<select
								id="setting-gamma"
								value={device.gamma}
								onchange={(e) =>
									save('gamma', { gamma: Number((e.currentTarget as HTMLSelectElement).value) })}
								disabled={savingKey === 'gamma'}
								class={select}
							>
								{#each gammaOptions as option (option.value)}
									<option value={option.value}>{option.label}</option>
								{/each}
							</select>
							{@render chevronDown()}
						</div>
					</SettingRow>
				</div>
				{#if ledCountWarning && !errors.ledCount}
					<p class="px-1 pt-2 text-xs leading-relaxed text-amber-300">{ledCountWarning}</p>
				{/if}
			</section>

			<section>
				{@render sectionLabel('TV mapping')}
				<div class="overflow-hidden rounded-2xl bg-slate-900/80">
					{#each mappings as mapping, i (mapping.id)}
						{@const status = mappingStatus(device, mapping.id)}
						<SettingRow
							icon="tv"
							label={mapping.capture_id ?? mapping.id}
							detail="{mapping.edge_mappings?.length ?? 0} zones{status.tone === 'off' &&
							status.label === 'Not active'
								? ''
								: ` · ${status.label}`}"
							href="/device/{device.id}/sync/{encodeURIComponent(mapping.id)}"
							divider={i > 0}
						/>
					{/each}
					<SettingRow
						icon="add"
						label={mappings.length ? 'New mapping' : 'Calibrate TV screen'}
						detail={mappings.length ? 'Another input or layout' : 'Required for sync mode'}
						cta={mappings.length === 0}
						href={mappings.length
							? `/device/${device.id}/calibrate?new=1`
							: `/device/${device.id}/calibrate`}
						divider={mappings.length > 0}
					/>
				</div>
			</section>

			<div class="mt-auto pt-4">
				{#if deleteError}
					<p class="mb-2 text-center text-sm text-red-400">{deleteError}</p>
				{/if}
				<button
					type="button"
					onclick={onDelete}
					disabled={deleting}
					class="flex w-full items-center justify-center gap-2 rounded-xl px-4 py-3.5 text-sm font-semibold transition-colors disabled:opacity-60 {confirmingDelete
						? 'bg-red-600 text-white hover:bg-red-500'
						: 'bg-red-500/10 text-red-400 hover:bg-red-500/20'}"
				>
					<span class="material-symbols-outlined text-[20px]!">delete</span>
					{#if deleting}
						Deleting…
					{:else if confirmingDelete}
						Tap again to delete {device.name}
					{:else}
						Delete device
					{/if}
				</button>
				{#if confirmingDelete && !deleting}
					<button
						type="button"
						onclick={() => (confirmingDelete = false)}
						class="mt-2 w-full py-2 text-xs text-slate-400 hover:text-white"
					>
						Cancel
					</button>
				{/if}
			</div>
		</main>
	{/if}
</div>
