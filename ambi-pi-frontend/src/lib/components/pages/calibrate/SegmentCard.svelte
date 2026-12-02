<script lang="ts">
	import RangeSlider from '$lib/components/input/RangeSlider.svelte';
	import Stepper from '$lib/components/input/Stepper.svelte';
	import {
		EDGE_DIRECTION,
		clampPadding,
		formatPercent,
		ledSpan,
		maxPadding,
		type Segment
	} from '$lib/calibration/mapping';
	import { slide } from 'svelte/transition';

	interface Props {
		segment: Segment;
		index: number;
		ledCount: number;
		active: boolean;
		/** Called on every change, including mid-drag, so the strip preview follows. */
		onChange: (segment: Segment) => void;
		onFocus: () => void;
		onRemove: () => void;
		/** Whether the advanced "part of the edge" controls are shown. */
		edgeOpen: boolean;
		onToggleEdge: () => void;
	}

	let {
		segment,
		index,
		ledCount,
		active,
		onChange,
		onFocus,
		onRemove,
		edgeOpen,
		onToggleEdge
	}: Props = $props();

	const maxLed = $derived(Math.max(0, ledCount - 1));
	const [dirFrom, dirTo] = $derived(EDGE_DIRECTION[segment.edge]);

	// Keep padding valid when the LED range shrinks under it.
	const update = (patch: Partial<Segment>) => {
		const next = { ...segment, ...patch };
		onChange({ ...next, ...clampPadding(next) });
	};
	const padded = $derived(segment.padStart > 0 || segment.padEnd > 0);
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div
	onclick={onFocus}
	onfocusin={onFocus}
	class="w-full rounded-2xl bg-slate-900/90 p-4 shadow-lg transition-all {active
		? 'ring-1 ring-white/25'
		: 'hover:bg-slate-900'}"
>
	<div class="mb-3 flex items-center justify-between gap-2">
		<div class="flex min-w-0 items-center gap-2.5">
			<div
				class="size-3.5 shrink-0 rounded-full"
				style="background: {segment.color.css}; box-shadow: 0 0 8px {segment.color.css};"
			></div>
			<div class="min-w-0">
				<h4 class="truncate text-sm font-semibold text-white">Zone {index + 1}</h4>
				<span class="text-[11px] text-slate-400">{ledSpan(segment)} LEDs</span>
			</div>
		</div>
		<div class="flex shrink-0 items-center gap-1">
			<button
				type="button"
				onclick={() => update({ reversed: !segment.reversed })}
				aria-pressed={segment.reversed}
				class="flex h-7 items-center gap-1 rounded-lg px-2 text-[11px] leading-none transition-colors {segment.reversed
					? 'bg-primary/20 text-blue-300'
					: 'bg-slate-800 text-slate-300 hover:bg-slate-700/80'}"
			>
				<span class="material-symbols-outlined text-[14px]! leading-none">swap_horiz</span>
				{segment.reversed ? 'Reversed' : 'Reverse'}
			</button>
			<button
				type="button"
				onclick={(e) => {
					e.stopPropagation();
					onRemove();
				}}
				class="flex size-7 items-center justify-center rounded-lg text-slate-500 transition-colors hover:bg-slate-800 hover:text-red-400"
				aria-label="Remove zone {index + 1}"
			>
				<span class="material-symbols-outlined text-[18px]! leading-none">delete</span>
			</button>
		</div>
	</div>

	<!-- Which LEDs: the slider spans the whole strip. -->
	<RangeSlider
		max={maxLed}
		start={segment.ledStart}
		end={segment.ledEnd}
		color={segment.color.css}
		label="Zone {index + 1} LEDs"
		oninput={(ledStart, ledEnd) => update({ ledStart, ledEnd })}
	/>
	<div class="mt-2 flex flex-wrap items-center justify-between gap-2">
		<Stepper
			label="Start"
			value={segment.ledStart}
			min={0}
			max={segment.ledEnd}
			onchange={(ledStart) => update({ ledStart })}
		/>
		<Stepper
			label="End"
			value={segment.ledEnd}
			min={segment.ledStart}
			max={maxLed}
			onchange={(ledEnd) => update({ ledEnd })}
		/>
	</div>

	<!-- Advanced: which part of the edge this zone covers. Presets set it, so
	     it's collapsed unless the user is adding/adjusting zones by hand. -->
	<div class="mt-3 border-t border-slate-800 pt-2">
		<button
			type="button"
			onclick={onToggleEdge}
			aria-expanded={edgeOpen}
			class="flex w-full items-center justify-between py-0.5 text-left text-[11px] leading-none font-medium text-slate-500 hover:text-slate-300"
		>
			<span class="flex items-center gap-1">
				<span class="material-symbols-outlined text-[12px]! leading-none">tune</span>
				<span>Part of the edge</span>
				<span class="font-mono text-slate-600"
					>{formatPercent(segment.edgeStart)}–{formatPercent(segment.edgeEnd)}{#if padded}
						· pad {segment.padStart}/{segment.padEnd}{/if}</span
				>
			</span>
			<span
				class="material-symbols-outlined text-[14px]! leading-none transition-transform {edgeOpen
					? 'rotate-180'
					: ''}">expand_more</span
			>
		</button>
		{#if edgeOpen}
			<div transition:slide={{ duration: 150 }} class="pt-2">
				<p class="mb-1 text-[10px] text-slate-500">
					Measured along the edge, {dirFrom} → {dirTo}.
				</p>
				<!-- Whole percents on the slider; stored as fractions. -->
				<RangeSlider
					max={100}
					step={5}
					minGap={5}
					start={Math.round(segment.edgeStart * 100)}
					end={Math.round(segment.edgeEnd * 100)}
					color={segment.color.css}
					label="Zone {index + 1} edge"
					oninput={(from, to) => update({ edgeStart: from / 100, edgeEnd: to / 100 })}
				/>
				<div class="mt-2 flex flex-wrap items-center justify-between gap-2">
					<Stepper
						label="From"
						value={segment.edgeStart}
						min={0}
						max={segment.edgeEnd - 0.05}
						step={0.05}
						format={formatPercent}
						onchange={(edgeStart) => update({ edgeStart })}
					/>
					<Stepper
						label="To"
						value={segment.edgeEnd}
						min={segment.edgeStart + 0.05}
						max={1}
						step={0.05}
						format={formatPercent}
						onchange={(edgeEnd) => update({ edgeEnd })}
					/>
				</div>

				<!-- Padding: LEDs behind the TV's frame, outside the picture. -->
				<p class="mt-3 mb-1 text-[11px] font-medium text-slate-400">
					Padding <span class="font-normal text-slate-500">(LEDs)</span>
				</p>
				<p class="mb-2 text-[10px] text-slate-500">
					LEDs behind the frame before the screen starts, from the first LED. Padding LEDs show
					amber on the strip; nudge until the amber stops at the screen's edge.
				</p>
				<div class="flex flex-wrap items-center justify-between gap-2">
					<Stepper
						label="Start"
						value={segment.padStart}
						min={0}
						max={maxPadding(segment, segment.padEnd)}
						step={0.1}
						format={(v) => v.toFixed(1)}
						onchange={(padStart) => update({ padStart })}
					/>
					<Stepper
						label="End"
						value={segment.padEnd}
						min={0}
						max={maxPadding(segment, segment.padStart)}
						step={0.1}
						format={(v) => v.toFixed(1)}
						onchange={(padEnd) => update({ padEnd })}
					/>
				</div>
			</div>
		{/if}
	</div>
</div>
