<script lang="ts">
	import { coverageStats, type Segment } from '$lib/calibration/mapping';

	interface Props {
		ledCount: number;
		segments: Segment[];
		activeId?: string | null;
	}

	let { ledCount, segments, activeId = null }: Props = $props();

	const stats = $derived(coverageStats(ledCount, segments));
	const pct = $derived(ledCount ? Math.round((stats.mapped / ledCount) * 100) : 0);

	/**
	 * One CSS gradient for the whole strip: each LED gets the colour of the
	 * segment covering it, red where segments overlap, dark where free.
	 * Consecutive LEDs of the same colour collapse into one stop pair.
	 */
	const ribbon = $derived.by(() => {
		if (ledCount <= 0) return '#0f172a';
		const owner: (string | null)[] = new Array(ledCount).fill(null);
		const hits = new Array<number>(ledCount).fill(0);
		for (const s of segments) {
			const lo = Math.max(0, Math.min(s.ledStart, s.ledEnd));
			const hi = Math.min(ledCount - 1, Math.max(s.ledStart, s.ledEnd));
			for (let i = lo; i <= hi; i++) {
				hits[i]++;
				owner[i] = s.color.css;
			}
		}
		const colorAt = (i: number) => (hits[i] > 1 ? '#ef4444' : (owner[i] ?? 'rgb(30 41 59 / 0.7)'));
		const stops: string[] = [];
		let runStart = 0;
		for (let i = 1; i <= ledCount; i++) {
			if (i === ledCount || colorAt(i) !== colorAt(runStart)) {
				const c = colorAt(runStart);
				stops.push(`${c} ${(runStart / ledCount) * 100}%`, `${c} ${(i / ledCount) * 100}%`);
				runStart = i;
			}
		}
		return `linear-gradient(to right, ${stops.join(', ')})`;
	});

	const active = $derived(segments.find((s) => s.id === activeId) ?? null);
</script>

<div class="w-full rounded-xl bg-slate-900/70 p-3.5 shadow-md">
	<div class="mb-2 flex items-center justify-between text-xs">
		<span class="font-semibold text-slate-200">Whole strip</span>
		<span class="font-mono text-[11px] text-slate-400">
			{stats.mapped} / {ledCount} mapped ({pct}%)
		</span>
	</div>
	<div class="relative h-3 w-full overflow-hidden rounded-full bg-slate-950 p-0.5">
		<div class="h-full w-full rounded-full" style="background: {ribbon};"></div>
		{#if active && ledCount > 0}
			{@const lo = Math.min(active.ledStart, active.ledEnd)}
			{@const hi = Math.max(active.ledStart, active.ledEnd)}
			<div
				class="pointer-events-none absolute inset-y-0 rounded-full ring-2 ring-white"
				style="left: {(lo / ledCount) * 100}%; width: {((hi - lo + 1) / ledCount) * 100}%;"
			></div>
		{/if}
	</div>
	<div class="mt-1 flex justify-between font-mono text-[9px] text-slate-500">
		<span>LED 0</span>
		<span>LED {Math.max(0, ledCount - 1)}</span>
	</div>
	<div class="mt-2 flex flex-wrap items-center gap-x-3 gap-y-1 text-[10px]">
		<span class="flex items-center gap-1 text-slate-400">
			<span class="size-2 rounded-full bg-slate-700"></span>{stats.free} free
		</span>
		{#if stats.overlapping > 0}
			<span class="flex items-center gap-1 font-semibold text-red-400">
				<span class="material-symbols-outlined text-xs">warning</span>
				{stats.overlapping} LEDs in more than one zone
			</span>
		{:else if segments.length > 0}
			<span class="flex items-center gap-1 text-emerald-400">
				<span class="material-symbols-outlined text-xs">check</span>No overlap
			</span>
		{/if}
	</div>
</div>
