<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { listCaptures } from '$lib/api';
	import { segmentsFromSource, type Segment } from '$lib/calibration/mapping';
	import { saveSyncSource } from '$lib/calibration/sources';
	import BreadCrumb from '$lib/components/layout/BreadCrumb.svelte';
	import ProgressBar from '$lib/components/layout/ProgressBar.svelte';
	import InputSelectSection from '$lib/components/pages/calibrate/InputSelectSection.svelte';
	import ReviewSection from '$lib/components/pages/calibrate/ReviewSection.svelte';
	import TvMappingSection from '$lib/components/pages/calibrate/TvMappingSection.svelte';
	import { deviceStore } from '$lib/stores/deviceStore';
	import type { CaptureView, SourceConfig } from '$lib/types/ledDevice';
	import { onMount } from 'svelte';

	const STEPS = ['Video Input', 'TV Mapping', 'Review'] as const;

	const deviceId = $derived(page.params.id ?? '');
	const device = $derived($deviceStore.ledDevices[deviceId]);

	let step = $state(1);
	let captures = $state<CaptureView[]>([]);
	let capturesLoading = $state(true);
	let capturesError = $state('');
	let capture = $state<CaptureView | null>(null);
	let segments = $state<Segment[]>([]);
	let saving = $state(false);
	let saveError = $state('');

	// ?new=1 always creates another mapping (a second input, or a second layout
	// for the same input). Otherwise picking an input edits whatever mapping
	// that input already has. Editing one specific mapping lives under
	// /device/[id]/sync/[sourceId].
	const creatingNew = page.url.searchParams.has('new');

	/** The source this wizard run saves over, if any. */
	const existingSource = (captureId: string): SourceConfig | undefined => {
		if (creatingNew || !device) return undefined;
		return device.sources.find((s) => s.type === 'capture' && s.capture_id === captureId);
	};

	const loadCaptures = async () => {
		capturesLoading = true;
		capturesError = '';
		try {
			captures = await listCaptures();
		} catch (error) {
			capturesError = error instanceof Error ? error.message : 'Could not load video inputs';
		} finally {
			capturesLoading = false;
		}
	};

	onMount(() => {
		void loadCaptures();
		if (!device) void deviceStore.refresh();
	});

	const selectCapture = (next: CaptureView) => {
		if (capture?.id !== next.id) {
			// Start from what's saved for this input, so recalibrating is an edit.
			segments = segmentsFromSource(existingSource(next.id));
		}
		capture = next;
		step = 2;
	};

	const handleBack = () => {
		if (step > 1) step -= 1;
		else goto(`/device/${deviceId}`);
	};

	const save = async () => {
		if (!device || !capture) return;
		saving = true;
		saveError = '';
		try {
			await saveSyncSource(device, {
				id: existingSource(capture.id)?.id,
				captureId: capture.id,
				segments,
				select: true
			});
			goto(`/device/${device.id}`);
		} catch (error) {
			saveError = error instanceof Error ? error.message : 'Could not save the mapping';
		} finally {
			saving = false;
		}
	};
</script>

<div
	class="bg-background-light dark:bg-background-dark relative mx-auto flex min-h-screen w-full max-w-md flex-col"
>
	<BreadCrumb onBack={handleBack} title="Calibrate TV Screen" />
	<ProgressBar currentStep={step} totalSteps={STEPS.length} stepLabel={STEPS[step - 1]} />

	{#if !device}
		<p class="px-6 py-12 text-center text-slate-500">
			{$deviceStore.devices.length ? 'This device was not found on the server.' : 'Loading…'}
		</p>
	{:else if step === 1}
		<InputSelectSection
			{captures}
			loading={capturesLoading}
			error={capturesError}
			selectedId={capture?.id ?? null}
			onSelect={selectCapture}
			onRetry={loadCaptures}
		/>
	{:else if step === 2 && capture}
		<TvMappingSection {device} {capture} bind:segments onContinue={() => (step = 3)} />
	{:else if step === 3 && capture}
		<ReviewSection
			{capture}
			ledCount={device.ledCount}
			{segments}
			{saving}
			error={saveError}
			onSave={save}
			onEdit={() => (step = 2)}
		/>
	{/if}
</div>
