<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { deleteSyncSource } from '$lib/calibration/sources';
	import { createSyncSourceState } from '$lib/calibration/syncSourceState.svelte';
	import BreadCrumb from '$lib/components/layout/BreadCrumb.svelte';
	import TvPreview from '$lib/components/pages/sync/TvPreview.svelte';
	import { onMount } from 'svelte';

	const deviceId = $derived(page.params.id ?? '');
	const sourceId = $derived(page.params.sourceId ?? '');
	const sync = createSyncSourceState(() => ({ deviceId, sourceId }));
	onMount(() => void sync.load());

	const active = $derived(
		sync.device?.selectedSource === sourceId && sync.device?.controlMode === 'follow'
	);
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
		}
	]);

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
		<TvPreview captureId={sync.source.capture_id} mapping={sync.source.edge_mappings} {active} />

		<div class="flex items-center justify-between px-4 pb-4">
			<div class="min-w-0">
				<h1 class="truncate text-xl font-bold text-white">{sync.source.capture_id}</h1>
				<p class="truncate font-mono text-[11px] text-slate-500">{sourceId}</p>
			</div>
			<span
				class="flex shrink-0 items-center gap-1.5 rounded-full px-2.5 py-1 text-xs font-medium {active
					? 'bg-emerald-500/10 text-emerald-300'
					: 'bg-slate-800 text-slate-400'}"
			>
				<span class="size-1.5 rounded-full {active ? 'bg-emerald-400' : 'bg-slate-500'}"></span>
				{active ? 'Syncing' : 'Not active'}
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
