<script lang="ts">
	/**
	 * Edit one ambient source (built-in effect, PNG animation or static glow).
	 * Every change saves on its own; sliders and colour pickers are debounced.
	 */
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import {
		BLACK,
		colorsPatch,
		deleteAmbientSource,
		effectColors,
		effectOf,
		isAmbient,
		MAX_COLORS,
		minColors,
		saveSource,
		selectSourceById,
		sourceLabel,
		WHITE,
		type AmbientKey
	} from '$lib/animation/sources';
	import { deleteAnimationAsset, listAnimationAssets } from '$lib/api';
	import ColorInput from '$lib/components/input/ColorInput.svelte';
	import Switch from '$lib/components/input/Switch.svelte';
	import BreadCrumb from '$lib/components/layout/BreadCrumb.svelte';
	import SettingRow from '$lib/components/layout/SettingRow.svelte';
	import EffectSwatch from '$lib/components/pages/animation/EffectSwatch.svelte';
	import { deviceStore } from '$lib/stores/deviceStore';
	import type { AnimationAsset, AnimationEffect, RGB, SourceConfig } from '$lib/types/ledDevice';
	import { onDestroy, onMount } from 'svelte';

	const deviceId = $derived(page.params.id ?? '');
	const sourceId = $derived(page.params.sourceId ?? '');
	const device = $derived($deviceStore.ledDevices[deviceId]);
	const source = $derived(device?.sources.find((s) => s.id === sourceId && isAmbient(s)));
	let loaded = $state(false);
	let assets = $state<AnimationAsset[]>([]);

	onMount(() => {
		void deviceStore
			.refresh()
			.catch(() => {})
			.finally(() => (loaded = true));
		void loadAssets();
	});

	async function loadAssets() {
		try {
			assets = await listAnimationAssets();
		} catch {
			// Only the image picker needs this.
		}
	}

	// Local copy that the controls edit. Seeded once per source so store
	// refreshes after each save don't fight the user's dragging.
	let draft = $state<SourceConfig | null>(null);
	$effect(() => {
		if (source && draft?.id !== source.id) {
			draft = structuredClone($state.snapshot(source) as SourceConfig);
		}
	});

	const fx = $derived(draft?.type === 'animation' ? effectOf(draft) : null);
	const kind = $derived<AmbientKey | 'image'>(
		draft?.type === 'solid' ? 'solid' : (fx?.kind ?? 'rainbow')
	);
	const title = $derived(draft ? sourceLabel(draft) : 'Animation');

	// The source the strip is drawing now, else the followed selection.
	const active = $derived(
		!!device &&
			(device.playback
				? device.playback.sourceId === sourceId
				: device.controlMode === 'follow' && device.selectedSource === sourceId)
	);

	// ── Saving ────────────────────────────────────────────────────────────────
	let saveError = $state('');
	let saveTimer: ReturnType<typeof setTimeout> | undefined;

	async function saveNow() {
		clearTimeout(saveTimer);
		saveTimer = undefined;
		if (!device || !draft) return;
		saveError = '';
		try {
			await saveSource(device, $state.snapshot(draft) as SourceConfig);
		} catch (error) {
			saveError = error instanceof Error ? error.message : 'Could not save';
		}
	}

	function scheduleSave(delayMs = 250) {
		clearTimeout(saveTimer);
		saveTimer = setTimeout(() => void saveNow(), delayMs);
	}

	// Don't lose a pending debounced change when leaving the page.
	onDestroy(() => {
		if (saveTimer) void saveNow();
	});

	function updateEffect(patch: Record<string, unknown>, immediate = false) {
		if (!draft || !fx) return;
		draft.effect = { ...fx, ...patch } as AnimationEffect;
		if (immediate) void saveNow();
		else scheduleSave();
	}

	function setSpeed(value: number) {
		if (!draft) return;
		draft.speed = value;
		scheduleSave();
	}

	function setSolidColor(color: RGB) {
		if (!draft) return;
		draft.color = color;
		scheduleSave();
	}

	// Colour list (gradient stops, palettes, breathe/pulse colours)
	const fxColors = $derived(fx ? effectColors(fx) : null);
	const setColors = (colors: RGB[], immediate = false) => {
		if (fx) updateEffect(colorsPatch(fx, colors), immediate);
	};
	const setStop = (i: number, color: RGB) =>
		setColors((fxColors ?? []).map((c, j) => (j === i ? color : c)));
	const removeStop = (i: number) =>
		setColors(
			(fxColors ?? []).filter((_, j) => j !== i),
			true
		);
	const addStop = () => {
		const list = fxColors ?? [];
		setColors([...list, list[list.length - 1] ?? WHITE], true);
	};
	const colorsHint = $derived(
		fx?.kind === 'breathe'
			? 'With more than one colour, each breath uses the next.'
			: fx?.kind === 'pulse'
				? 'With more than one colour, each pulse uses the next.'
				: fx?.kind === 'twinkle'
					? 'Each twinkle picks one of these.'
					: fx?.kind === 'chase'
						? 'Lights take these colours in turn.'
						: fx?.kind === 'flow' || fx?.kind === 'fade'
							? 'Blended in order, looping back to the first.'
							: ''
	);

	// ── Show on strip ─────────────────────────────────────────────────────────
	let showing = $state(false);
	const showNow = async () => {
		if (!device || !draft) return;
		showing = true;
		saveError = '';
		try {
			await saveNow();
			await selectSourceById(device, sourceId);
		} catch (error) {
			saveError = error instanceof Error ? error.message : 'Could not show this animation';
		} finally {
			showing = false;
		}
	};

	// ── Image files ───────────────────────────────────────────────────────────
	const assetInUse = (name: string) =>
		Object.values($deviceStore.ledDevices).some((d) =>
			d.sources.some(
				(s) =>
					s.type === 'animation' &&
					effectOf(s).kind === 'image' &&
					(effectOf(s) as { asset?: string }).asset === name
			)
		);
	let confirmingAsset = $state<string | null>(null);
	let assetError = $state('');
	const onDeleteAsset = async (name: string) => {
		if (confirmingAsset !== name) {
			confirmingAsset = name;
			return;
		}
		assetError = '';
		try {
			await deleteAnimationAsset(name);
			await loadAssets();
		} catch (error) {
			assetError = error instanceof Error ? error.message : 'Could not delete the image';
		} finally {
			confirmingAsset = null;
		}
	};

	// ── Delete ────────────────────────────────────────────────────────────────
	let confirmingDelete = $state(false);
	let deleting = $state(false);
	let deleteError = $state('');

	const onDelete = async () => {
		if (!device) return;
		if (!confirmingDelete) {
			confirmingDelete = true;
			return;
		}
		clearTimeout(saveTimer);
		saveTimer = undefined;
		deleting = true;
		deleteError = '';
		try {
			await deleteAmbientSource(device, sourceId);
			goto(`/device/${deviceId}`);
		} catch (error) {
			deleteError = error instanceof Error ? error.message : 'Could not delete';
			deleting = false;
		}
	};

	const percent = (v: number) => `${Math.round((v / 255) * 100)}%`;
	const select =
		'focus:ring-primary h-10 w-full cursor-pointer appearance-none truncate rounded-lg bg-slate-800 pr-8 pl-3 text-sm text-white outline-none focus:ring-2 disabled:opacity-50';
