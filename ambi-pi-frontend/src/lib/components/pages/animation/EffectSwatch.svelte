<script lang="ts">
	/**
	 * A cheap CSS hint of what an effect looks like, for animation cards and the
	 * editor preview. Uses the source's own colours and speed when given.
	 */
	import {
		type AmbientKey,
		defaultEffect,
		effectColors,
		effectOf,
		rgbCss,
		WHITE
	} from '$lib/animation/sources';
	import type { SourceConfig } from '$lib/types/ledDevice';
	import type { Snippet } from 'svelte';

	interface Props {
		kind: AmbientKey | 'image';
		source?: SourceConfig;
		class?: string;
		children?: Snippet;
	}

	let { kind, source, class: className = '', children }: Props = $props();

	const effect = $derived(
		source?.type === 'animation'
			? effectOf(source)
			: kind !== 'solid' && kind !== 'image'
				? defaultEffect(kind)
				: null
	);
	// The effect's own palette, for the hint.
	const palette = $derived((effect && effectColors(effect)?.map(rgbCss)) || []);
	const paletteCss = $derived(palette.length ? palette.join(', ') : '#ef4444, #3b82f6');
	const loopCss = $derived(`${paletteCss}, ${palette[0] ?? '#ef4444'}`);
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
	const scroll = $derived(effect?.kind === 'gradient' && effect.scroll);
	const reverse = $derived(
		(effect?.kind === 'gradient' || effect?.kind === 'rainbow') && !!effect.reverse
	);
	const comet = $derived(rgbCss(effect?.kind === 'comet' ? (effect.color ?? WHITE) : WHITE));
	// Faster sources animate faster; 0 pauses.
	const speed = $derived(source?.type === 'animation' ? (source.speed ?? 1) : 1);
	const duration = $derived(speed > 0 ? 1 / Math.min(speed, 8) : 1);

	const style = $derived.by(() => {
		switch (kind) {
			case 'rainbow':
				return 'background: linear-gradient(90deg,#f00,#ff7f00,#ff0,#0f0,#00f,#8b00ff,#f00); background-size: 200% 100%;';
			case 'breathe':
			case 'pulse':
				return `background: radial-gradient(circle at 50% 60%, ${palette.length > 1 ? palette[0] : color}, transparent 75%);`;
			case 'gradient':
				return scroll
					? `background: linear-gradient(90deg, ${loopCss}); background-size: 200% 100%;`
					: `background: linear-gradient(90deg, ${paletteCss});`;
			case 'flow':
				return `background: linear-gradient(120deg, ${loopCss}, ${paletteCss}); background-size: 300% 300%;`;
			case 'fade':
				return `background: linear-gradient(90deg, ${loopCss}); background-size: 1000% 100%;`;
			case 'twinkle': {
				// A scatter of dots in the palette's colours.
				const dots = [
					[18, 30],
					[42, 70],
					[63, 25],
					[82, 60],
					[30, 85],
					[74, 88],
					[55, 50]
				]
					.map(
						([x, y], i) =>
							`radial-gradient(circle at ${x}% ${y}%, ${palette[i % palette.length] ?? '#fff'} 0 3px, transparent 6px)`
					)
					.join(', ');
				return `background: ${dots};`;
			}
			case 'comet':
				return `background: linear-gradient(90deg, transparent 20%, ${comet} 55%, transparent 57%); background-size: 200% 100%;`;
			case 'chase':
				return `background: repeating-linear-gradient(90deg, ${palette[0] ?? '#fff'} 0 8px, transparent 8px 24px); background-size: 48px 100%;`;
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
			gradient: scroll ? 'fx-slide' : '',
			flow: 'fx-drift',
			fade: 'fx-fade',
			twinkle: 'fx-twinkle',
			comet: 'fx-slide',
			chase: 'fx-chase',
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
		style="{style} --fx-duration: {duration}; animation-direction: {reverse
			? 'reverse'
			: 'normal'}; animation-play-state: {speed > 0 ? 'running' : 'paused'};"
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
	.fx-drift {
		animation: fx-drift calc(12s * var(--fx-duration)) ease-in-out infinite alternate;
	}
	.fx-fade {
		animation: fx-fade calc(9s * var(--fx-duration)) linear infinite;
	}
	.fx-twinkle {
		animation: fx-twinkle calc(2.5s * var(--fx-duration)) ease-in-out infinite alternate;
	}
	.fx-chase {
		animation: fx-chase calc(4s * var(--fx-duration)) linear infinite;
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
	@keyframes fx-drift {
		to {
			background-position: 100% 100%;
		}
	}
	@keyframes fx-fade {
		to {
			background-position: 100% 0;
		}
	}
	@keyframes fx-twinkle {
		to {
			opacity: 0.25;
		}
	}
	@keyframes fx-chase {
		to {
			background-position: 48px 0;
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.fx-slide,
		.fx-breathe,
		.fx-pulse,
		.fx-drift,
		.fx-fade,
		.fx-twinkle,
		.fx-chase {
			animation: none;
		}
	}
</style>
