<script lang="ts">
	import { getCaptureSamples, setControlModeOnUnload, setPixels } from '$lib/api';
	import { refreshSoon } from '$lib/animation/sources';
	import { watchCapture } from '$lib/capture/watch';
	import { deviceStore } from '$lib/stores/deviceStore';
	import { STATUS_STYLES, captureStatus } from '$lib/calibration/status';
	import Button from '$lib/components/input/Button.svelte';
	import {
		EDGE_LABELS,
		ZONE_PRESETS,
		createSegmentInGap,
		createWholeEdgeSegment,
		previewPixels,
		splitEdge,
		type Segment
	} from '$lib/calibration/mapping';
	import type { CaptureSamples, CaptureView, LEDDevice, ScreenEdge } from '$lib/types/ledDevice';
	import { onDestroy, onMount } from 'svelte';
	import SegmentCard from './SegmentCard.svelte';
	import StripAllocationBar from './StripAllocationBar.svelte';
	import TvEdgeDiagram from './TvEdgeDiagram.svelte';

	interface Props {
		device: LEDDevice;
		capture: CaptureView;
		segments: Segment[];
		onContinue: () => void;
		/** Bottom button; the wizard reviews next, the mapping menu saves directly. */
		continueLabel?: string;
		continueIcon?: string;
		busy?: boolean;
		error?: string;
	}

	let {
		device,
		capture,
		segments = $bindable(),
		onContinue,
		continueLabel = 'Review mapping',
		continueIcon = 'check_circle',
		busy = false,
		error = ''
	}: Props = $props();

	let selectedEdge = $state<ScreenEdge | null>(null);
	let activeId = $state<string | null>(null);
	let samples = $state<CaptureSamples | null>(null);
	let livePreview = $state(true);
	let previewError = $state('');

	const ledCount = $derived(device.ledCount);
	// Before the first poll lands, fall back to the capture view we were given.
	const inputStatus = $derived(captureStatus(samples ?? capture));
	const edgeSegments = $derived(
		selectedEdge
			? segments.filter((s) => s.edge === selectedEdge).sort((a, b) => a.edgeStart - b.edgeStart)
			: []
	);

	// --- Live processed colours for the TV diagram -------------------------
	let pollTimer: ReturnType<typeof setInterval> | null = null;
	const pollSamples = async () => {
		try {
			samples = await getCaptureSamples(capture.id);
		} catch {
			// Keep showing the last good frame; the diagram works without it.
		}
	};
	onMount(() => {
		// The input is idle unless something needs it: keep it running while
		// this page shows its live colours.
		const stopWatching = watchCapture(capture.id);
		void pollSamples();
		pollTimer = setInterval(pollSamples, 500);

		// Closing the tab/app or a full reload skips onDestroy; still hand the
		// strip back so it doesn't stay stuck on the preview in manual mode.
		const onPageHide = () => {
			if (touchedStrip) {
				touchedStrip = false;
				setControlModeOnUnload(device.id, 'follow');
			}
		};
		window.addEventListener('pagehide', onPageHide);
		return () => {
			stopWatching();
			window.removeEventListener('pagehide', onPageHide);
		};
	});

	// --- Live preview on the real strip ------------------------------------
	// Uses PUT /pixels, which puts the strip in manual mode. Requests are
	// coalesced: at most one in flight, and the latest state always wins.
	let touchedStrip = false;
	let previewPending = false;
	let previewInFlight: Promise<void> | null = null;
	let destroyed = false;

	const flushPreview = async () => {
		if (previewInFlight) return;
		while (previewPending && livePreview && !destroyed) {
			previewPending = false;
			// Mark before sending: if we leave mid-request, release must still
			// hand the strip back once this write lands.
			touchedStrip = true;
			previewInFlight = setPixels(device.id, previewPixels(ledCount, segments, activeId)).then(
				() => {
					previewError = '';
				},
				(error) => {
					previewError = error instanceof Error ? error.message : 'Could not reach the strip';
				}
			);
			await previewInFlight;
			previewInFlight = null;
			await new Promise((r) => setTimeout(r, 50));
		}
	};

	$effect(() => {
		// Track what the preview depends on.
		void segments;
		void activeId;
		if (!livePreview) return;
		previewPending = true;
		void flushPreview();
	});

	/**
	 * Hand the strip back to its source (follow mode). Waits for any preview
	 * write still in flight, so that write can't land afterwards and leave the
	 * strip stuck in manual mode.
	 */
	const releaseStrip = async () => {
		previewPending = false;
		if (previewInFlight) await previewInFlight;
		if (touchedStrip) {
			touchedStrip = false;
			// Through the store, so screens showing this device update right away.
			await deviceStore.setControlMode(device.id, 'follow').catch(() => {});
			// Playback updates on the server's next tick; fetch once more after it.
			refreshSoon(300);
		}
	};

	const toggleLivePreview = () => {
		livePreview = !livePreview;
		if (!livePreview) void releaseStrip();
	};

	onDestroy(() => {
		destroyed = true;
		if (pollTimer) clearInterval(pollTimer);
		void releaseStrip();
	});

	// --- Editing -------------------------------------------------------------
	const selectEdge = (edge: ScreenEdge) => {
		selectedEdge = edge;
		const existing = segments.filter((s) => s.edge === edge);
		if (existing.length === 0) {
			// Default: the whole edge as one zone, on the next free LEDs.
			const created = createWholeEdgeSegment(edge, ledCount, segments);
			segments = [...segments, created];
			activeId = created.id;
		} else {
			activeId = existing.sort((a, b) => a.edgeStart - b.edgeStart)[0].id;
		}
	};

	const applyPreset = (zones: number) => {
		if (!selectedEdge) return;
		segments = splitEdge(selectedEdge, zones, ledCount, segments);
		activeId = segments.find((s) => s.edge === selectedEdge)?.id ?? null;
	};

	// Zones whose "part of the edge" controls are expanded. Collapsed by default
	// (presets handle the common cases); adding a zone by hand opens it on every
	// zone of that edge, since the neighbours usually need adjusting too.
	let edgeOpenIds = $state<Set<string>>(new Set());

	const toggleEdgeOpen = (id: string) => {
		const next = new Set(edgeOpenIds);
		if (next.has(id)) next.delete(id);
		else next.add(id);
		edgeOpenIds = next;
	};

	const addSegment = () => {
		if (!selectedEdge) return;
		const created = createSegmentInGap(selectedEdge, ledCount, segments);
		edgeOpenIds = new Set([...edgeOpenIds, ...edgeSegments.map((s) => s.id), created.id]);
		segments = [...segments, created];
		activeId = created.id;
	};

	const updateSegment = (next: Segment) => {
		segments = segments.map((s) => (s.id === next.id ? next : s));
		activeId = next.id;
	};

	const removeSegment = (id: string) => {
		segments = segments.filter((s) => s.id !== id);
		if (activeId === id) activeId = edgeSegments.find((s) => s.id !== id)?.id ?? null;
	};

	const currentZonePreset = $derived.by(() => {
		const n = edgeSegments.length;
		if (n === 0) return null;
		const even = edgeSegments.every(
			(s, i) => Math.abs(s.edgeStart - i / n) < 0.01 && Math.abs(s.edgeEnd - (i + 1) / n) < 0.01
		);
		return even ? n : null;
	});
