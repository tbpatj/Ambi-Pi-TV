<script lang="ts">
	/** App-wide settings. For now: the software update page. */
	import { goto } from '$app/navigation';
	import { getUpdateStatus, type UpdateStatus } from '$lib/api';
	import BreadCrumb from '$lib/components/layout/BreadCrumb.svelte';
	import SettingRow from '$lib/components/layout/SettingRow.svelte';
	import { onMount } from 'svelte';

	let status = $state<UpdateStatus | null>(null);

	onMount(() => {
		getUpdateStatus()
			.then((s) => (status = s))
			.catch(() => {});
	});
</script>

<div class="bg-background-dark relative mx-auto flex min-h-screen w-full max-w-md flex-col">
	<BreadCrumb onBack={() => goto('/')} title="Settings" />
	<main class="flex flex-1 flex-col gap-6 px-4 pb-8">
		<section>
			<h2 class="px-1 pb-2 text-xs font-semibold tracking-wider text-slate-500 uppercase">
				System
			</h2>
			<div class="overflow-hidden rounded-2xl bg-slate-900/80">
				<SettingRow
					icon="system_update"
					label="Software update"
					detail={status ? `Version ${status.version}` : 'Check for a newer version'}
					href="/settings/updates"
				/>
			</div>
		</section>
	</main>
</div>
