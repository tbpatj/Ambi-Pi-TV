<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { deleteSyncSource } from '$lib/calibration/sources';
	import { STATUS_STYLES, mappingStatus } from '$lib/calibration/status';
	import { createSyncSourceState } from '$lib/calibration/syncSourceState.svelte';
	import BreadCrumb from '$lib/components/layout/BreadCrumb.svelte';
	import SettingRow from '$lib/components/layout/SettingRow.svelte';
	import AspectRatioSelect from '$lib/components/pages/input/AspectRatioSelect.svelte';
	import TvPreview from '$lib/components/pages/sync/TvPreview.svelte';
	import { deviceStore } from '$lib/stores/deviceStore';
	import { onMount } from 'svelte';

	const deviceId = $derived(page.params.id ?? '');
	const sourceId = $derived(page.params.sourceId ?? '');
	const sync = createSyncSourceState(() => ({ deviceId, sourceId }));

	// Playback (syncing / no video / auto-off) changes on its own, so refresh
	// every few seconds while the page is visible.
	onMount(() => {
		void sync.load();
		const timer = setInterval(() => {
			if (!document.hidden) void deviceStore.refresh().catch(() => {});
		}, 3000);
		return () => clearInterval(timer);
	});

	/** Syncing only when this mapping is selected AND there's video. */
	const status = $derived(mappingStatus(sync.device, sourceId));
	const active = $derived(status.tone === 'live');
	const base = $derived(`/device/${deviceId}/sync/${encodeURIComponent(sourceId)}`);

	const items = $derived([
		{
			icon: 'tune',
			label: 'Configure mapping',
			detail: 'Adjust the zones on each edge',
			href: `${base}/mapping`
		},
		{
			icon: 'visibility',
			label: 'View mapping',
			detail: 'Every edge and LED range',
			href: `${base}/view`
		},
		{
			icon: 'videocam',
			label: 'Select source',
			detail: `Video input: ${sync.source?.capture_id ?? '—'}`,
			href: `${base}/input`
		},
		{
			icon: 'signal_disconnected',
			label: 'No-signal detection',
			detail: 'When to treat the input as off',
			href: `${base}/signal`
		}
	]);

	// Smoothing applies to TV sync on this strip (the server only smooths
	// capture frames). The slider keeps a local value while dragging.
	let smoothingDraft = $state(0);
	let draggingSmoothing = false;
	let savingSmoothing = $state(false);
	let smoothingError = $state('');
	$effect(() => {
		const smoothing = sync.device?.smoothing;
		if (smoothing !== undefined && !draggingSmoothing) smoothingDraft = smoothing;
	});
	const commitSmoothing = async () => {
		draggingSmoothing = false;
		const device = sync.device;
		if (!device || smoothingDraft === device.smoothing) return;
		savingSmoothing = true;
		smoothingError = '';
		try {
			await deviceStore.patch(device.id, { smoothing: smoothingDraft });
		} catch (error) {
			smoothingError = error instanceof Error ? error.message : 'Could not save';
			smoothingDraft = device.smoothing;
		} finally {
			savingSmoothing = false;
		}
	};

	// Delete asks for a second tap instead of a modal.
	let confirmingDelete = $state(false);
	let deleting = $state(false);
	let deleteError = $state('');

	const onDelete = async () => {
		if (!sync.device) return;
		if (!confirmingDelete) {
			confirmingDelete = true;
			return;
		}
		deleting = true;
		deleteError = '';
		try {
			await deleteSyncSource(sync.device, sourceId);
			goto(`/device/${deviceId}`);
		} catch (error) {
			deleteError = error instanceof Error ? error.message : 'Could not delete the mapping';
			deleting = false;
		}
	};
</script>

<div
	class="bg-background-light dark:bg-background-dark relative mx-auto flex min-h-screen w-full max-w-md flex-col"
