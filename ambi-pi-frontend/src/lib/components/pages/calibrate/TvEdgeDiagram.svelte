<script lang="ts">
	import { EDGE_LABELS, type Segment } from '$lib/calibration/mapping';
	import type { ScreenEdge } from '$lib/types/ledDevice';

	interface Props {
		segments: Segment[];
		selectedEdge: ScreenEdge | null;
		onSelectEdge: (edge: ScreenEdge) => void;
	}

	let { segments, selectedEdge, onSelectEdge }: Props = $props();

	const onEdge = (edge: ScreenEdge) => segments.filter((s) => s.edge === edge);

	const summary = (edge: ScreenEdge) => {
		const n = onEdge(edge).length;
		return n === 0 ? 'Tap to map' : `${n} ${n === 1 ? 'zone' : 'zones'}`;
	};

	const label = (s: Segment) => {
		const a = s.reversed ? s.ledEnd : s.ledStart;
		const b = s.reversed ? s.ledStart : s.ledEnd;
		return `${a}–${b}`;
	};
</script>

{#snippet bar(edge: ScreenEdge)}
	{@const horizontal = edge === 'top' || edge === 'bottom'}
	{@const active = selectedEdge === edge}
	{@const segs = onEdge(edge)}
	<button
		type="button"
		onclick={() => onSelectEdge(edge)}
		aria-label="{EDGE_LABELS[edge]} edge: {summary(edge)}"
		aria-pressed={active}
		class="group relative flex items-center justify-center {horizontal
			? 'h-6 w-full'
			: 'h-full w-6'} cursor-pointer"
	>
		<div
			class="relative overflow-hidden rounded-full transition-all {horizontal
				? 'h-3.5 w-full'
				: 'h-full w-3.5'} bg-slate-800 {active
				? 'ring-primary ring-2 ring-offset-2 ring-offset-slate-950'
				: 'group-hover:ring-1 group-hover:ring-slate-600'}"
		>
			{#each segs as s (s.id)}
				{@const a = Math.min(s.edgeStart, s.edgeEnd) * 100}
				{@const len = Math.abs(s.edgeEnd - s.edgeStart) * 100}
				<div
					class="absolute flex items-center justify-center rounded-full"
					style="{horizontal
						? `left:${a}%;width:${len}%;top:0;bottom:0;`
						: `top:${a}%;height:${len}%;left:0;right:0;`} background:{s.color
						.css}; box-shadow: inset 0 0 0 1px rgb(2 6 23 / 0.6);"
				>
					{#if len >= 14}
						<span
							class="font-mono text-[8px] leading-none font-black whitespace-nowrap text-slate-950 {horizontal
								? ''
								: 'rotate-90'}">{label(s)}</span
						>
					{/if}
				</div>
			{/each}
			{#if segs.length === 0}
				<div class="absolute inset-0 flex items-center justify-center">
					<span class="material-symbols-outlined text-[11px] leading-none text-slate-500">add</span>
				</div>
			{/if}
		</div>
	</button>
{/snippet}

<div class="relative mx-auto w-full max-w-sm">
	<div
		class="relative grid aspect-[16/10] w-full grid-cols-[1.5rem_1fr_1.5rem] grid-rows-[1.5rem_1fr_1.5rem] gap-1"
	>
		<div></div>
		{@render bar('top')}
		<div></div>

		{@render bar('left')}
		<div
			class="relative flex items-center justify-center overflow-hidden rounded-lg bg-black shadow-inner ring-1 ring-white/5"
		>
			<div class="relative z-10 flex flex-col items-center px-2 text-center">
				<span
					class="material-symbols-outlined text-2xl text-cyan-400 drop-shadow-[0_0_8px_rgba(6,182,212,0.8)]"
					>tv_gen</span
				>
				<p class="mt-1 text-[10px] font-medium text-slate-300">
					{selectedEdge
						? `Editing ${EDGE_LABELS[selectedEdge].toLowerCase()} edge`
						: 'Tap an edge to assign LEDs'}
				</p>
				<p class="mt-0.5 text-[9px] text-slate-500">Viewed from the front</p>
			</div>
		</div>
		{@render bar('right')}

		<div></div>
		{@render bar('bottom')}
		<div></div>
	</div>
</div>
