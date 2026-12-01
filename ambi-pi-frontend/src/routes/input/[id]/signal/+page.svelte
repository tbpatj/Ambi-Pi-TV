<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import BreadCrumb from '$lib/components/layout/BreadCrumb.svelte';
	import SignalDetectionPanel from '$lib/components/pages/input/SignalDetectionPanel.svelte';

	const captureId = $derived(page.params.id ?? '');
</script>

<div class="bg-background-dark relative mx-auto flex min-h-screen w-full max-w-md flex-col">
	<BreadCrumb
		onBack={() => goto(`/input/${encodeURIComponent(captureId)}`)}
		title="No-signal detection"
	/>
	{#key captureId}
		<SignalDetectionPanel {captureId} />
	{/key}
</div>
