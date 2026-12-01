<script lang="ts">
	interface Option {
		text: string;
		value: any;
		disabled?: boolean;
	}

	interface Props {
		label?: string;
		options: Option[];
		value?: any;
		onchange?: (value: any) => void;
		disabled?: boolean;
	}

	let { label, options, value = $bindable(''), onchange, disabled = false }: Props = $props();

	const handleChange = (e: Event) => {
		const target = e.target as HTMLSelectElement;
		const selectedOption = options.find((opt) => String(opt.value) === target.value);
		if (selectedOption) {
			value = selectedOption.value;
			onchange?.(selectedOption.value);
		}
	};
</script>

{#if label}
	<label class="px-1 text-sm font-semibold text-white">{label}</label>
{/if}
<div class="relative">
	<select
		{disabled}
		bind:value
		onchange={handleChange}
		aria-label={label}
		class="focus:ring-primary h-12 w-full cursor-pointer appearance-none truncate rounded-lg bg-slate-800 pr-10 pl-4 text-sm text-white transition-all outline-none focus:ring-2 disabled:cursor-not-allowed disabled:opacity-50"
	>
		{#each options as option (option.value)}
			<option value={option.value} selected={value === option.value} disabled={option.disabled}>
				{option.text}
			</option>
		{/each}
	</select>
	<span
		class="material-symbols-outlined pointer-events-none absolute top-1/2 right-3 -translate-y-1/2 text-[20px]! text-slate-400"
		>expand_more</span
	>
</div>
