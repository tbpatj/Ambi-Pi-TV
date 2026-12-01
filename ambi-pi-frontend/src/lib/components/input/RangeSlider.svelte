<script lang="ts">
	/**
	 * Dual-thumb range slider built from two overlaid native range inputs, so it
	 * keeps keyboard and touch support. The track only takes pointer events on
	 * the thumbs, letting both handles stay grabbable. The filled part between
	 * the thumbs can be dragged to move the whole range at once.
	 */
	interface Props {
		min?: number;
		max: number;
		step?: number;
		start: number;
		end: number;
		/** Smallest allowed distance between start and end. */
		minGap?: number;
		color?: string;
		label?: string;
		/** Called continuously while dragging. */
		oninput?: (start: number, end: number) => void;
		/** Called when a drag ends. */
		onchange?: (start: number, end: number) => void;
	}

	let {
		min = 0,
		max,
		step = 1,
		start = $bindable(),
		end = $bindable(),
		minGap = 0,
		color = '#135bec',
		label = 'Range',
		oninput,
		onchange
	}: Props = $props();

	const span = $derived(Math.max(1e-9, max - min));
	const startPct = $derived(((Math.min(start, end) - min) / span) * 100);
	const endPct = $derived(((Math.max(start, end) - min) / span) * 100);

	const onStart = (e: Event) => {
		const v = Number((e.currentTarget as HTMLInputElement).value);
		start = Math.max(min, Math.min(v, end - minGap));
		(e.currentTarget as HTMLInputElement).value = String(start);
		oninput?.(start, end);
	};

	const onEnd = (e: Event) => {
		const v = Number((e.currentTarget as HTMLInputElement).value);
		end = Math.min(max, Math.max(v, start + minGap));
		(e.currentTarget as HTMLInputElement).value = String(end);
		oninput?.(start, end);
	};

	const commit = () => onchange?.(start, end);

	// --- Dragging the filled range moves both ends --------------------------
	let track: HTMLDivElement;
	let drag: { pointerX: number; start: number; end: number } | null = $state(null);

	const snap = (v: number) => {
		const steps = Math.round(v / step);
		// Trim float noise from fractional steps (e.g. 0.05).
		return Number((steps * step).toFixed(6));
	};

	const onRangeDown = (e: PointerEvent) => {
		if (e.button !== 0) return;
		e.preventDefault();
		(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
		drag = { pointerX: e.clientX, start, end };
	};

	const onRangeMove = (e: PointerEvent) => {
		if (!drag) return;
		const width = track.getBoundingClientRect().width || 1;
		const length = drag.end - drag.start;
		let delta = snap(((e.clientX - drag.pointerX) / width) * (max - min));
		// Keep the whole range on the track; its length never changes.
		delta = Math.max(min - drag.start, Math.min(max - drag.end, delta));
		const nextStart = drag.start + delta;
		if (nextStart === start) return;
		start = nextStart;
		end = nextStart + length;
		oninput?.(start, end);
	};

	const onRangeUp = (e: PointerEvent) => {
		if (!drag) return;
		(e.currentTarget as HTMLElement).releasePointerCapture(e.pointerId);
		drag = null;
		commit();
	};
</script>

<div bind:this={track} class="range-slider relative h-8 w-full" style="--fill: {color}">
	<div class="absolute inset-x-0 top-1/2 h-2 -translate-y-1/2 rounded-full bg-slate-950"></div>
	<!-- Full-height grab area over the filled range; the thumbs sit above it. -->
	<div
		role="presentation"
		onpointerdown={onRangeDown}
		onpointermove={onRangeMove}
		onpointerup={onRangeUp}
		onpointercancel={onRangeUp}
		class="absolute inset-y-0 touch-none {drag ? 'cursor-grabbing' : 'cursor-grab'}"
		style="left: {startPct}%; width: {Math.max(endPct - startPct, 0.6)}%; z-index: 2;"
	>
		<div
			class="absolute inset-x-0 top-1/2 h-2.5 -translate-y-1/2 rounded-full transition-[filter] {drag
				? 'brightness-125'
				: ''}"
			style="background: {color}; box-shadow: 0 0 10px {color}99;"
		></div>
	</div>
	<input
		type="range"
		{min}
		{max}
		{step}
		value={start}
		oninput={onStart}
		onchange={commit}
		aria-label="{label} start"
		class="thumb absolute inset-0 w-full"
		style="z-index: {start > max - (max - min) * 0.02 ? 4 : 3}"
	/>
	<input
		type="range"
		{min}
		{max}
		{step}
		value={end}
		oninput={onEnd}
		onchange={commit}
		aria-label="{label} end"
		class="thumb absolute inset-0 w-full"
		style="z-index: 3"
	/>
</div>

<style>
	.thumb {
		-webkit-appearance: none;
		appearance: none;
		background: transparent;
		pointer-events: none;
		height: 100%;
		margin: 0;
	}
	.thumb::-webkit-slider-runnable-track {
		background: transparent;
		height: 100%;
	}
	.thumb::-moz-range-track {
		background: transparent;
	}
	.thumb::-webkit-slider-thumb {
		-webkit-appearance: none;
		appearance: none;
		pointer-events: auto;
		width: 22px;
		height: 22px;
		margin-top: 5px;
		border-radius: 9999px;
		background: white;
		border: 6px solid var(--fill);
		box-shadow: 0 2px 8px rgb(0 0 0 / 0.5);
		cursor: grab;
	}
	.thumb::-moz-range-thumb {
		pointer-events: auto;
		width: 12px;
		height: 12px;
		border-radius: 9999px;
		background: white;
		border: 5px solid var(--fill);
		box-shadow: 0 2px 8px rgb(0 0 0 / 0.5);
		cursor: grab;
	}
	.thumb:active::-webkit-slider-thumb {
		cursor: grabbing;
	}
	.thumb:focus-visible::-webkit-slider-thumb {
		outline: 2px solid white;
		outline-offset: 2px;
	}
</style>
