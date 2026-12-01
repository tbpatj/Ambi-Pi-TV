<script lang="ts">
	import Button from '$lib/components/input/Button.svelte';
	import { explicitEffect } from '$lib/utils/svelte.svelte';

	interface Props {
		ip: string;
		pin: number;
		initialLedCount?: number;
		onPreview: (ledCount: number) => Promise<void>;
		onSubmit: (ledCount: number) => void;
	}

	let { initialLedCount, onPreview, onSubmit }: Props = $props();
	const handleNotTouch = () => {
		if (ledCount && ledCount > 0) {
			ledCount -= 1;
		}
	};

	const handleNone = () => {
		if (ledCount) {
			ledCount += 1;
		}
	};

	let ledRequestLoading = $state(false);
	let previewError = $state('');
	let ledCount = $state<number | null>(initialLedCount ?? 20);
	let timeoutId: ReturnType<typeof setTimeout> | null = null;

	const syncPreview = async (count: number) => {
		ledRequestLoading = true;
		previewError = '';
		try {
			await onPreview(count);
		} catch (error) {
			previewError = error instanceof Error ? error.message : 'Failed to update LEDs';
		} finally {
			ledRequestLoading = false;
		}
	};

	explicitEffect(
		() => {
			if (ledCount !== null && ledCount > 0) {
				if (timeoutId !== null) {
					clearTimeout(timeoutId);
				}
				ledRequestLoading = true;
				const count = ledCount;
				timeoutId = setTimeout(() => {
					timeoutId = null;
					void syncPreview(count);
				}, 300);
			}
		},
		() => [ledCount]
	);
</script>

<div class="relative flex w-full flex-col overflow-x-hidden">
	<div class="flex flex-1 flex-col justify-center px-4 py-8">
		<div class="mb-8">
			<h1 class="text-center text-2xl leading-tight font-bold text-white">
				Do you see a blue LED right next to a white LED?
			</h1>
			<p class="mt-2 px-6 text-center text-sm leading-relaxed text-slate-400">
				This helps your Raspberry Pi determine the orientation and density of your LED strip.
			</p>
		</div>
		<div class="mb-10 flex justify-center">
			<div
				class="relative flex aspect-video w-full max-w-[320px] items-center justify-center overflow-hidden rounded-2xl bg-black ring-1 ring-white/10"
			>
				<div class="flex gap-4">
					<div class="size-8 rounded-full bg-white shadow-[0_0_15px_rgba(255,255,255,0.8)]"></div>
					<div class="bg-primary size-8 rounded-full shadow-[0_0_15px_rgba(19,91,236,0.8)]"></div>
				</div>
				<div class="absolute bottom-3 text-[11px] font-medium text-slate-500">What to look for</div>
			</div>
		</div>
		{#if previewError}
			<p class="mb-4 text-center text-sm text-red-400">{previewError}</p>
		{/if}
		<div class="flex w-full justify-center">
			<div class="flex max-w-[480px] flex-1 flex-col items-stretch gap-3">
				<Button onclick={() => onSubmit(ledCount ?? 20)} loading={ledRequestLoading}
					>Yes, they are touching</Button
				>
				<Button onclick={handleNotTouch} variant="secondary" loading={ledRequestLoading}
					>No, they’re apart</Button
				>
				<Button onclick={handleNone} variant="outline" loading={ledRequestLoading}
					>I don't see a blue LED</Button
				>
			</div>
		</div>
	</div>
	<div class="flex items-center justify-center gap-1.5 p-6 text-slate-500">
		<span class="material-symbols-outlined text-[16px]! leading-none">info</span>
		<span class="text-xs"
			>The white LED is the last one on the strip; the blue LED is the one before it.</span
		>
	</div>
</div>
