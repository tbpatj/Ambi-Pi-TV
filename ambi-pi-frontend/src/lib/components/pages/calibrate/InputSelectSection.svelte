<script lang="ts">
	import Spinner from '$lib/components/layout/loaders/Spinner.svelte';
	import { STATUS_STYLES, captureStatus } from '$lib/calibration/status';
	import { isUsbLink } from '$lib/capture/inputs';
	import type { CaptureView } from '$lib/types/ledDevice';

	interface Props {
		captures: CaptureView[];
		loading: boolean;
		error: string;
		selectedId: string | null;
		onSelect: (capture: CaptureView) => void;
		onRetry: () => void;
	}

	let { captures, loading, error, selectedId, onSelect, onRetry }: Props = $props();

	const sampleCount = (c: CaptureView) =>
		2 * c.processor.iterations.x + 2 * c.processor.iterations.y;
</script>

<main class="flex flex-1 flex-col px-4 pb-8">
	<h1 class="pt-2 pb-2 text-2xl leading-tight font-bold tracking-tight text-white">
		Choose a video input
	</h1>
	<p class="pb-6 text-sm leading-relaxed text-slate-400">
		Pick the camera or HDMI capture that sees your TV. Its processed screen edges are what get
		mapped onto this LED strip.
	</p>

	{#if loading}
		<div class="flex flex-1 items-center justify-center py-16">
			<Spinner color="primary" width="32px" height="32px" lineWidth="3px" />
		</div>
	{:else if error}
		<div class="rounded-2xl border border-red-500/30 bg-red-500/10 p-5 text-center">
			<p class="text-sm text-red-300">{error}</p>
			<button
				type="button"
				onclick={onRetry}
				class="mt-3 rounded-lg bg-slate-800 px-3 py-1.5 text-xs font-medium text-slate-200 hover:bg-slate-700"
			>
				Try again
			</button>
		</div>
	{:else if captures.length === 0}
		<div class="flex flex-col items-center rounded-2xl bg-slate-900/70 p-8 text-center">
			<span class="material-symbols-outlined mb-3 text-4xl text-slate-500">videocam_off</span>
			<p class="text-base font-semibold text-white">No video inputs set up</p>
			<p class="mt-1 text-sm text-slate-400">
				Add a capture to the server's <code class="text-slate-300">config.json</code> (under
				<code class="text-slate-300">captures</code>) and restart it.
			</p>
		</div>
	{:else}
		<div class="flex flex-col gap-3">
			{#each captures as capture (capture.id)}
				{@const selected = capture.id === selectedId}
				{@const status = captureStatus(capture)}
				<button
					type="button"
					onclick={() => onSelect(capture)}
					class="flex w-full items-center gap-4 rounded-2xl p-4 text-left transition-all active:scale-[0.99] {selected
						? 'bg-primary/15 ring-primary ring-2'
						: 'bg-slate-900/80 hover:bg-slate-900'}"
				>
					<div
						class="flex size-12 shrink-0 items-center justify-center rounded-xl {status.tone ===
						'live'
							? 'bg-primary/20 text-primary'
							: 'bg-slate-800 text-slate-500'}"
					>
						<span class="material-symbols-outlined text-[24px]!">
							{isUsbLink(capture)
								? 'computer'
								: status.tone === 'live'
									? 'videocam'
									: 'videocam_off'}
						</span>
					</div>
					<div class="min-w-0 flex-1">
						<div class="flex items-center gap-2">
							<p class="truncate text-base font-semibold text-white">{capture.id}</p>
							<span
								class="flex shrink-0 items-center gap-1 rounded-full px-2 py-0.5 text-[10px] font-bold uppercase {STATUS_STYLES[
									status.tone
								].box}"
							>
								<span
									class="size-1.5 rounded-full {STATUS_STYLES[status.tone].dot} {status.tone ===
									'live'
										? 'animate-pulse'
										: ''}"
								></span>
								{status.label}
							</span>
						</div>
						<p class="mt-0.5 truncate text-xs text-slate-400">
							{#if status.detail && status.tone !== 'live'}{status.detail} ·{/if}
							{isUsbLink(capture) ? 'Computer over USB' : `Camera ${capture.camera_index}`} · {capture.fps}
							fps · {sampleCount(capture)} edge samples
						</p>
					</div>
					<span class="material-symbols-outlined text-slate-500">chevron_right</span>
				</button>
			{/each}
		</div>
		{#if captures.some((c) => !c.live)}
			<p class="mt-4 text-xs text-slate-500">
				Idle or offline inputs can still be mapped; the camera starts once a device syncs from it.
			</p>
		{/if}
	{/if}
</main>
