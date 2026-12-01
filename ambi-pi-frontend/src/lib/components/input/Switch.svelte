<script lang="ts">
	/** On/off switch for a setting that applies immediately (STYLE_GUIDE → Switch). */
	interface Props {
		checked: boolean;
		label: string;
		disabled?: boolean;
		id?: string;
		onchange?: (checked: boolean) => void;
	}

	let { checked, label, disabled = false, id, onchange }: Props = $props();
</script>

<button
	{id}
	type="button"
	role="switch"
	aria-checked={checked}
	aria-label={label}
	{disabled}
	onclick={() => onchange?.(!checked)}
	class="relative h-[31px] w-[51px] shrink-0 cursor-pointer rounded-full transition-colors disabled:cursor-not-allowed disabled:opacity-50 {checked
		? 'bg-primary'
		: 'bg-slate-700'}"
>
	<span
		class="absolute top-[2px] left-[2px] size-[27px] rounded-full bg-white shadow transition-transform {checked
			? 'translate-x-5'
			: ''}"
	></span>
</button>