>
	<BreadCrumb onBack={() => goto(`/device/${deviceId}`)} title="TV Mapping" />

	{#if !sync.source}
		<p class="px-6 py-12 text-center text-slate-500">
			{sync.loaded ? 'This mapping no longer exists.' : 'Loading…'}
		</p>
	{:else}
		<TvPreview
			captureId={sync.source.capture_id}
			mapping={sync.source.edge_mappings}
			{active}
			aspect={sync.capture?.processor.aspect_ratio}
		>
			{#snippet corner()}
				{#if sync.capture}
					<AspectRatioSelect capture={sync.capture} onSaved={() => void sync.loadCaptures()} />
				{/if}
			{/snippet}
		</TvPreview>

		<div class="flex items-center justify-between px-4 pb-4">
			<div class="min-w-0">
				<h1 class="truncate text-xl font-bold text-white">{sync.source.capture_id}</h1>
				<p class="truncate font-mono text-[11px] text-slate-500">{sourceId}</p>
			</div>
			<span
				class="flex shrink-0 items-center gap-1.5 rounded-full px-2.5 py-1 text-xs font-medium {STATUS_STYLES[
					status.tone
				].box}"
			>
				<span class="size-1.5 rounded-full {STATUS_STYLES[status.tone].dot}"></span>
				{status.label}
			</span>
		</div>

		<nav class="flex flex-1 flex-col px-4 pb-8" aria-label="Mapping options">
			<div class="overflow-hidden rounded-2xl bg-slate-900/80">
				{#each items as item, i (item.href)}
					<a
						href={item.href}
						class="flex items-center gap-3 px-4 py-3.5 transition-colors hover:bg-white/5 {i > 0
							? 'border-t border-white/5'
							: ''}"
					>
						<span
							class="bg-primary/15 flex size-9 shrink-0 items-center justify-center rounded-lg text-blue-300"
						>
							<span class="material-symbols-outlined text-[20px]!">{item.icon}</span>
						</span>
						<span class="min-w-0 flex-1">
							<span class="block text-sm font-semibold text-white">{item.label}</span>
							<span class="block truncate text-xs text-slate-400">{item.detail}</span>
						</span>
						<span class="material-symbols-outlined text-[20px]! text-slate-500">chevron_right</span>
					</a>
				{/each}
			</div>

			<div class="mt-3 overflow-hidden rounded-2xl bg-slate-900/80">
				<SettingRow
					icon="blur_linear"
					label="Smoothing"
					detail="Eases sudden colour changes"
					error={smoothingError}
				>
					<span class="font-mono text-sm text-slate-400"
						>{smoothingDraft === 0 ? 'Off' : smoothingDraft.toFixed(2)}</span
					>
				</SettingRow>
				<div class="px-4 pb-3.5">
					<input
						type="range"
						min="0"
						max="0.9"
						step="0.05"
						bind:value={smoothingDraft}
						oninput={() => (draggingSmoothing = true)}
						onchange={commitSmoothing}
						disabled={savingSmoothing}
						aria-label="Smoothing"
						class="accent-primary h-2 w-full"
					/>
				</div>
			</div>

			<div class="mt-auto pt-8">
				{#if deleteError}
					<p class="mb-2 text-center text-sm text-red-400">{deleteError}</p>
				{/if}
				<button
					type="button"
					onclick={onDelete}
					disabled={deleting}
					class="flex w-full items-center justify-center gap-2 rounded-xl px-4 py-3.5 text-sm font-semibold transition-colors disabled:opacity-60 {confirmingDelete
						? 'bg-red-600 text-white hover:bg-red-500'
						: 'bg-red-500/10 text-red-400 hover:bg-red-500/20'}"
				>
					<span class="material-symbols-outlined text-[20px]!">delete</span>
					{#if deleting}
						Deleting…
					{:else if confirmingDelete}
						Tap again to delete
					{:else}
						Delete mapping
					{/if}
				</button>
				{#if confirmingDelete && !deleting}
					<button
						type="button"
						onclick={() => (confirmingDelete = false)}
						class="mt-2 w-full py-2 text-xs text-slate-400 hover:text-white"
					>
						Cancel
					</button>
				{/if}
			</div>
		</nav>
	{/if}
</div>
