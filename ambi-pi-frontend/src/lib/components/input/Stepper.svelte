<script lang="ts">
	interface Props {
		label: string;
		value: number;
		min?: number;
		max?: number;
		step?: number;
		format?: (value: number) => string;
		onchange?: (value: number) => void;
	}

	let {
		label,
		value = $bindable(),
		min = -Infinity,
		max = Infinity,
		step = 1,
		format = (v: number) => String(v),
		onchange
	}: Props = $props();

	// Round to the step's precision so 0.05 steps don't drift (0.1500000002).
	const decimals = $derived((String(step).split('.')[1] ?? '').length);

	const set = (next: number) => {
		const clamped = Math.min(max, Math.max(min, Number(next.toFixed(decimals))));
		if (clamped === value) return;
		value = clamped;
		onchange?.(clamped);
	};
</script>

<div class="flex items-center gap-1.5">
	<span class="text-[11px] text-slate-400">{label}</span>
	<div class="flex items-center rounded-lg bg-slate-950 p-0.5">
		<button
			type="button"
			onclick={() => set(value - step)}
			disabled={value <= min}
			aria-label="Decrease {label}"
			class="flex size-7 items-center justify-center rounded bg-slate-900 text-slate-400 transition-transform hover:text-white active:scale-90 disabled:opacity-40"
		>
			<span class="material-symbols-outlined text-sm">remove</span>
		</button>
		<span class="min-w-10 px-1 text-center font-mono text-xs font-bold text-white"
			>{format(value)}</span
		>
		<button
			type="button"
			onclick={() => set(value + step)}
			disabled={value >= max}
			aria-label="Increase {label}"
			class="flex size-7 items-center justify-center rounded bg-slate-900 text-slate-400 transition-transform hover:text-white active:scale-90 disabled:opacity-40"
		>
			<span class="material-symbols-outlined text-sm">add</span>
		</button>
	</div>
</div>
