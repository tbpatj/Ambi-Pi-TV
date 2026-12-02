<script lang="ts">
	import Button from '$lib/components/input/Button.svelte';
	import {
		EDGES,
		EDGE_LABELS,
		coverageStats,
		formatPercent,
		ledSpan,
		type Segment
	} from '$lib/calibration/mapping';
	import type { CaptureView } from '$lib/types/ledDevice';
	import StripAllocationBar from './StripAllocationBar.svelte';

	interface Props {
		capture: CaptureView;
		ledCount: number;
		segments: Segment[];
		saving?: boolean;
		error?: string;
		/** Leave out for a read-only view of a saved mapping. */
		onSave?: () => void;
		onEdit: () => void;
		title?: string;
	}

	let {
		capture,
		ledCount,
		segments,
		saving = false,
		error = '',
		onSave,
		onEdit,
		title = 'Review mapping'
	}: Props = $props();

	const stats = $derived(coverageStats(ledCount, segments));
</script>

<main class="flex flex-1 flex-col px-4 pb-8">
	<h1 class="pt-2 pb-2 text-2xl leading-tight font-bold tracking-tight text-white">
		{title}
	</h1>
	<p class="pb-5 text-sm text-slate-400">
		{#if onSave}
			Saving makes <span class="font-semibold text-slate-200">{capture.id}</span> this strip's sync source
			and switches it to follow the TV.
		{:else}
			How <span class="font-semibold text-slate-200">{capture.id}</span>'s screen edges map onto
			this strip.
		{/if}
	</p>

	<div class="mb-5">
		<StripAllocationBar {ledCount} {segments} />
	</div>

	<div class="flex flex-col gap-3">
		{#each EDGES as edge (edge)}
			{@const onEdge = segments
				.filter((s) => s.edge === edge)
				.sort((a, b) => a.edgeStart - b.edgeStart)}
			<div class="rounded-2xl bg-slate-900/80 p-4">
				<div class="flex items-center justify-between">
					<p class="text-sm font-semibold text-white">{EDGE_LABELS[edge]} edge</p>
					<span class="text-xs text-slate-400">
						{onEdge.length ? `${onEdge.reduce((n, s) => n + ledSpan(s), 0)} LEDs` : 'Not mapped'}
					</span>
				</div>
				{#each onEdge as s (s.id)}
					<div class="mt-2 flex items-center justify-between text-xs">
						<span class="flex items-center gap-2 text-slate-300">
							<span class="size-2.5 rounded-full" style="background: {s.color.css}"></span>
							{formatPercent(s.edgeStart)}–{formatPercent(s.edgeEnd)}
							{#if s.padStart > 0 || s.padEnd > 0}
								<span class="text-amber-400/80">pad {s.padStart}/{s.padEnd}</span>
							{/if}
						</span>
						<span class="font-mono text-slate-300">
							LED {s.reversed ? s.ledEnd : s.ledStart} → {s.reversed ? s.ledStart : s.ledEnd}
						</span>
					</div>
				{/each}
			</div>
		{/each}
	</div>

	{#if stats.overlapping > 0}
		<p class="mt-4 rounded-xl bg-amber-500/10 p-3 text-xs text-amber-300">
			{stats.overlapping} LEDs are in more than one zone. That's allowed (the later zone wins), but usually
			means a range needs adjusting.
		</p>
	{/if}
	{#if error}
		<p class="mt-4 text-center text-sm text-red-400">{error}</p>
	{/if}

	<div class="mt-6 flex flex-col gap-3">
		{#if onSave}
			<Button onclick={onSave} loading={saving} icon="save">Save and sync</Button>
			<Button onclick={onEdit} variant="secondary" disabled={saving}>Keep editing</Button>
		{:else}
			<Button onclick={onEdit} icon="tune">Configure mapping</Button>
		{/if}
	</div>
</main>
