<script lang="ts">
	import Button from '$lib/components/input/Button.svelte';
	import Input from '$lib/components/input/Input.svelte';
	import InputWrapper from '$lib/components/input/InputWrapper.svelte';
	import { explicitEffect } from '$lib/utils/svelte.svelte';

	interface Props {
		ip: string;
		pin: number;
		initialLedCount?: number;
		onPreview: (ledCount: number) => Promise<void>;
		onSubmit: (ledCount: number) => void;
		onFinish: (ledCount: number) => void;
	}

	let { initialLedCount, onPreview, onSubmit, onFinish }: Props = $props();

	let ledRequestLoading = $state(false);
	let previewError = $state('');
	let ledCount = $state<number | null>(initialLedCount ?? 20);
	let timeoutId: ReturnType<typeof setTimeout> | null = null;

	const handleGlowing = () => {
		if (ledCount === null) return;
		onSubmit(ledCount);
	};

	const handleNotGlowing = () => {
		if (ledCount === null) ledCount = 10;
		ledCount = ledCount + 20;
	};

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

<!-- <InputWrapper
				collapsable={true}
				label="LED Count (optional)"
				subtext="Total number of LEDs connected to the controller"
			>
				<Input icon="straighten" placeholder="e.g. 60" type="number" />
			</InputWrapper> -->

<!-- Progress Bar -->
<main class="flex flex-1 flex-col px-4 pb-8">
	<!-- TV with the strip lit white behind it -->
	<div class="relative mx-auto mt-6 mb-10 w-full max-w-[280px]">
		<div
			class="pointer-events-none absolute inset-0 rounded-xl"
			style="box-shadow: 0 0 40px 8px rgb(255 255 255 / 0.25), 0 0 90px 20px rgb(255 255 255 / 0.08);"
			aria-hidden="true"
		></div>
		<div
			class="relative flex aspect-video w-full flex-col items-center justify-center rounded-xl bg-black ring-1 ring-white/10"
		>
			<span class="material-symbols-outlined text-[36px]! text-slate-600">tv</span>
			<div class="mt-2 flex gap-1" aria-hidden="true">
				<div class="size-1.5 animate-pulse rounded-full bg-white/70"></div>
				<div class="size-1.5 animate-pulse rounded-full bg-white/70 delay-75"></div>
				<div class="size-1.5 animate-pulse rounded-full bg-white/70 delay-150"></div>
			</div>
		</div>
	</div>
	<!-- Headline -->
	<h1 class="pb-2 text-center text-2xl leading-tight font-bold text-white">
		Are all your LEDs lit up?
	</h1>
	<!-- Body Text -->
	<p class="mx-auto max-w-xs pb-8 text-center text-sm leading-relaxed text-slate-400">
		Your Raspberry Pi has sent a signal to illuminate the entire strip. Look behind your TV now.
	</p>
	<!-- Button Group -->
	{#if previewError}
		<p class="mb-4 text-center text-sm text-red-400">{previewError}</p>
	{/if}
	<div class="mb-10 flex flex-col gap-3">
		<Button onclick={handleGlowing} loading={ledRequestLoading} variant="primary"
			>Yes, all are glowing</Button
		>
		<Button onclick={handleNotGlowing} loading={ledRequestLoading} variant="secondary"
			>No, some are dark</Button
		>
	</div>
	<!-- Manual Input Section -->
	<div class="mt-auto rounded-2xl bg-slate-900/80 p-4">
		<div class="flex flex-col gap-4">
			<InputWrapper label="Manual LED count" collapsable subtext="">
				<div class="flex flex-col gap-4">
					<Input
						bind:value={ledCount}
						type="number"
						placeholder="Enter total LEDs (e.g. 60)"
						icon="straighten"
					/>
					<Button
						onclick={() => onFinish(ledCount ?? 10)}
						loading={ledRequestLoading}
						disabled={ledCount === null || ledCount <= 0 || ledRequestLoading}>All are lit</Button
					>
				</div>
			</InputWrapper>
		</div>
	</div>
</main>
