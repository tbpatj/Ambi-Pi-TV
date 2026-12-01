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
			<h2
				class="font-display text-center text-[28px] leading-tight font-bold tracking-tight text-slate-900 dark:text-white"
			>
				Do you see a Blue LED right next to a White LED?
			</h2>
			<p class="mt-3 px-6 text-center text-sm text-slate-500 dark:text-slate-400">
				This helps your Raspberry Pi determine the orientation and density of your LED strip.
			</p>
		</div>
		<div class="mb-10 flex justify-center">
			<div
				class="relative flex aspect-video w-full max-w-[320px] items-center justify-center overflow-hidden rounded-xl border border-slate-200 bg-slate-100 shadow-xl dark:border-slate-700 dark:bg-slate-800"
			>
				<div class="flex gap-4">
					<div class="size-8 rounded-full bg-white shadow-[0_0_15px_rgba(255,255,255,0.8)]"></div>
					<div class="bg-primary size-8 rounded-full shadow-[0_0_15px_rgba(19,91,236,0.8)]"></div>
				</div>
				<div
					class="absolute bottom-3 text-[10px] font-bold tracking-widest text-slate-400 uppercase"
				>
					Reference Preview
				</div>
			</div>
		</div>
		{#if previewError}
			<p class="mb-4 text-center text-sm text-red-500">{previewError}</p>
		{/if}
		<div class="flex w-full justify-center">
			<div class="flex max-w-[480px] flex-1 flex-col items-stretch gap-4">
				<Button onclick={() => onSubmit(ledCount ?? 20)} loading={ledRequestLoading}
					>Yes, they are touching</Button
				>
				<Button onclick={handleNotTouch} variant="secondary" loading={ledRequestLoading}
					>No, they apart</Button
				>
				<Button onclick={handleNone} variant="outline" loading={ledRequestLoading}
					>I don't see a Blue LED</Button
				>
			</div>
		</div>
	</div>
	<div class="flex items-center justify-center gap-2 p-6 text-slate-400">
		<span class="material-symbols-outlined text-lg">info</span>
		<span
			class="hover:text-primary cursor-pointer text-xs font-medium tracking-wider uppercase transition-colors"
			>How does indexing work?</span
		>
	</div>
	<div class="h-8 bg-transparent"></div>
</div>