</script>

<main class="flex flex-1 flex-col px-4 pb-4 select-none">
	<!-- Status pills -->
	<div class="mb-4 flex items-center justify-between gap-3">
		<!-- Same status as everywhere else: camera open AND a real picture = Live. -->
		<div
			class="flex min-w-0 items-center gap-2 rounded-full bg-slate-900/80 px-3 py-1.5"
			title={inputStatus.detail}
		>
			<span
				class="inline-block size-2 shrink-0 rounded-full {STATUS_STYLES[inputStatus.tone]
					.dot} {inputStatus.tone === 'live' ? 'animate-pulse' : ''}"
			></span>
			<span class="truncate text-xs font-medium tracking-wide text-slate-300">
				{capture.id} · {inputStatus.label}
			</span>
		</div>
		<div class="flex items-center gap-1.5 rounded-full bg-blue-950/60 px-3 py-1.5">
			<span class="material-symbols-outlined text-sm text-cyan-400">memory</span>
			<span class="text-xs font-semibold text-cyan-300">{ledCount} LEDs</span>
		</div>
	</div>

	<!-- TV -->
	<div
		class="relative mb-5 w-full overflow-hidden rounded-2xl bg-gradient-to-b from-slate-900/90 to-slate-950/95 p-5 shadow-2xl"
	>
		<div
			class="pointer-events-none absolute -top-12 left-1/2 h-24 w-3/4 -translate-x-1/2 rounded-full bg-cyan-500/20 blur-3xl"
		></div>
		<div class="mb-4 flex items-center justify-between">
			<div>
				<p class="text-[11px] font-bold tracking-wider text-blue-400 uppercase">TV mapping</p>
				<h3 class="text-sm font-semibold text-white">Tap an edge to assign LEDs</h3>
			</div>
			<button
				type="button"
				onclick={toggleLivePreview}
				class="flex size-9 shrink-0 items-center justify-center rounded-xl transition-colors {livePreview
					? 'bg-primary/20 text-blue-300'
					: 'bg-slate-800/70 text-slate-400 hover:text-white'}"
				aria-pressed={livePreview}
				aria-label="Light up strip"
				title={livePreview ? 'Stop lighting up the strip' : 'Light up the strip'}
			>
				<!-- Bulb with rays while lit, plain bulb while off. -->
				<span class="material-symbols-outlined text-xl"
					>{livePreview ? 'emoji_objects' : 'lightbulb'}</span
				>
			</button>
		</div>
		<TvEdgeDiagram {segments} {selectedEdge} onSelectEdge={selectEdge} />
		{#if previewError && livePreview}
			<p class="mt-4 text-center text-xs text-amber-400">Strip preview: {previewError}</p>
		{/if}
	</div>

	<div class="mb-5">
		<StripAllocationBar {ledCount} {segments} {activeId} />
	</div>

	<!-- Edge panel -->
	{#if selectedEdge}
		<div class="flex flex-col gap-3">
			<div class="flex items-center justify-between gap-2">
				<div>
					<h3 class="flex items-center gap-2 text-base font-bold tracking-tight text-white">
						{EDGE_LABELS[selectedEdge]} edge
						<span class="rounded-full bg-slate-800 px-2 py-0.5 text-xs font-normal text-slate-400">
							{edgeSegments.length}
							{edgeSegments.length === 1 ? 'zone' : 'zones'}
						</span>
					</h3>
					<p class="mt-0.5 text-xs text-slate-400">
						Split the edge into zones, then pick which LEDs each zone drives.
					</p>
				</div>
				<button
					type="button"
					onclick={addSegment}
					class="flex shrink-0 items-center gap-1 rounded-xl bg-blue-600/20 px-3 py-1.5 text-xs font-medium text-blue-400 transition-colors hover:bg-blue-600/30"
				>
					<span class="material-symbols-outlined text-sm">add</span>
					Add zone
				</button>
			</div>

			<!-- Zone presets -->
			<div class="flex flex-wrap gap-2" role="group" aria-label="Zone presets">
				{#each ZONE_PRESETS as preset (preset.zones)}
					<button
						type="button"
						onclick={() => applyPreset(preset.zones)}
						class="rounded-full px-3 py-1.5 text-xs font-medium transition-colors {currentZonePreset ===
						preset.zones
							? 'bg-primary text-white'
							: 'bg-slate-800 text-slate-300 hover:bg-slate-700'}"
					>
						{preset.label}
					</button>
				{/each}
			</div>

			{#each edgeSegments as segment, i (segment.id)}
				<SegmentCard
					{segment}
					index={i}
					{ledCount}
					active={segment.id === activeId}
					onChange={updateSegment}
					onFocus={() => (activeId = segment.id)}
					onRemove={() => removeSegment(segment.id)}
					edgeOpen={edgeOpenIds.has(segment.id)}
					onToggleEdge={() => toggleEdgeOpen(segment.id)}
				/>
			{:else}
				<div class="rounded-2xl bg-slate-900/60 p-5 text-center text-sm text-slate-400">
					No zones on this edge. Pick a preset or add a zone.
				</div>
			{/each}
		</div>
	{:else}
		<div class="rounded-2xl border border-dashed border-slate-700 p-5 text-center">
			<span class="material-symbols-outlined mb-1 text-3xl text-slate-500">touch_app</span>
			<p class="text-sm text-slate-300">Tap a side of the TV to start mapping it.</p>
			<p class="mt-1 text-xs text-slate-500">
				Each side can have several zones, e.g. when the strip starts in the middle of the bottom.
			</p>
		</div>
	{/if}

	<div class="mt-6">
		{#if error}
			<p class="mb-3 text-center text-sm text-red-400">{error}</p>
		{/if}
		<Button
			onclick={onContinue}
			disabled={segments.length === 0}
			loading={busy}
			icon={continueIcon}
		>
			{continueLabel}
		</Button>
	</div>
</main>
