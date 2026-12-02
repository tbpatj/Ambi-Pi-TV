<script lang="ts">
	/**
	 * No-signal detection for one video input: how the server decides there's
	 * no video (so strips can fall back), plus learning the capture card's own
	 * "no signal" screens. Used by the input page and the TV mapping menu.
	 */
	import { SIGNAL_REASONS } from '$lib/calibration/status';
	import { rgbCss } from '$lib/animation/sources';
	import {
		ApiError,
		deleteNoSignalScreen,
		learnNoSignalScreen,
		requestCaptureWatch,
		patchCaptureDetection
	} from '$lib/api';
	import Button from '$lib/components/input/Button.svelte';
	import Switch from '$lib/components/input/Switch.svelte';
	import SettingRow from '$lib/components/layout/SettingRow.svelte';
	import type { CaptureView, SignalDetection, SignalStatus } from '$lib/types/ledDevice';
	import { onDestroy, onMount } from 'svelte';

	let { captureId }: { captureId: string } = $props();

	let view = $state<CaptureView | null>(null);
	let loadError = $state('');
	/** Local copy the controls edit; saved whole with PATCH. */
	let detection = $state<SignalDetection | null>(null);

	function applyView(next: CaptureView) {
		view = next;
		loadError = '';
		if (!detection && next.detection) detection = structuredClone(next.detection);
	}

	// Detection needs live frames, so this panel keeps the input running
	// (watching it) while open. Each renewal also returns the latest status.
	async function fetchCapture() {
		if (!captureId) return;
		try {
			applyView(await requestCaptureWatch(captureId));
		} catch (error) {
			if (!view) loadError = error instanceof Error ? error.message : 'Could not load the input';
		}
	}

	const POLL_MS = 2000;
	let timer: ReturnType<typeof setInterval> | undefined;
	onMount(() => {
		const tick = () => {
			if (!document.hidden) void fetchCapture();
		};
		timer = setInterval(tick, POLL_MS);
		document.addEventListener('visibilitychange', tick);
		return () => document.removeEventListener('visibilitychange', tick);
	});
	onDestroy(() => clearInterval(timer));

	// First load as soon as the mapping (and so its input) is known.
	$effect(() => {
		if (captureId && !view) void fetchCapture();
	});

	// ── Status ────────────────────────────────────────────────────────────────
	const REASONS = SIGNAL_REASONS;
	const seconds = (ms: number) =>
		ms < 60_000 ? `${Math.round(ms / 1000)} s` : `${Math.round(ms / 60_000)} min`;
	const signal = $derived<SignalStatus | undefined>(view?.signal);
	const statusText = $derived.by(() => {
		if (view && !view.live) return 'Waiting for the camera…';
		if (!signal) return 'Checking…';
		if (signal.state === 'live') return `Video for ${seconds(signal.since_ms)}`;
		const reason = signal.reason ? (REASONS[signal.reason] ?? signal.reason) : 'No signal';
		return `${reason} · ${seconds(signal.since_ms)}`;
	});
	const hasVideo = $derived(signal?.state === 'live');

	// ── Saving ────────────────────────────────────────────────────────────────
	let saveError = $state('');
	let saveTimer: ReturnType<typeof setTimeout> | undefined;

	async function saveNow() {
		clearTimeout(saveTimer);
		saveTimer = undefined;
		if (!captureId || !detection) return;
		saveError = '';
		try {
			await patchCaptureDetection(captureId, $state.snapshot(detection) as SignalDetection);
		} catch (error) {
			saveError = error instanceof Error ? error.message : 'Could not save';
		}
	}
	onDestroy(() => {
		if (saveTimer) void saveNow();
	});

	function update(patch: Partial<SignalDetection>, debounce = false) {
		if (!detection) return;
		Object.assign(detection, patch);
		if (debounce) {
			clearTimeout(saveTimer);
			saveTimer = setTimeout(() => void saveNow(), 250);
		} else {
			void saveNow();
		}
	}

	const FROZEN = [
		{ value: null, label: 'Off' },
		{ value: 60, label: '1 min' },
		{ value: 300, label: '5 min' },
		{ value: 900, label: '15 min' }
	];
	const frozenOptions = $derived.by(() => {
		const current = detection?.frozen_after_secs ?? null;
		if (FROZEN.some((o) => o.value === current)) return FROZEN;
		return [...FROZEN, { value: current, label: seconds((current ?? 0) * 1000) }];
	});
	const BLACK_DELAY = [
		{ value: 5000, label: '5 s' },
		{ value: 10000, label: '10 s' },
		{ value: 30000, label: '30 s' }
	];
	const blackOptions = $derived.by(() => {
		const current = detection?.black_after_ms;
		if (current === undefined || BLACK_DELAY.some((o) => o.value === current)) return BLACK_DELAY;
		return [...BLACK_DELAY, { value: current, label: seconds(current) }];
	});

	let advancedOpen = $state(false);

	// ── Learned screens ───────────────────────────────────────────────────────
	const MAX_SCREENS = 16;
	let learning = $state(false);
	let learnError = $state('');

	const learn = async () => {
		if (!captureId) return;
		learning = true;
		learnError = '';
		try {
			const next = await learnNoSignalScreen(captureId);
			view = next;
			if (detection && next.detection) {
				detection.no_signal_fingerprints = next.detection.no_signal_fingerprints;
			}
		} catch (error) {
			learnError = learnErrorMessage(error);
		} finally {
			learning = false;
		}
	};

	function learnErrorMessage(error: unknown): string {
		if (error instanceof ApiError) {
			if (error.status === 404) return 'This video input no longer exists.';
			if (error.status === 409) {
				return /already has/i.test(error.message)
					? `You already have ${MAX_SCREENS} learned screens. Delete one first.`
					: 'The video input isn’t running. Check the capture card is plugged in, then try again.';
			}
			if (error.status >= 500) {
				return 'No picture came through. Check the capture card, then try again.';
			}
			return error.message;
		}
		return 'Couldn’t reach the server.';
	}

	let confirmingScreen = $state<number | null>(null);
	let screenError = $state('');
	const removeScreen = async (index: number) => {
		if (confirmingScreen !== index) {
			confirmingScreen = index;
			return;
		}
		confirmingScreen = null;
		screenError = '';
		try {
			const next = await deleteNoSignalScreen(captureId, index);
			view = next;
			if (detection && next.detection) {
				detection.no_signal_fingerprints = next.detection.no_signal_fingerprints;
			}
		} catch (error) {
			screenError = error instanceof Error ? error.message : 'Could not delete';
		}
	};

	const strip = (colors: [number, number, number][]) =>
		colors.length ? `linear-gradient(90deg, ${colors.map(rgbCss).join(', ')})` : 'transparent';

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

