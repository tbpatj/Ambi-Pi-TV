<script lang="ts">
	import ConnectionStatus from '../layout/indicators/ConnectionStatus.svelte';

	interface LedDeviceCardProps {
		id: string;
		connected: boolean;
		deviceName: string;
		effectName?: string;
		powered: boolean;
		icon: string;
		/** LED count, shown in the detail line. */
		ledCount?: number;
		onPower?: (event?: MouseEvent) => void | Promise<void>;
	}
	let {
		id,
		connected,
		deviceName,
		effectName,
		powered,
		icon,
		ledCount,
		onPower
	}: LedDeviceCardProps = $props();
</script>

<!-- A link card with a separate power button, so the button isn't nested in a link. -->
<div class="relative overflow-hidden rounded-2xl bg-slate-900/80">
	<a href="/device/{id}" class="block transition-colors hover:bg-white/5">
		<!-- Hero: an animated mesh while on, dimmed while off. -->
		<div class="relative flex h-36 w-full items-center justify-center overflow-hidden">
			{#if powered}
				<div class="rainbow-mesh-1 absolute inset-0"></div>
				<div class="rainbow-mesh-2 absolute inset-0"></div>
			{:else}
				<div class="absolute inset-0 bg-black/40"></div>
			{/if}
			<span
				class="material-symbols-outlined relative text-[44px]! {powered
					? 'text-white/90'
					: 'text-slate-600'}">{icon}</span
			>
		</div>
		<div class="flex items-center gap-3 px-4 py-3.5 pr-20">
			<div class="min-w-0 flex-1">
				<h2 class="truncate text-base font-bold text-white">{deviceName}</h2>
				<div class="mt-0.5 flex items-center gap-2">
					<ConnectionStatus connected={connected ? 'connected' : 'disconnected'} />
					{#if ledCount}
						<span class="text-xs text-slate-500">· {ledCount} LEDs</span>
					{/if}
				</div>
				{#if effectName}
					<p class="mt-0.5 truncate text-xs text-blue-300">{effectName}</p>
				{/if}
			</div>
		</div>
	</a>
	<button
		type="button"
		onclick={(e) => void onPower?.(e)}
		aria-label={powered ? `Turn off ${deviceName}` : `Turn on ${deviceName}`}
		aria-pressed={powered}
		title={powered ? 'Turn off' : 'Turn on'}
		class="absolute right-4 bottom-3.5 flex size-11 items-center justify-center rounded-lg transition-colors {powered
			? 'bg-primary/20 hover:bg-primary/30 text-blue-300'
			: 'bg-slate-800 text-slate-400 hover:text-white'}"
	>
		<span class="material-symbols-outlined text-[22px]!">power_settings_new</span>
	</button>
</div>

<style>
	@keyframes mesh-move-1 {
		0%,
		100% {
			background-position:
				0% 0%,
				50% 0%,
				100% 0%,
				0% 100%,
				50% 100%,
				100% 100%;
		}
		50% {
			background-position:
				100% 100%,
				50% 100%,
				0% 100%,
				100% 0%,
				50% 0%,
				0% 0%;
		}
	}

	@keyframes mesh-move-2 {
		0%,
		100% {
			background-position:
				100% 0%,
				0% 50%,
				100% 100%,
				0% 0%,
				100% 50%,
				0% 100%;
		}
		50% {
			background-position:
				0% 100%,
				100% 50%,
				0% 0%,
				100% 100%,
				0% 50%,
				100% 0%;
		}
	}

	.rainbow-mesh-1 {
		background-image:
			radial-gradient(at 0% 0%, hsla(253, 16%, 7%, 1) 0, transparent 40%),
			radial-gradient(at 100% 0%, hsla(339, 49%, 30%, 1) 0, transparent 45%),
			radial-gradient(at 0% 100%, hsla(197, 49%, 30%, 1) 0, transparent 40%),
			radial-gradient(at 100% 100%, hsla(10, 49%, 30%, 1) 0, transparent 45%);
		background-size: 200% 200%;
		animation: mesh-move-1 20s ease-in-out infinite;
		opacity: 0.8;
	}

	.rainbow-mesh-2 {
		background-image:
			radial-gradient(at 50% 0%, hsla(225, 39%, 30%, 1) 0, transparent 35%),
			radial-gradient(at 50% 100%, hsla(280, 49%, 30%, 1) 0, transparent 40%),
			radial-gradient(at 0% 50%, hsla(197, 49%, 30%, 1) 0, transparent 35%);
		background-size: 200% 200%;
		animation: mesh-move-2 15s ease-in-out infinite reverse;
		opacity: 0.7;
	}
</style>
