<script lang="ts">
	/**
	 * One row of a grouped settings card (see STYLE_GUIDE.md → Row): icon tile,
	 * label, optional detail/error line, and a trailing control.
	 * Pass `href` to make the whole row a link with a chevron instead.
	 */
	import type { Snippet } from 'svelte';

	interface Props {
		icon: string;
		label: string;
		detail?: string;
		/** Replaces the detail line in red. */
		error?: string;
		/** Solid icon tile, for a row the user still needs to act on. */
		cta?: boolean;
		/** Draw the hairline above this row (every row but the first). */
		divider?: boolean;
		/** id of the control, so the label is wired to it. */
		for?: string;
		href?: string;
		/** Trailing control (input, select, switch, value…). */
		children?: Snippet;
	}

	let {
		icon,
		label,
		detail,
		error,
		cta = false,
		divider = false,
		for: forId,
		href,
		children
	}: Props = $props();
</script>

{#snippet body()}
	<span
		class="flex size-9 shrink-0 items-center justify-center rounded-lg {cta
			? 'bg-primary text-white'
			: 'bg-primary/15 text-blue-300'}"
	>
		<span class="material-symbols-outlined text-[20px]!">{icon}</span>
	</span>
	<span class="min-w-0 flex-1">
		{#if forId}
			<label for={forId} class="block text-sm font-semibold text-white">{label}</label>
		{:else}
			<span class="block text-sm font-semibold text-white">{label}</span>
		{/if}
		{#if error}
			<span class="block text-xs text-red-400">{error}</span>
		{:else if detail}
			<span class="block truncate text-xs text-slate-400">{detail}</span>
		{/if}
	</span>
{/snippet}

{#if href}
	<a
		{href}
		class="flex items-center gap-3 px-4 py-3.5 transition-colors hover:bg-white/5 {divider
			? 'border-t border-white/5'
			: ''}"
	>
		{@render body()}
		{@render children?.()}
		<span class="material-symbols-outlined text-[20px]! text-slate-500">chevron_right</span>
	</a>
{:else}
	<div class="flex items-center gap-3 px-4 py-3 {divider ? 'border-t border-white/5' : ''}">
		{@render body()}
		{#if children}
			<div class="shrink-0">{@render children()}</div>
		{/if}
	</div>
{/if}
