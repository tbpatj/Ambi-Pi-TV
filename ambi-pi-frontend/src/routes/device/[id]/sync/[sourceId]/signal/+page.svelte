<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { createSyncSourceState } from '$lib/calibration/syncSourceState.svelte';
	import BreadCrumb from '$lib/components/layout/BreadCrumb.svelte';
	import SignalDetectionPanel from '$lib/components/pages/input/SignalDetectionPanel.svelte';
	import { onMount } from 'svelte';

	const deviceId = $derived(page.params.id ?? '');
	const sourceId = $derived(page.params.sourceId ?? '');
	const sync = createSyncSourceState(() => ({ deviceId, sourceId }));

	onMount(() => void sync.load());
</script>

<div class="bg-background-dark relative mx-auto flex min-h-screen w-full max-w-md flex-col">
	<BreadCrumb
		onBack={() => goto(`/device/${deviceId}/sync/${encodeURIComponent(sourceId)}`)}
		title="No-signal detection"
	/>

	{#if !sync.source?.capture_id}
		<p class="px-6 py-12 text-center text-slate-500">
			{sync.loaded ? 'This mapping no longer exists.' : 'Loading…'}
		</p>
	{:else}
		{#key sync.source.capture_id}
			<SignalDetectionPanel captureId={sync.source.capture_id} />
		{/key}
	{/if}
</div>
