<script lang="ts">
	/**
	 * Colour picker shown as a rounded swatch (native `<input type="color">`).
	 * `onchange` fires while dragging in the picker too, so debounce saves.
	 */
	import { hexToRgb, rgbToHex } from '$lib/animation/sources';
	import type { RGB } from '$lib/types/ledDevice';

	interface Props {
		value: RGB;
		label: string;
		id?: string;
		disabled?: boolean;
		onchange?: (value: RGB) => void;
	}

	let { value, label, id, disabled = false, onchange }: Props = $props();
</script>

<input
	{id}
	type="color"
	value={rgbToHex(value)}
	{disabled}
	aria-label={label}
	title={label}
	oninput={(e) => onchange?.(hexToRgb((e.currentTarget as HTMLInputElement).value))}
	class="focus-visible:ring-primary size-10 shrink-0 cursor-pointer appearance-none rounded-lg border-0 bg-slate-800 p-1 outline-none focus-visible:ring-2 disabled:opacity-50 [&::-moz-color-swatch]:rounded-md [&::-moz-color-swatch]:border-0 [&::-webkit-color-swatch]:rounded-md [&::-webkit-color-swatch]:border-0 [&::-webkit-color-swatch-wrapper]:p-0"
/>
