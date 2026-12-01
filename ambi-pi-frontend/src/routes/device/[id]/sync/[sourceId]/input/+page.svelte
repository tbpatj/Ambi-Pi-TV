<script lang="ts">
	/** Select source: the wizard's input step, re-pointing this mapping at another input. */
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { setSyncSourceInput } from '$lib/calibration/sources';
	import { createSyncSourceState } from '$lib/calibration/syncSourceState.svelte';
	import BreadCrumb from '$lib/components/layout/BreadCrumb.svelte';
	import InputSelectSection from '$lib/components/pages/calibrate/InputSelectSection.svelte';
	import type { CaptureView } from '$lib/types/ledDevice';
	import { onMount } from 'svelte';

	const deviceId = $derived(page.params.id ?? '');
	const sourceId = $derived(page.params.sourceId ?? '');
	const sync = createSyncSourceState(() => ({ deviceId, sourceId }));
	const menu = $derived(`/device/${deviceId}/sync/${encodeURIComponent(sourceId)}`);

	let saveError = $state('');

	onMount(() => void sync.load());

	const choose = async (capture: CaptureView) => {
		if (!sync.device || !sync.source) return;
		if (capture.id === sync.source.capture_id) {
			goto(menu);
			return;
		}
		saveError = '';
		try {
			// Zones are stored as fractions of each edge, so they carry over as-is.
			await setSyncSourceInput(sync.device, sourceId, capture.id);
			goto(menu);
		} catch (error) {
			saveError = error instanceof Error ? error.message : 'Could not change the video input';
		}
	};
</script>

<div
	class="bg-background-light dark:bg-background-dark relative mx-auto flex min-h-screen w-full max-w-md flex-col"
>
	<BreadCrumb onBack={() => goto(menu)} title="Select Source" />

	{#if sync.source}
		{#if saveError}
			<p class="px-4 pb-2 text-center text-sm text-red-400">{saveError}</p>
		{/if}
		<InputSelectSection
			captures={sync.captures}
			loading={sync.capturesLoading}
			error={sync.capturesError}
			selectedId={sync.source.capture_id ?? null}
			onSelect={choose}
			onRetry={sync.loadCaptures}
		/>
	{:else}
		<p class="px-6 py-12 text-center text-slate-500">
			{sync.loaded ? 'This mapping no longer exists.' : 'Loading…'}
		</p>
	{/if}
</div>