{#if !detection}
	<p class="px-6 py-12 text-center {loadError ? 'text-red-400' : 'text-slate-500'}">
		{loadError || (view ? 'This server doesn’t support no-signal detection.' : 'Loading…')}
	</p>
{:else}
	<main class="flex flex-1 flex-col gap-6 px-4 pt-2 pb-8">
		<div class="flex items-center justify-between gap-3 px-1">
			<div class="min-w-0">
				<h1 class="truncate text-xl font-bold text-white">{captureId}</h1>
				<p class="truncate text-xs text-slate-400">{statusText}</p>
			</div>
			<span
				class="flex shrink-0 items-center gap-1.5 rounded-full px-2.5 py-1 text-xs font-medium {hasVideo
					? 'bg-emerald-500/10 text-emerald-300'
					: signal
						? 'bg-amber-500/10 text-amber-300'
						: 'bg-slate-800 text-slate-400'}"
			>
				<span
					class="size-1.5 rounded-full {hasVideo
						? 'bg-emerald-400'
						: signal
							? 'bg-amber-400'
							: 'bg-slate-500'}"
				></span>
				{hasVideo ? 'Video' : signal ? 'No signal' : 'Unknown'}
			</span>
		</div>

		<section>
			{@render sectionLabel('Treat as no video')}
			<div class="overflow-hidden rounded-2xl bg-slate-900/80">
				<SettingRow icon="view_week" label="Colour bars" detail="Test-pattern screens">
					<Switch
						label="Colour bars"
						checked={detection.builtin_color_bars}
						onchange={(v) => update({ builtin_color_bars: v })}
					/>
				</SettingRow>
				<SettingRow icon="dark_mode" label="Black screen" detail="Nothing on screen" divider>
					<Switch
						label="Black screen"
						checked={detection.detect_black}
						onchange={(v) => update({ detect_black: v })}
					/>
				</SettingRow>
				{#if detection.black_after_ms !== undefined}
					<SettingRow icon="timer" label="Black for" for="black-after" divider>
						<div class="relative w-28">
							<select
								id="black-after"
								value={detection.black_after_ms}
								disabled={!detection.detect_black}
								onchange={(e) =>
									update({
										black_after_ms: Number((e.currentTarget as HTMLSelectElement).value)
									})}
								class={select}
							>
								{#each blackOptions as option (option.value)}
									<option value={option.value}>{option.label}</option>
								{/each}
							</select>
							{@render chevronDown()}
						</div>
					</SettingRow>
				{/if}
				<SettingRow
					icon="pause_circle"
					label="Frozen picture"
					detail="Same frame for a while"
					for="frozen-after"
					divider
				>
					<div class="relative w-28">
						<select
							id="frozen-after"
							value={detection.frozen_after_secs ?? ''}
							onchange={(e) => {
								const v = (e.currentTarget as HTMLSelectElement).value;
								update({ frozen_after_secs: v ? Number(v) : null });
							}}
							class={select}
						>
							{#each frozenOptions as option (option.value)}
								<option value={option.value ?? ''}>{option.label}</option>
							{/each}
						</select>
						{@render chevronDown()}
					</div>
				</SettingRow>
				<button
					type="button"
					onclick={() => (advancedOpen = !advancedOpen)}
					aria-expanded={advancedOpen}
					class="flex w-full items-center gap-1.5 border-t border-white/5 px-4 py-3 text-left text-xs font-semibold text-slate-400 hover:text-white"
				>
					<span
						class="material-symbols-outlined text-[16px]! leading-none transition-transform {advancedOpen
							? 'rotate-180'
							: ''}">expand_more</span
					>
					Advanced
				</button>
				{#if advancedOpen}
					<SettingRow icon="tune" label="Match tolerance" detail="Looser matches more screens">
						<span class="font-mono text-sm text-slate-400">{detection.match_tolerance}</span>
					</SettingRow>
					<div class="px-4 pb-3.5">
						<input
							type="range"
							min="0"
							max="64"
							step="1"
							value={detection.match_tolerance}
							oninput={(e) =>
								update(
									{ match_tolerance: Number((e.currentTarget as HTMLInputElement).value) },
									true
								)}
							aria-label="Match tolerance"
							class="accent-primary h-2 w-full"
						/>
					</div>
				{/if}
			</div>
			{#if saveError}
				<p class="px-1 pt-2 text-xs font-medium text-red-400">{saveError}</p>
			{/if}
		</section>

		<section>
			{@render sectionLabel('Learned screens')}
			{#if detection.no_signal_fingerprints.length === 0}
				<div class="rounded-2xl border border-dashed border-slate-700 p-5 text-center">
					<span class="material-symbols-outlined text-[24px]! text-slate-500"
						>signal_disconnected</span
					>
					<p class="pt-1 text-sm text-slate-400">
						Teach it your capture card’s own “no signal” screen.
					</p>
				</div>
			{:else}
				<div class="overflow-hidden rounded-2xl bg-slate-900/80">
					{#each detection.no_signal_fingerprints as screen, i (i)}
						<div class="flex items-center gap-3 px-4 py-3 {i > 0 ? 'border-t border-white/5' : ''}">
							<span
								class="h-9 w-12 shrink-0 rounded-lg ring-1 ring-white/10"
								style="background: {strip(screen.top)}"
								aria-hidden="true"
							></span>
							<span class="min-w-0 flex-1 truncate text-sm font-semibold text-white"
								>{screen.name}</span
							>
							<button
								type="button"
								onclick={() => removeScreen(i)}
								class="flex h-9 shrink-0 items-center justify-center rounded-lg px-2.5 text-xs font-semibold transition-colors {confirmingScreen ===
								i
									? 'bg-red-600 text-white'
									: 'bg-red-500/10 text-red-400 hover:bg-red-500/20'}"
								aria-label="Delete {screen.name}"
								title="Delete {screen.name}"
							>
								{#if confirmingScreen === i}
									Delete?
								{:else}
									<span class="material-symbols-outlined text-[18px]!">delete</span>
								{/if}
							</button>
						</div>
					{/each}
				</div>
			{/if}
			{#if screenError}
				<p class="px-1 pt-2 text-xs font-medium text-red-400">{screenError}</p>
			{/if}
		</section>

		<div class="mt-auto space-y-3 pt-2">
			<p class="px-1 text-xs text-slate-500">
				Switch the TV input off so the card shows its no-signal screen, then tap.
			</p>
			{#if learnError}
				<p class="px-1 text-sm text-red-400">{learnError}</p>
			{/if}
			<Button
				icon="add_a_photo"
				loading={learning}
				disabled={detection.no_signal_fingerprints.length >= MAX_SCREENS}
				onclick={learn}
			>
				{learning ? 'Capturing…' : 'Capture no-signal screen'}
			</Button>
		</div>
	</main>
{/if}
