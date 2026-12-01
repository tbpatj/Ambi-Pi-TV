<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import {
		ambientOptions,
		ensureAmbientSource,
		findAmbientSource,
		PRESETS,
		selectAmbient,
		sourceLabel,
		type AmbientKey
	} from '$lib/animation/sources';
	import { ApiError, listAnimationAssets, uploadAnimationAsset } from '$lib/api';
	import {
		activeSyncSource,
		calibratedSources,
		selectSyncSource,
		stopSync
	} from '$lib/calibration/sources';
	import SettingRow from '$lib/components/layout/SettingRow.svelte';
	import EffectSwatch from '$lib/components/pages/animation/EffectSwatch.svelte';
	import { deviceStore } from '$lib/stores/deviceStore';
	import {
		brightnessToPercent,
		percentToBrightness,
		type AnimationAsset,
		type NoVideoAction,
		type NoVideoConfig,
		type SourceConfig
	} from '$lib/types/ledDevice';
	import { onMount } from 'svelte';

	const deviceId = $derived(page.params.id ?? '');
	const device = $derived($deviceStore.ledDevices[deviceId]);
	let loaded = $state(false);
	let brightnessPercent = $state(0);
	let draggingBrightness = false;
	let saving = $state(false);

	// Re-seed from the server, but not while the slider is held (polling would
	// otherwise snap it back).
	$effect(() => {
		const brightness = device?.brightness;
		if (brightness !== undefined && !draggingBrightness) {
			brightnessPercent = brightnessToPercent(brightness);
		}
	});

	const POLL_MS = 3000;
	onMount(() => {
		void deviceStore
			.refresh()
			.catch(() => {})
			.finally(() => {
				loaded = true;
			});
		void loadAssets();

		// Keep the live status fresh while the page is visible.
		const tick = () => {
			if (!document.hidden) void deviceStore.refresh().catch(() => {});
		};
		const timer = setInterval(tick, POLL_MS);
		document.addEventListener('visibilitychange', tick);
		return () => {
			clearInterval(timer);
			document.removeEventListener('visibilitychange', tick);
		};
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

	const sourceById = (id: string | null | undefined) =>
		id ? device?.sources.find((s) => s.id === id) : undefined;

	/** Live status line and pill for the sync card, from the server's playback state. */
	const syncStatus = $derived.by((): { text: string; pill: 'live' | 'warn' | 'off' } => {
		const playback = device?.playback;
		switch (playback?.state) {
			case 'syncing': {
				const source = sourceById(playback.sourceId) ?? activeSync;
				return { text: source ? `Following ${syncLabel(source)}` : 'Syncing', pill: 'live' };
			}
			case 'no_video_fallback': {
				const source = sourceById(playback.sourceId);
				return {
					text: source ? `No video · showing ${sourceLabel(source)}` : 'No video · lights off',
					pill: 'warn'
				};
			}
			case 'auto_off':
				return { text: 'Auto-off · waits for video', pill: 'off' };
		}
		// Older servers have no playback state: fall back to the selection.
		if (!playback && activeSync)
			return { text: `Following ${syncLabel(activeSync)}`, pill: 'live' };
		return { text: 'Off', pill: 'off' };
	});

	const PILLS = {
		live: { label: 'Syncing', box: 'bg-emerald-500/10 text-emerald-300', dot: 'bg-emerald-400' },
		warn: { label: 'No video', box: 'bg-amber-500/10 text-amber-300', dot: 'bg-amber-400' },
		off: { label: 'Off', box: 'bg-slate-800 text-slate-400', dot: 'bg-slate-500' }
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

	// ── Animations ────────────────────────────────────────────────────────────
	let assets = $state<AnimationAsset[]>([]);
	let animationError = $state('');
	/** Card being switched to, while the request runs. */
	let pendingCard = $state<string | null>(null);

	async function loadAssets() {
		try {
			assets = await listAnimationAssets();
		} catch {
			// The built-in effects still work without the asset list.
		}
	}

	interface Card {
		key: AmbientKey | 'image';
		cardId: string;
		label: string;
		kind: string;
		asset?: string;
		source?: SourceConfig;
	}

	const cards = $derived<Card[]>([
		...PRESETS.map((p) => ({
			key: p.key,
			cardId: p.key,
			label: p.label,
			kind: p.key === 'solid' ? 'Static' : 'Preset',
			source: findAmbientSource(device, p.key)
		})),
		...assets.map((a) => ({
			key: 'image' as const,
			cardId: `image:${a.name}`,
			label: a.name,
			kind: 'Image',
			asset: a.name,
			source: findAmbientSource(device, 'image', a.name)
		}))
	]);

	/** The source the strip is drawing now (playback), else the followed selection. */
	const drawnSourceId = $derived(
		device
			? device.playback
				? device.playback.sourceId
				: device.controlMode === 'follow'
					? device.selectedSource
					: null
			: null
	);

	const chooseCard = async (card: Card) => {
		if (!device || pendingCard) return;
		pendingCard = card.cardId;
		animationError = '';
		try {
			await selectAmbient(device, card.key, card.asset);
		} catch (error) {
			animationError = error instanceof Error ? error.message : 'Could not start the animation';
		} finally {
			pendingCard = null;
		}
	};

	let fileInput = $state<HTMLInputElement>();
	let uploading = $state(false);
	const MAX_UPLOAD_BYTES = 1024 * 1024;

	const onUpload = async () => {
		const file = fileInput?.files?.[0];
		if (fileInput) fileInput.value = '';
		if (!file || !device) return;
		animationError = '';
		if (file.type !== 'image/png' && !file.name.toLowerCase().endsWith('.png')) {
			animationError = 'Choose a PNG image.';
			return;
		}
		if (file.size > MAX_UPLOAD_BYTES) {
			animationError = 'That image is over 1 MB.';
			return;
		}
		uploading = true;
		try {
			const name = file.name.replace(/\.png$/i, '') || 'animation';
			const asset = await uploadAnimationAsset(name, file);
			await loadAssets();
			await selectAmbient(device, 'image', asset.name);
		} catch (error) {
			animationError =
				error instanceof ApiError && error.status === 400
					? 'That PNG can’t be used. It must be at most 512×512 and 1 MB.'
					: error instanceof Error
						? error.message
						: 'Could not upload the image';
		} finally {
			uploading = false;
		}
	};

	// ── When there's no video ─────────────────────────────────────────────────
	const noVideoOptions = $derived(ambientOptions(device));
	const actionValue = (action: NoVideoAction) =>
		action.kind === 'source' ? `src:${action.id}` : action.kind;
	const lastAmbient = $derived(sourceById(device?.lastAmbientSource));

	const AUTO_OFF = [
		{ value: null, label: 'Never' },
		{ value: 15 * 60, label: '15 min' },
		{ value: 30 * 60, label: '30 min' },
		{ value: 60 * 60, label: '1 hour' },
		{ value: 2 * 60 * 60, label: '2 hours' }
	];
	const autoOffOptions = $derived.by(() => {
		const current = device?.noVideo.auto_off_after_secs ?? null;
		if (AUTO_OFF.some((o) => o.value === current)) return AUTO_OFF;
		return [
			...AUTO_OFF,
			{
				value: current,
				label: (current ?? 0) < 60 ? `${current} s` : `${Math.round((current ?? 0) / 60)} min`
			}
		];
	});

	let noVideoSaving = $state<string | null>(null);
	let noVideoErrors = $state<Record<string, string>>({});

	const saveNoVideo = async (key: string, patch: Partial<NoVideoConfig>) => {
		if (!device) return;
		noVideoSaving = key;
		noVideoErrors = { ...noVideoErrors, [key]: '' };
		try {
			await deviceStore.patch(device.id, { noVideo: { ...device.noVideo, ...patch } });
		} catch (error) {
			noVideoErrors = {
				...noVideoErrors,
				[key]: error instanceof Error ? error.message : 'Could not save'
			};
		} finally {
			noVideoSaving = null;
		}
	};

	// Built-in effects the device has no source for yet, so they can be picked as
	// the fallback without first tapping their card (which would stop TV sync).
	const newPresetOptions = $derived(
		device ? PRESETS.filter((p) => !findAmbientSource(device, p.key)) : []
	);

	const chooseNoVideoAction = (e: Event) => {
		const value = (e.currentTarget as HTMLSelectElement).value;
		if (value.startsWith('new:') && device) {
			// Create the preset's source and point the fallback at it in one save.
			const { id, sources } = ensureAmbientSource(device, value.slice(4) as AmbientKey);
			noVideoSaving = 'action';
			noVideoErrors = { ...noVideoErrors, action: '' };
			deviceStore
				.patch(device.id, {
					sources,
					noVideo: { ...device.noVideo, action: { kind: 'source', id } }
				})
				.catch((error) => {
					noVideoErrors = {
						...noVideoErrors,
						action: error instanceof Error ? error.message : 'Could not save'
					};
				})
				.finally(() => (noVideoSaving = null));
			return;
		}
		const action: NoVideoAction = value.startsWith('src:')
			? { kind: 'source', id: value.slice(4) }
			: value === 'last'
				? { kind: 'last' }
				: { kind: 'off' };
		void saveNoVideo('action', { action });
	};

	const chooseAutoOff = (e: Event) => {
		const value = (e.currentTarget as HTMLSelectElement).value;
		void saveNoVideo('autoOff', { auto_off_after_secs: value ? Number(value) : null });
	};

	const commitBrightness = async () => {
		draggingBrightness = false;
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

	const compactSelect =
		'focus:ring-primary h-10 w-full cursor-pointer appearance-none truncate rounded-lg bg-slate-800 pr-8 pl-3 text-sm text-white outline-none focus:ring-2 disabled:opacity-50';
</script>

{#snippet iconTile(icon: string, cta = false)}
	<span
		class="flex size-9 shrink-0 items-center justify-center rounded-lg {cta
			? 'bg-primary text-white'
			: 'bg-primary/15 text-blue-300'}"
	>
		<span class="material-symbols-outlined text-[20px]!">{icon}</span>
	</span>
{/snippet}

{#snippet chevronDown()}
	<span
		class="material-symbols-outlined pointer-events-none absolute top-1/2 right-2 -translate-y-1/2 text-[18px]! text-slate-400"
		>expand_more</span
	>
{/snippet}

{#snippet sectionLabel(text: string)}
	<h2 class="px-1 pb-2 text-xs font-semibold tracking-wider text-slate-500 uppercase">{text}</h2>
{/snippet}

<div class="bg-background-dark relative mx-auto flex min-h-screen w-full max-w-md flex-col">
	<!-- Top bar -->
	<header
		class="bg-background-dark/95 sticky top-0 z-50 flex items-center justify-between p-4 pb-2 backdrop-blur"
	>
		<button
			type="button"
			onclick={() => goto('/')}
			class="flex size-11 shrink-0 items-center justify-start text-white hover:opacity-80"
			aria-label="Back"
		>
			<span class="material-symbols-outlined">arrow_back_ios</span>
		</button>
		<div class="flex min-w-0 flex-1 flex-col items-center">
			<h1 class="truncate text-lg leading-tight font-bold text-white">
				{device?.name ?? 'Device'}
			</h1>
			<span class="mt-0.5 flex items-center gap-1.5 text-xs text-slate-400">
				{#if device}
					<span class="size-1.5 rounded-full {device.connected ? 'bg-emerald-400' : 'bg-slate-500'}"
					></span>
					{device.connected ? 'Connected' : 'Disconnected'} · {device.ledCount} LEDs
				{:else}
					{loaded ? 'Not found' : 'Loading…'}
				{/if}
			</span>
		</div>
		<a
			href="/device/{deviceId}/settings"
			class="flex size-11 shrink-0 items-center justify-end text-slate-400 hover:text-white"
			aria-label="Device settings"
			title="Device settings"
		>
			<span class="material-symbols-outlined text-[22px]!">settings</span>
		</a>
	</header>

	{#if device}
		<main class="flex flex-1 flex-col gap-6 px-4 pb-10">
			<!-- Power -->
			<div class="flex justify-center pt-6 pb-2">
				<div class="group relative">
					<div
						class="absolute -inset-4 rounded-full blur-2xl transition-all {device.powered
							? 'bg-primary/25 group-hover:bg-primary/35'
							: 'bg-transparent'}"
					></div>
					<button
						type="button"
						onclick={togglePower}
						disabled={saving}
						aria-label={device.powered ? 'Turn off' : 'Turn on'}
						aria-pressed={device.powered}
						class="relative flex size-32 items-center justify-center rounded-full border-4 transition-all {device.powered
							? 'border-primary bg-slate-900 shadow-[0_0_30px_rgba(19,91,236,0.5)]'
							: 'border-slate-700 bg-slate-900/80'}"
					>
						<span
							class="material-symbols-outlined text-[48px]! {device.powered
								? 'text-primary'
								: 'text-slate-500'}">power_settings_new</span
						>
					</button>
				</div>
			</div>

			<!-- Brightness -->
			<section>
				{@render sectionLabel('Light')}
				<div class="rounded-2xl bg-slate-900/80 px-4 py-3.5">
					<div class="flex items-center gap-3">
						{@render iconTile('light_mode')}
						<span class="flex-1 text-sm font-semibold text-white">Brightness</span>
						<span class="font-mono text-sm text-slate-400">{brightnessPercent}%</span>
					</div>
					<input
						type="range"
						min="0"
						max="100"
						bind:value={brightnessPercent}
						oninput={() => (draggingBrightness = true)}
						onpointerup={commitBrightness}
						onchange={commitBrightness}
						aria-label="Brightness"
						class="accent-primary mt-3 h-2 w-full"
					/>
				</div>
			</section>

			<!-- Sync -->
			<section>
				{@render sectionLabel('Sync mode')}
				<div class="overflow-hidden rounded-2xl bg-slate-900/80">
					{#if syncSources.length > 0}
						<div class="flex items-center gap-3 px-4 py-3.5">
							{@render iconTile('sync')}
							<span class="min-w-0 flex-1">
								<span class="block text-sm font-semibold text-white">Sync with TV content</span>
								<span class="block truncate text-xs text-slate-400">{syncStatus.text}</span>
							</span>
							<span
								class="flex shrink-0 items-center gap-1.5 rounded-full px-2.5 py-1 text-xs font-medium {PILLS[
									syncStatus.pill
								].box}"
							>
								<span class="size-1.5 rounded-full {PILLS[syncStatus.pill].dot}"></span>{PILLS[
									syncStatus.pill
								].label}
							</span>
						</div>
						<div class="flex items-center gap-2 border-t border-white/5 px-4 py-3">
							<div class="relative min-w-0 flex-1">
								<select
									value={activeSync?.id ?? OFF}
									onchange={chooseSync}
									disabled={saving}
									aria-label="TV sync input"
									class="focus:ring-primary h-11 w-full cursor-pointer appearance-none truncate rounded-lg bg-slate-800 pr-10 pl-3 text-sm text-white outline-none focus:ring-2"
								>
									<option value={OFF}>Off</option>
									{#each syncSources as source (source.id)}
										<option value={source.id}>{syncLabel(source)}</option>
									{/each}
									<option value={NEW}>+ New…</option>
								</select>
								<span
									class="material-symbols-outlined pointer-events-none absolute top-1/2 right-3 -translate-y-1/2 text-[20px]! text-slate-400"
									>expand_more</span
								>
							</div>
							<button
								type="button"
								onclick={() =>
									activeSync &&
									goto(`/device/${device.id}/sync/${encodeURIComponent(activeSync.id)}`)}
								disabled={!activeSync}
								class="flex size-11 shrink-0 items-center justify-center rounded-lg bg-slate-800 text-slate-300 transition-colors hover:text-white disabled:cursor-not-allowed disabled:opacity-40"
								aria-label="Manage the selected TV mapping"
								title="Manage the selected TV mapping"
							>
								<span class="material-symbols-outlined text-[20px]!">tune</span>
							</button>
						</div>
					{:else}
						<a
							href="/device/{device.id}/calibrate"
							class="flex items-center gap-3 px-4 py-3.5 transition-colors hover:bg-white/5"
						>
							{@render iconTile('tv', true)}
							<span class="min-w-0 flex-1">
								<span class="block text-sm font-semibold text-white">Calibrate TV screen</span>
								<span class="block truncate text-xs text-slate-400">Required for sync mode</span>
							</span>
							<span class="material-symbols-outlined text-[20px]! text-slate-500"
								>chevron_right</span
							>
						</a>
					{/if}
				</div>
			</section>

			<!-- Animations -->
			<section>
				{@render sectionLabel('Animations')}
				<!-- overflow-x-auto clips vertically too; py-1/-my-1 leaves room for the
				     active card's ring without shifting the layout. -->
				<div class="custom-scrollbar -mx-4 -my-1 flex gap-2 overflow-x-auto px-4 py-1">
					{#each cards as card (card.cardId)}
						{@const active = !!card.source && card.source.id === drawnSourceId}
						<div class="relative w-32 shrink-0">
							<button
								type="button"
								onclick={() => chooseCard(card)}
								disabled={!!pendingCard || uploading}
								aria-pressed={active}
								class="group flex w-full flex-col overflow-hidden rounded-2xl bg-slate-900/80 text-left transition-colors hover:bg-slate-900 disabled:cursor-wait {active
									? 'ring-primary/60 ring-1'
									: ''}"
							>
								<EffectSwatch
									kind={card.key}
									source={card.source}
									class="h-20 w-full rounded-none! opacity-90 transition-opacity group-hover:opacity-100"
								/>
								<span class="min-w-0 px-3 pt-2 pb-2.5">
									<span class="block truncate text-sm font-semibold text-white">{card.label}</span>
									<span
										class="block text-[11px] font-medium {active || pendingCard === card.cardId
											? 'text-blue-300'
											: 'text-slate-500'}"
									>
										{pendingCard === card.cardId ? 'Starting…' : active ? 'Active' : card.kind}
									</span>
								</span>
							</button>
							{#if active && card.source}
								<a
									href="/device/{device.id}/animation/{encodeURIComponent(card.source.id)}"
									class="absolute top-2 right-2 flex size-9 items-center justify-center rounded-lg bg-slate-950/70 text-white backdrop-blur-sm hover:bg-slate-950/90"
									aria-label="Edit {card.label}"
									title="Edit {card.label}"
								>
									<span class="material-symbols-outlined text-[20px]!">tune</span>
								</a>
							{/if}
						</div>
					{/each}
					<button
						type="button"
						onclick={() => fileInput?.click()}
						disabled={uploading}
						class="flex w-32 shrink-0 flex-col overflow-hidden rounded-2xl border border-dashed border-slate-700 text-left transition-colors hover:bg-white/5 disabled:cursor-wait"
					>
						<span class="flex h-20 w-full items-center justify-center rounded-lg text-slate-400">
							<span class="material-symbols-outlined text-[28px]!">upload</span>
						</span>
						<span class="min-w-0 px-3 pt-2 pb-2.5">
							<span class="block truncate text-sm font-semibold text-white">
								{uploading ? 'Uploading…' : 'Upload'}
							</span>
							<span class="block text-[11px] font-medium text-slate-500">PNG animation</span>
						</span>
					</button>
					<input
						bind:this={fileInput}
						type="file"
						accept="image/png"
						class="hidden"
						onchange={onUpload}
						aria-label="Upload a PNG animation"
					/>
				</div>
				{#if animationError}
					<p class="px-1 pt-2 text-xs font-medium text-red-400">{animationError}</p>
				{/if}
			</section>

			<!-- What the strip does while its capture has no picture -->
			<section>
				{@render sectionLabel('When there’s no video')}
				<div class="overflow-hidden rounded-2xl bg-slate-900/80">
					<SettingRow
						icon="auto_awesome"
						label="Show"
						for="no-video-action"
						detail={device.noVideo.action.kind === 'last'
							? lastAmbient
								? sourceLabel(lastAmbient)
								: 'None yet'
							: undefined}
						error={noVideoErrors.action}
					>
						<div class="relative w-36">
							<select
								id="no-video-action"
								value={actionValue(device.noVideo.action)}
								onchange={chooseNoVideoAction}
								disabled={noVideoSaving === 'action'}
								class={compactSelect}
							>
								<option value="off">Off</option>
								<option value="last">Last animation</option>
								{#each noVideoOptions as option (option.id)}
									<option value="src:{option.id}">{option.label}</option>
								{/each}
								{#each newPresetOptions as preset (preset.key)}
									<option value="new:{preset.key}">{preset.label}</option>
								{/each}
							</select>
							{@render chevronDown()}
						</div>
					</SettingRow>
					<SettingRow
						icon="schedule"
						label="Auto-off"
						for="no-video-auto-off"
						error={noVideoErrors.autoOff}
						divider
					>
						<div class="relative w-36">
							<select
								id="no-video-auto-off"
								value={device.noVideo.auto_off_after_secs ?? ''}
								onchange={chooseAutoOff}
								disabled={noVideoSaving === 'autoOff'}
								class={compactSelect}
							>
								{#each autoOffOptions as option (option.value)}
									<option value={option.value ?? ''}>{option.label}</option>
								{/each}
							</select>
							{@render chevronDown()}
						</div>
					</SettingRow>
				</div>
			</section>
		</main>
	{:else if loaded}
		<p class="px-6 py-12 text-center text-slate-500">This device was not found on the server.</p>
	{/if}
</div>

<style>
	.custom-scrollbar::-webkit-scrollbar {
		display: none;
	}
	.custom-scrollbar {
		-ms-overflow-style: none;
		scrollbar-width: none;
	}
</style>
