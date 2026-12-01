<script lang="ts">
	import Button from '$lib/components/input/Button.svelte';

	interface Props {
		ledCount?: number;
		onSubmit?: () => void;
	}

	let { ledCount = 0, onSubmit }: Props = $props();
</script>

<div class="relative flex w-full flex-col overflow-x-hidden">
	<div class="flex flex-1 flex-col items-center justify-center px-4 py-20">
		<div class="relative mb-12 flex items-center justify-center">
			<div class="rgb-aura absolute size-54 rounded-full"></div>
			<div class="rgb-aura-reverse absolute size-54 rounded-full"></div>
			<div
				class="relative z-10 flex size-40 items-center justify-center rounded-full bg-slate-900 ring-1 ring-white/10"
			>
				<span class="material-symbols-outlined text-[64px]! text-emerald-400">check_circle</span>
			</div>
		</div>
		<div class="mb-12 text-center">
			<h1 class="text-2xl leading-tight font-bold text-white">LED strip connected</h1>
			<p class="mx-auto mt-3 max-w-[300px] text-sm leading-relaxed text-slate-400">
				Ambi-Pi is now driving <span class="font-mono font-semibold text-white">{ledCount}</span> LEDs.
				Next, open the device to calibrate it to your TV.
			</p>
		</div>
		<div class="flex w-full max-w-[480px] flex-col gap-4">
			<Button onclick={onSubmit}>Back to home</Button>
		</div>
	</div>
</div>

<style>
	.rgb-aura {
		background: conic-gradient(
			from 0deg,
			#ff0000,
			#ffff00,
			transparent,
			#00ff00,
			#4b0082,
			transparent,
			#8b00ff,
			#ff0000
		);
		filter: blur(24px);
		opacity: 0.4;
		animation: auraFloat 20s linear infinite;
	}

	.rgb-aura-reverse {
		background: conic-gradient(
			from 0deg,
			#8b00ff,
			transparent,
			#0000ff,
			#00ff00,
			transparent,
			transparent,
			#ffff00,
			transparent,
			#ff0000,
			#8b00ff
		);
		filter: blur(24px);
		opacity: 0.3;
		animation: auraFloatReverse 25s linear infinite;
	}

	@keyframes auraFloat {
		0% {
			transform: rotate(0deg);
		}
		100% {
			transform: rotate(360deg);
		}
	}

	@keyframes auraFloatReverse {
		0% {
			transform: rotate(360deg);
		}
		100% {
			transform: rotate(0deg);
		}
	}
</style>
