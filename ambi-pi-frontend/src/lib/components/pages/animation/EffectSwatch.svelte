<script lang="ts">
	/**
	 * A cheap CSS hint of what an effect looks like, for animation cards and the
	 * editor preview. Uses the source's own colours and speed when given.
	 */
	import { type AmbientKey, effectOf, rgbCss, WHITE } from '$lib/animation/sources';
	import type { SourceConfig } from '$lib/types/ledDevice';
	import type { Snippet } from 'svelte';

	interface Props {
		kind: AmbientKey | 'image';
		source?: SourceConfig;
		class?: string;
		children?: Snippet;
	}

	let { kind, source, class: className = '', children }: Props = $props();

	const effect = $derived(source?.type === 'animation' ? effectOf(source) : null);
	const color = $derived(
		rgbCss(
			source?.type === 'solid'
				? (source.color ?? WHITE)
				: effect && 'color' in effect
					? (effect.color ?? WHITE)
					: kind === 'pulse'
						? [59, 130, 246]
						: WHITE
		)
	);
	const gradient = $derived(
		effect?.kind === 'gradient' && effect.colors?.length
			? effect.colors.map(rgbCss).join(', ')
			: '#ef4444, #3b82f6'
	);
	const scroll = $derived(effect?.kind === 'gradient' && effect.scroll);
	// Faster sources animate faster; 0 pauses.
	const speed = $derived(source?.type === 'animation' ? (source.speed ?? 1) : 1);
	const duration = $derived(speed > 0 ? 1 / Math.min(speed, 8) : 1);

	const style = $derived.by(() => {
		switch (kind) {
			case 'rainbow':
				return 'background: linear-gradient(90deg,#f00,#ff7f00,#ff0,#0f0,#00f,#8b00ff,#f00); background-size: 200% 100%;';
			case 'breathe':
			case 'pulse':
				return `background: radial-gradient(circle at 50% 60%, ${color}, transparent 75%);`;
			case 'fire':
				return 'background: linear-gradient(to top, #dc2626, #f97316 55%, #facc15);';
			case 'gradient':
				return `background: linear-gradient(90deg, ${gradient}${scroll ? `, ${gradient.split(', ')[0]}` : ''}); background-size: ${scroll ? '200% 100%' : '100% 100%'};`;
			case 'solid':
				return `background: radial-gradient(circle at 50% 50%, ${color}, transparent 85%);`;
			case 'image':
				return 'background: linear-gradient(135deg, #1e293b, #334155);';
		}
	});
	const animation = $derived(
		{
			rainbow: 'fx-slide',
			breathe: 'fx-breathe',
			pulse: 'fx-pulse',
			fire: 'fx-flicker',
			gradient: scroll ? 'fx-slide' : '',
			solid: '',
			image: ''
		}[kind]
	);
</script>

<span
	class="relative flex items-center justify-center overflow-hidden rounded-lg bg-slate-950 {className}"
>
	<span
		class="absolute inset-0 {animation}"
		style="{style} --fx-duration: {duration}; animation-play-state: {speed > 0
			? 'running'
			: 'paused'};"
		aria-hidden="true"
	></span>
	{#if kind === 'image'}
		<span class="material-symbols-outlined relative text-[28px]! text-slate-300"
			>animated_images</span
		>
	{/if}
	{@render children?.()}
</span>

<style>
	.fx-slide {
		animation: fx-slide calc(4s * var(--fx-duration)) linear infinite;
	}
	.fx-breathe {
		animation: fx-breathe calc(4s * var(--fx-duration)) ease-in-out infinite;
	}
	.fx-pulse {
		animation: fx-pulse calc(1.4s * var(--fx-duration)) ease-out infinite;
	}
	.fx-flicker {
		animation: fx-flicker calc(0.9s * var(--fx-duration)) steps(3) infinite alternate;
	}
	@keyframes fx-slide {
		to {
			background-position: -200% 0;
		}
	}
	@keyframes fx-breathe {
		50% {
			opacity: 0.15;
		}
	}
	@keyframes fx-pulse {
		0% {
			opacity: 1;
		}
		100% {
			opacity: 0.1;
		}
	}
	@keyframes fx-flicker {
		to {
			opacity: 0.75;
			transform: scaleY(0.92);
			transform-origin: bottom;
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.fx-slide,
		.fx-breathe,
		.fx-pulse,
		.fx-flicker {
			animation: none;
		}
	}
</style>