</script>

{#snippet sectionLabel(text: string)}
	<h2 class="px-1 pb-2 text-xs font-semibold tracking-wider text-slate-500 uppercase">{text}</h2>
{/snippet}

{#snippet slider(
	icon: string,
	label: string,
	detail: string,
	valueText: string,
	min: number,
	max: number,
	step: number,
	value: number,
	oninput: (v: number) => void,
	divider = false
)}
	<div class={divider ? 'border-t border-white/5' : ''}>
		<SettingRow {icon} {label} {detail}>
			<span class="font-mono text-sm text-slate-400">{valueText}</span>
		</SettingRow>
		<div class="px-4 pb-3.5">
			<input
				type="range"
				{min}
				{max}
				{step}
				{value}
				oninput={(e) => oninput(Number((e.currentTarget as HTMLInputElement).value))}
				aria-label={label}
				class="accent-primary h-2 w-full"
			/>
		</div>
	</div>
{/snippet}

{#snippet toggle(
	icon: string,
	label: string,
	detail: string,
	checked: boolean,
	onchange: (v: boolean) => void
)}
	<SettingRow {icon} {label} {detail} divider>
		<Switch {label} {checked} {onchange} />
	</SettingRow>
{/snippet}

{#snippet background(value: RGB | undefined)}
	<SettingRow
		icon="format_color_fill"
		label="Background"
		detail="Colour between lights"
		for="fx-bg"
		divider
	>
		<ColorInput
			id="fx-bg"
			label="Background"
			value={value ?? BLACK}
			onchange={(c) => updateEffect({ background: c })}
		/>
	</SettingRow>
{/snippet}

<div class="bg-background-dark relative mx-auto flex min-h-screen w-full max-w-md flex-col">
	<BreadCrumb onBack={() => goto(`/device/${deviceId}`)} {title} />

	{#if !draft}
		<p class="px-6 py-12 text-center text-slate-500">
			{loaded ? 'This animation no longer exists.' : 'Loading…'}
		</p>
	{:else}
		<main class="flex flex-1 flex-col gap-6 px-4 pt-2 pb-8">
			<!-- Preview -->
			<div class="rounded-2xl bg-slate-900/80 p-3">
				<EffectSwatch {kind} source={draft} class="h-24 w-full" />
				<div class="flex items-center gap-3 pt-3">
					<span
						class="flex shrink-0 items-center gap-1.5 rounded-full px-2.5 py-1 text-xs font-medium {active
							? 'bg-emerald-500/10 text-emerald-300'
							: 'bg-slate-800 text-slate-400'}"
					>
						<span class="size-1.5 rounded-full {active ? 'bg-emerald-400' : 'bg-slate-500'}"></span>
						{active ? 'On the strip' : 'Not showing'}
					</span>
					<span class="flex-1"></span>
					{#if !active}
						<button
							type="button"
							onclick={showNow}
							disabled={showing}
							class="flex h-9 items-center gap-1.5 rounded-lg bg-slate-800 px-3 text-sm font-semibold text-white hover:bg-slate-700 disabled:opacity-60"
						>
							<span class="material-symbols-outlined text-[18px]! leading-none">play_arrow</span>
							{showing ? 'Starting…' : 'Show now'}
						</button>
					{/if}
				</div>
				{#if saveError}
					<p class="pt-2 text-sm text-red-400">{saveError}</p>
				{/if}
			</div>

			{#if draft.type === 'solid'}
				<section>
					{@render sectionLabel('Look')}
					<div class="overflow-hidden rounded-2xl bg-slate-900/80">
						<SettingRow icon="palette" label="Colour" for="solid-color">
							<ColorInput
								id="solid-color"
								label="Colour"
								value={draft.color ?? WHITE}
								onchange={setSolidColor}
							/>
						</SettingRow>
					</div>
				</section>
			{:else if fx}
				<section>
					{@render sectionLabel('Playback')}
					<div class="overflow-hidden rounded-2xl bg-slate-900/80">
						{@render slider(
							'speed',
							'Speed',
							'1× is normal',
							(draft.speed ?? 1) === 0 ? 'Paused' : `${(draft.speed ?? 1).toFixed(1)}×`,
							0,
							5,
							0.1,
							draft.speed ?? 1,
							setSpeed
						)}
					</div>
				</section>

				{#if fxColors}
					<section>
						{@render sectionLabel('Colours')}
						<div class="overflow-hidden rounded-2xl bg-slate-900/80">
							{#each fxColors as stop, i (i)}
								<SettingRow icon="palette" label="Colour {i + 1}" for="stop-{i}" divider={i > 0}>
									<div class="flex items-center gap-2">
										<ColorInput
											id="stop-{i}"
											label="Colour {i + 1}"
											value={stop}
											onchange={(c) => setStop(i, c)}
										/>
										<button
											type="button"
											onclick={() => removeStop(i)}
											disabled={fxColors.length <= minColors(fx.kind)}
											class="flex size-10 items-center justify-center rounded-lg bg-slate-800 text-slate-300 hover:text-white disabled:opacity-40"
											aria-label="Remove colour {i + 1}"
											title="Remove colour {i + 1}"
										>
											<span class="material-symbols-outlined text-[20px]!">remove</span>
										</button>
									</div>
								</SettingRow>
							{/each}
							{#if fxColors.length < MAX_COLORS}
								<button
									type="button"
									onclick={addStop}
									class="flex w-full items-center gap-3 border-t border-white/5 px-4 py-3.5 text-left transition-colors hover:bg-white/5"
								>
									<span
										class="bg-primary/15 flex size-9 shrink-0 items-center justify-center rounded-lg text-blue-300"
									>
										<span class="material-symbols-outlined text-[20px]!">add</span>
									</span>
									<span class="text-sm font-semibold text-white">Add colour</span>
								</button>
							{/if}
						</div>
						{#if colorsHint}
							<p class="px-1 pt-2 text-xs text-slate-500">{colorsHint}</p>
						{/if}
					</section>
				{/if}

				{#if fx.kind !== 'pulse'}
					<section>
						{@render sectionLabel('Look')}
						<div class="overflow-hidden rounded-2xl bg-slate-900/80">
							{#if fx.kind === 'rainbow'}
								{@render slider(
									'width',
									'Spread',
									'Rainbows along the strip',
									(fx.spread ?? 1).toFixed(1),
									0.1,
									5,
									0.1,
									fx.spread ?? 1,
									(v) => updateEffect({ spread: v })
								)}
								{@render slider(
									'invert_colors',
									'Saturation',
									'Lower is more pastel',
									percent(fx.saturation ?? 255),
									0,
									255,
									1,
									fx.saturation ?? 255,
									(v) => updateEffect({ saturation: v }),
									true
								)}
								{@render toggle('swap_horiz', 'Reverse', 'Flow the other way', !!fx.reverse, (v) =>
									updateEffect({ reverse: v }, true)
								)}
							{:else if fx.kind === 'breathe'}
								{@render slider(
									'brightness_low',
									'Min brightness',
									'Darkest point of a breath',
									percent(fx.min ?? 0),
									0,
									255,
									1,
									fx.min ?? 0,
									(v) => updateEffect({ min: v })
								)}
							{:else if fx.kind === 'gradient'}
								{@render slider(
									'width',
									'Repeat',
									'Times along the strip',
									`${(fx.spread ?? 1).toFixed(1)}×`,
									0.5,
									5,
									0.1,
									fx.spread ?? 1,
									(v) => updateEffect({ spread: v })
								)}
								{@render toggle('moving', 'Scroll', 'Move along the strip', !!fx.scroll, (v) =>
									updateEffect({ scroll: v }, true)
								)}
								{@render toggle('swap_horiz', 'Reverse', 'Flip the direction', !!fx.reverse, (v) =>
									updateEffect({ reverse: v }, true)
								)}
							{:else if fx.kind === 'fade'}
								{@render slider(
									'pause',
									'Hold',
									'Time on each colour before fading',
									percent(fx.hold ?? 64),
									0,
									242,
									1,
									fx.hold ?? 64,
									(v) => updateEffect({ hold: v })
								)}
							{:else if fx.kind === 'twinkle'}
								{@render slider(
									'auto_awesome',
									'Density',
									'How many LEDs twinkle at once',
									percent(fx.density ?? 128),
									5,
									255,
									1,
									fx.density ?? 128,
									(v) => updateEffect({ density: v })
								)}
								{@render background(fx.background)}
							{:else if fx.kind === 'comet'}
								<SettingRow icon="palette" label="Colour" for="fx-color">
									<ColorInput
										id="fx-color"
										label="Colour"
										value={fx.color ?? WHITE}
										onchange={(c) => updateEffect({ color: c })}
									/>
								</SettingRow>
								{@render slider(
									'straighten',
									'Tail',
									'Length, as a share of the strip',
									`${Math.round((fx.tail ?? 0.3) * 100)}%`,
									0.05,
									1,
									0.01,
									fx.tail ?? 0.3,
									(v) => updateEffect({ tail: v }),
									true
								)}
								{@render toggle(
									'sync_alt',
									'Bounce',
									'Sweep back and forth, else loop',
									fx.bounce ?? true,
									(v) => updateEffect({ bounce: v }, true)
								)}
								{@render background(fx.background)}
							{:else if fx.kind === 'chase'}
								{@render slider(
									'space_bar',
									'Spacing',
									'LEDs from one light to the next',
									String(fx.spacing ?? 4),
									2,
									20,
									1,
									fx.spacing ?? 4,
									(v) => updateEffect({ spacing: v, size: Math.min(fx.size ?? 1, v - 1) })
								)}
								{@render slider(
									'width',
									'Size',
									'LEDs in each light',
									String(fx.size ?? 1),
									1,
									Math.max(1, (fx.spacing ?? 4) - 1),
									1,
									fx.size ?? 1,
									(v) => updateEffect({ size: v }),
									true
								)}
								{@render background(fx.background)}
							{:else if fx.kind === 'flow'}
								{@render slider(
									'zoom_out_map',
									'Scale',
									'Blobs along the strip',
									(fx.scale ?? 2).toFixed(1),
									0.5,
									8,
									0.1,
									fx.scale ?? 2,
									(v) => updateEffect({ scale: v })
								)}
							{:else if fx.kind === 'image'}
								<SettingRow icon="animated_images" label="Image" for="fx-asset">
									<div class="relative w-36">
										<select
											id="fx-asset"
											value={fx.asset ?? ''}
											onchange={(e) =>
												updateEffect({ asset: (e.currentTarget as HTMLSelectElement).value }, true)}
											class={select}
										>
											{#if !assets.some((a) => a.name === fx.asset)}
												<option value={fx.asset ?? ''}>{fx.asset || '—'} (missing)</option>
											{/if}
											{#each assets as asset (asset.name)}
												<option value={asset.name}>{asset.name}</option>
											{/each}
										</select>
										<span
											class="material-symbols-outlined pointer-events-none absolute top-1/2 right-2 -translate-y-1/2 text-[18px]! text-slate-400"
											>expand_more</span
										>
									</div>
								</SettingRow>
								<SettingRow icon="blur_on" label="Smooth" detail="Blend between pixels" divider>
									<Switch
										label="Smooth"
										checked={fx.interpolate ?? true}
										onchange={(v) => updateEffect({ interpolate: v }, true)}
									/>
								</SettingRow>
							{/if}
						</div>
					</section>
				{/if}

				{#if fx.kind === 'image' && assets.length > 0}
					<section>
						{@render sectionLabel('Image files')}
						<div class="overflow-hidden rounded-2xl bg-slate-900/80">
							{#each assets as asset, i (asset.name)}
								{@const inUse = assetInUse(asset.name)}
								<SettingRow
									icon="image"
									label={asset.name}
									detail="{asset.width}×{asset.height}{inUse ? ' · in use' : ''}"
									divider={i > 0}
								>
									{#if !inUse}
										<button
											type="button"
											onclick={() => onDeleteAsset(asset.name)}
											class="flex h-9 items-center justify-center rounded-lg px-2.5 text-xs font-semibold transition-colors {confirmingAsset ===
											asset.name
												? 'bg-red-600 text-white'
												: 'bg-red-500/10 text-red-400 hover:bg-red-500/20'}"
											aria-label="Delete image {asset.name}"
											title="Delete image {asset.name}"
										>
											{#if confirmingAsset === asset.name}
												Delete?
											{:else}
												<span class="material-symbols-outlined text-[18px]!">delete</span>
											{/if}
										</button>
									{/if}
								</SettingRow>
							{/each}
						</div>
						{#if assetError}
							<p class="px-1 pt-2 text-xs font-medium text-red-400">{assetError}</p>
						{/if}
					</section>
				{/if}
			{/if}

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
						Tap again to delete
					{:else}
						Delete {draft.type === 'solid' ? 'static glow' : 'animation'}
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
