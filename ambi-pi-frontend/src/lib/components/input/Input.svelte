<script lang="ts">
	interface PropsBase {
		label?: string;
		placeholder?: string;
		icon?: string;
		regex?: RegExp;
		disabled?: boolean;
		required?: boolean;
		onchange?: (value: string | number) => void;
		oninput?: (value: string | number) => void;
		error?: string;
	}

	interface PropsNumber extends PropsBase {
		type: 'number';
		value?: number | null;
	}

	interface PropsString extends PropsBase {
		type?: Exclude<string, 'number'>;
		value?: string | null;
	}

	type Props = PropsNumber | PropsString;

	let {
		label,
		type = 'text',
		placeholder,
		value = $bindable<string | number | null>(null),
		icon,
		regex,
		disabled = false,
		required = false,
		onchange,
		oninput,
		error
	}: Props = $props();

	let isValid = $state(true);

	const handleInput = (e: Event) => {
		const target = e.target as HTMLInputElement;
		const newValue = type === 'number' ? parseFloat(target.value) : target.value;

		if (regex && target.value) {
			isValid = regex.test(target.value);
		} else {
			isValid = true;
		}

		// value = target.value;
		oninput?.(newValue);
	};

	const handleChange = (e: Event) => {
		const target = e.target as HTMLInputElement;
		const newValue = type === 'number' ? parseFloat(target.value) : target.value;
		onchange?.(newValue);
	};
</script>

{#if label}
	<label class="px-1 text-sm font-semibold text-white">
		{label}
		{#if required}
			<span class="text-red-500">*</span>
		{/if}
	</label>
{/if}
<div class="relative">
	<input
		{type}
		{placeholder}
		{disabled}
		{required}
		bind:value
		oninput={handleInput}
		onchange={handleChange}
		class="focus:ring-primary h-12 w-full rounded-lg px-4 text-sm text-white transition-all outline-none placeholder:text-slate-500 focus:ring-2 disabled:cursor-not-allowed disabled:opacity-50 [&::-webkit-inner-spin-button]:hidden [&::-webkit-outer-spin-button]:hidden {isValid &&
		!error
			? 'bg-slate-800'
			: 'bg-red-500/10 ring-1 ring-red-500/60'} {icon ? 'pr-12' : ''}"
	/>
	{#if icon}
		<span
			class="material-symbols-outlined pointer-events-none absolute top-1/2 right-4 -translate-y-1/2 text-[20px]! text-slate-400 select-none"
		>
			{icon}
		</span>
	{/if}
</div>
{#if error}
	<p class="px-1 text-xs font-medium text-red-400">{error}</p>
{:else if !isValid && regex}
	<p class="px-1 text-xs font-medium text-amber-300">Invalid format</p>
{/if}
