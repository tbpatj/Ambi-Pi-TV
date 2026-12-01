<script lang="ts">
	import Button from '$lib/components/input/Button.svelte';
	import DropDown from '$lib/components/input/DropDown.svelte';
	import InputWrapper from '$lib/components/input/InputWrapper.svelte';
	import {
		LED_TYPE_OPTIONS,
		firstFreePin,
		pinConflict,
		pinDropdownOptions
	} from '$lib/hardware/pins';
	import type { LEDDevice, LEDDeviceType } from '$lib/types/ledDevice';

	interface Props {
		initialPin?: number;
		initialType?: string;
		/** Devices already on the Pi, so pins they occupy can't be picked. */
		otherDevices?: Pick<LEDDevice, 'name' | 'pin'>[];
		onSubmit: (type: LEDDeviceType, pin: number) => void | Promise<void>;
	}

	let { onSubmit, initialPin, initialType, otherDevices = [] }: Props = $props();

	let ledStripType = $state(initialType || 'ws2812b');
	// Start on the first pin no other strip is using (normally GPIO 18).
	// svelte-ignore state_referenced_locally
	let dataPin = $state<number | null>(initialPin ?? firstFreePin(otherDevices));
	let submitError = $state('');
	let submitting = $state(false);

	const pinOptions = $derived(pinDropdownOptions(otherDevices));
	const noFreePin = $derived(firstFreePin(otherDevices) === null);

	// The device list can arrive after mount; move off a pin that turned out to clash.
	$effect(() => {
		if (dataPin === null || pinConflict(dataPin, otherDevices)) {
			dataPin = firstFreePin(otherDevices);
		}
	});

	const canSubmit = $derived(dataPin !== null && !submitting);

	const handleSubmit = async () => {
		if (dataPin === null || !canSubmit) return;
		submitting = true;
		submitError = '';
		try {
			await onSubmit(ledStripType as LEDDeviceType, dataPin);
		} catch (error) {
			submitError = error instanceof Error ? error.message : 'Failed to create device';
		} finally {
			submitting = false;
		}
	};
</script>

<main class="flex flex-1 flex-col px-4 pb-8">
	<!-- Illustration: a board with its data line, glowing like the other previews. -->
	<div class="w-full py-4">
		<div
			class="relative flex aspect-[16/9] w-full items-center justify-center overflow-hidden rounded-2xl bg-slate-900/80"
		>
			<div
				class="absolute inset-0 bg-[radial-gradient(circle_at_50%_50%,#135bec_0%,transparent_65%)] opacity-20"
			></div>
			<div class="relative flex items-center gap-3">
				<span
					class="bg-primary/15 flex size-16 items-center justify-center rounded-2xl text-blue-300"
				>
					<span class="material-symbols-outlined text-[36px]!">developer_board</span>
				</span>
				<span class="flex items-center gap-1" aria-hidden="true">
					{#each [0, 1, 2, 3, 4] as i (i)}
						<span
							class="bg-primary size-2 rounded-full shadow-[0_0_8px_rgba(19,91,236,0.8)]"
							style="opacity: {1 - i * 0.18}"
						></span>
					{/each}
				</span>
			</div>
			<span class="absolute bottom-3 font-mono text-[11px] text-slate-500">
				GPIO {dataPin ?? '—'} → LED data in
			</span>
		</div>
	</div>
	<h1 class="pt-2 pb-2 text-2xl leading-tight font-bold text-white">Hardware details</h1>
	<p class="pb-6 text-sm leading-relaxed text-slate-400">
		Tell the Pi which LED type you have and which GPIO pin drives it. Make sure your power supply
		can handle the whole strip.
	</p>
	<div class="space-y-6">
		<InputWrapper subtext="Select the protocol your LEDs use">
			<DropDown bind:value={ledStripType} label="LED strip type" options={LED_TYPE_OPTIONS} />
		</InputWrapper>
		<InputWrapper
			subtext="The GPIO wired to the strip's data in. GPIO 18 is the usual choice."
			error={noFreePin
				? 'Every data pin is taken. The Pi can run one strip on GPIO 10 plus one other.'
				: undefined}
		>
			<DropDown bind:value={dataPin} label="Data pin" options={pinOptions} />
		</InputWrapper>

		<div class="flex flex-col gap-2">
			{#if submitError}
				<p class="text-center text-sm text-red-400">{submitError}</p>
			{/if}
			<Button onclick={handleSubmit} disabled={!canSubmit} loading={submitting}>Next step</Button>
		</div>
	</div>
</main>
