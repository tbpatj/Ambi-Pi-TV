<script lang="ts">
	/** Configure mapping: the wizard's TV mapping step, saving straight back to this source. */
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { segmentsFromSource, type Segment } from '$lib/calibration/mapping';
	import { saveSyncSource } from '$lib/calibration/sources';
	import { createSyncSourceState } from '$lib/calibration/syncSourceState.svelte';
	import BreadCrumb from '$lib/components/layout/BreadCrumb.svelte';
	import TvMappingSection from '$lib/components/pages/calibrate/TvMappingSection.svelte';
	import { onMount } from 'svelte';

	const deviceId = $derived(page.params.id ?? '');
	const sourceId = $derived(page.params.sourceId ?? '');
	const sync = createSyncSourceState(() => ({ deviceId, sourceId }));
	const menu = $derived(`/device/${deviceId}/sync/${encodeURIComponent(sourceId)}`);

	let segments = $state<Segment[]>([]);
	let seeded = false;
	let saving = $state(false);
	let saveError = $state('');

	onMount(() => void sync.load());

	// Seed the editor once, from the saved mapping.
	$effect(() => {
		if (seeded || !sync.source) return;
		seeded = true;
		segments = segmentsFromSource(sync.source);
	});

	const save = async () => {
		if (!sync.device || !sync.source?.capture_id) return;
		saving = true;
		saveError = '';
		try {
			await saveSyncSource(sync.device, {
				id: sourceId,
				captureId: sync.source.capture_id,
				segments
			});
			goto(menu);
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
	<BreadCrumb onBack={() => goto(menu)} title="Configure Mapping" />

	{#if sync.device && sync.source && sync.capture}
		<TvMappingSection
			device={sync.device}
			capture={sync.capture}
			bind:segments
			onContinue={save}
			continueLabel="Save mapping"
			continueIcon="save"
			busy={saving}
			error={saveError}
		/>
	{:else if sync.loaded && sync.source}
		<p class="px-6 py-12 text-center text-slate-500">
			Video input <span class="font-mono">{sync.source.capture_id}</span> isn't configured on the
			server. Pick another one from <a href="{menu}/input" class="text-primary">Select source</a>.
		</p>
	{:else}
		<p class="px-6 py-12 text-center text-slate-500">
			{sync.loaded ? 'This mapping no longer exists.' : 'Loading…'}
		</p>
	{/if}
</div>
