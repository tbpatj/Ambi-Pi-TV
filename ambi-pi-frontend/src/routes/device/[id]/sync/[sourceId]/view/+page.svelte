<script lang="ts">
	/** View mapping: the wizard's review step, read-only. */
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { segmentsFromSource } from '$lib/calibration/mapping';
	import { createSyncSourceState } from '$lib/calibration/syncSourceState.svelte';
	import BreadCrumb from '$lib/components/layout/BreadCrumb.svelte';
	import ReviewSection from '$lib/components/pages/calibrate/ReviewSection.svelte';
	import { onMount } from 'svelte';

	const deviceId = $derived(page.params.id ?? '');
	const sourceId = $derived(page.params.sourceId ?? '');
	const sync = createSyncSourceState(() => ({ deviceId, sourceId }));
	const menu = $derived(`/device/${deviceId}/sync/${encodeURIComponent(sourceId)}`);
	const segments = $derived(segmentsFromSource(sync.source));

	onMount(() => void sync.load());
</script>

<div
	class="bg-background-light dark:bg-background-dark relative mx-auto flex min-h-screen w-full max-w-md flex-col"
>
	<BreadCrumb onBack={() => goto(menu)} title="View Mapping" />

	{#if sync.device && sync.source && sync.capture}
		<ReviewSection
			title="Mapping"
			capture={sync.capture}
			ledCount={sync.device.ledCount}
			{segments}
			onEdit={() => goto(`${menu}/mapping`)}
		/>
	{:else}
		<p class="px-6 py-12 text-center text-slate-500">
			{sync.loaded ? 'This mapping or its video input no longer exists.' : 'Loading…'}
		</p>
	{/if}
</div>
