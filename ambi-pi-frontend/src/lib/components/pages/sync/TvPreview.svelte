<script lang="ts">
	/**
	 * TV preview at the top of a mapping's menu.
	 *
	 * PLACEHOLDER: today this only draws a black screen with a soft neutral glow.
	 * It is laid out so two live layers can be dropped in later:
	 *
	 *  1. LED glow (the "ambient" ring around the TV)
	 *     The glow outside the screen should show what the strip is rendering
	 *     right now, placed where each LED sits on the TV. Plan:
	 *       - Poll or stream the strip's current pixels from the backend
	 *         (needs a new endpoint, e.g. GET /devices/:id/pixels, or a
	 *         WebSocket that pushes frames).
	 *       - Use `mapping` (the edge mappings) to turn each LED index back into
	 *         a position along a TV edge: led_start sits at edge_start and
	 *         led_end at edge_end, so interpolate between them.
	 *       - Paint those colours in the `.glow` layer below, e.g. one blurred
	 *         blob per LED or a per-edge linear-gradient, so the ring looks like
	 *         the strip on the wall.
	 *
	 *  2. Video stream (inside the screen)
	 *     For debugging, the screen area should be able to show the capture's
	 *     camera/HDMI feed so we can check the input is framed and decoded
	 *     correctly. Plan:
	 *       - Add an MJPEG or WebSocket frame endpoint on the backend for the
	 *         capture (`captureId`), downscaled to keep it cheap.
	 *       - Render it in the `.screen` element (an <img> for MJPEG or a
	 *         <canvas> for pushed frames), with an overlay of the sampled edge
	 *         regions to compare against what the LEDs show.
	 */
	import type { AspectRatio, EdgeMapping } from '$lib/types/ledDevice';
	import type { Snippet } from 'svelte';

	interface Props {
		/** Video input feeding this mapping; for the future video stream. */
		captureId?: string | null;
		/** The mapping's zones; for placing LED colours around the TV later. */
		mapping?: EdgeMapping[];
		/** Whether this mapping is the one currently driving the strip. */
		active?: boolean;
		/** The input's picture shape; outlines the sampled area on the screen. */
		aspect?: AspectRatio | null;
		/** Small control in the screen's top-right corner (e.g. aspect picker). */
		corner?: Snippet;
	}

	let { captureId = null, mapping = [], active = false, aspect = null, corner }: Props = $props();

	/**
	 * The sampled area as insets (%) of the 16:9 screen, assuming the input
	 * frame is 16:9 like an HDMI capture. Mirrors the server's picture_inset.
	 */
	const SCREEN = 16 / 9;
	const area = $derived.by(() => {
		if (!aspect || aspect.width <= 0 || aspect.height <= 0) return null;
		const target = aspect.width / aspect.height;
		if (Math.abs(target - SCREEN) < 0.005) return null;
		return target > SCREEN
			? { x: 0, y: ((1 - SCREEN / target) / 2) * 100 }
			: { x: ((1 - target / SCREEN) / 2) * 100, y: 0 };
	});
</script>

<div class="relative mx-auto w-full max-w-sm px-6 pt-4 pb-8">
	<!-- LED glow layer (placeholder). Replace the static shadow with the live
	     strip output mapped around the TV edges; see the notes above. -->
	<div
		class="glow pointer-events-none absolute inset-x-6 top-4 bottom-8 rounded-xl transition-opacity {active
			? 'opacity-100'
			: 'opacity-40'}"
		style="box-shadow: 0 0 40px 6px rgb(19 91 236 / 0.35), 0 0 90px 18px rgb(6 182 212 / 0.15);"
		aria-hidden="true"
	></div>

	<!-- Screen (placeholder). Future: the capture's live video for debugging. -->
	<div
		class="screen relative flex aspect-video w-full flex-col items-center justify-center overflow-hidden rounded-xl bg-black ring-1 ring-white/10"
	>
		{#if area}
			<!-- The part of the frame the server samples for this aspect ratio. -->
			<div
				class="pointer-events-none absolute rounded-sm border border-dashed border-white/20"
				style="inset: {area.y}% {area.x}%;"
				aria-hidden="true"
			></div>
		{/if}
		{#if corner}
			<div class="absolute top-2 right-2">{@render corner()}</div>
		{/if}
		<span class="material-symbols-outlined text-[28px]! text-slate-600">tv</span>
		<p class="mt-1 text-[11px] font-medium text-slate-500">Live preview coming soon</p>
		{#if captureId}
			<p class="mt-0.5 font-mono text-[10px] text-slate-600">
				{captureId} · {mapping.length}
				{mapping.length === 1 ? 'zone' : 'zones'}
			</p>
		{/if}
	</div>
</div>
