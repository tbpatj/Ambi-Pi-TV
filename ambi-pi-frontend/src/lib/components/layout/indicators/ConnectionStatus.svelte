<script lang="ts">
	interface Props {
		connected: 'connected' | 'disconnected' | 'pending' | 'unknown';
	}
	let { connected }: Props = $props();

	const STATES = {
		connected: { label: 'Connected', dot: 'bg-emerald-400 animate-pulse' },
		disconnected: { label: 'Disconnected', dot: 'bg-red-400' },
		pending: { label: 'Connecting', dot: 'bg-amber-400 animate-pulse' },
		unknown: { label: 'Unknown', dot: 'bg-slate-500' }
	} as const;

	const status = $derived(STATES[connected] ?? STATES.unknown);
</script>

<span class="flex items-center gap-1.5 text-xs text-slate-400">
	<span class="size-1.5 rounded-full {status.dot}"></span>
	{status.label}
</span>
