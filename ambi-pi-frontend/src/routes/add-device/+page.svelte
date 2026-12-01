<script lang="ts">
	import { goto } from '$app/navigation';
	import BreadCrumb from '$lib/components/layout/BreadCrumb.svelte';
	import DotProgress from '$lib/components/layout/DotProgress.svelte';
	import LedCount2Section from '$lib/components/pages/add-device/LedCount2Section.svelte';
	import LedCountSection from '$lib/components/pages/add-device/LedCountSection.svelte';
	import LedSuccessSection from '$lib/components/pages/add-device/LedSuccessSection.svelte';
	import PinConfigSection from '$lib/components/pages/add-device/PinConfigSection.svelte';
	import { deviceStore } from '$lib/stores/deviceStore';
	import type { LEDDeviceType } from '$lib/types/ledDevice';
	import { onMount } from 'svelte';

	let step = $state(1);

	// Load existing devices so the pin dropdown can rule out taken pins.
	onMount(() => void deviceStore.refresh().catch(() => {}));
	let sections = [
		{ title: 'Pin configuration', completed: false },
		{ title: 'LED sizing', completed: false },
		{ title: 'Orientation', completed: false },
		{ title: 'Success', completed: false }
	];

	let connectedIp = $state('');
	let ledType = $state<LEDDeviceType>('ws2812b');
	let dataPin = $state<number | null>(null);
	let ledCount = $state<number>(20);
	let deviceId = $state<string | null>(null);

	const handleBack = async () => {
		if (step === 2 && deviceId) {
			try {
				await deviceStore.remove(deviceId);
			} catch (error) {
				console.error(error);
			}
			deviceId = null;
		}
		if (step > 1) {
			step -= 1;
		} else {
			window.history.back();
		}
	};

	const createDraft = async (type: LEDDeviceType, pin: number) => {
		ledType = type;
		dataPin = pin;
		const device = await deviceStore.create({
			name: 'New LED Device',
			pin,
			ledCount: 20,
			protocol: type,
			icon: 'tv'
		});
		deviceId = device.id;
		ledCount = device.ledCount;
		step += 1;
	};

	const previewFill = async (count: number) => {
		if (!deviceId) return;
		await deviceStore.patch(deviceId, { ledCount: count });
		await deviceStore.preview(deviceId, 'fill_white');
		ledCount = count;
	};

	const previewOrientation = async (count: number) => {
		if (!deviceId) return;
		await deviceStore.patch(deviceId, { ledCount: count });
		await deviceStore.preview(deviceId, 'orientation');
		ledCount = count;
	};

	const handleFinalize = async () => {
		if (deviceId) {
			await deviceStore.setControlMode(deviceId, 'follow');
			await deviceStore.refresh();
		}
		goto('/');
	};
</script>

<div class="bg-background-dark relative mx-auto flex min-h-screen w-full max-w-md flex-col">
	<BreadCrumb onBack={handleBack} title={sections?.[step - 1]?.title} />
	<DotProgress currentStep={step} totalSteps={sections?.length} />
	{#if step === 1}
		<PinConfigSection
			otherDevices={Object.values($deviceStore.ledDevices).filter((d) => d.id !== deviceId)}
			initialPin={dataPin ?? undefined}
			initialType={ledType ?? undefined}
			onSubmit={createDraft}
		/>
	{:else if step === 2}
		<LedCountSection
			pin={dataPin ?? 0}
			ip={connectedIp}
			initialLedCount={ledCount}
			onPreview={previewFill}
			onSubmit={(count: number) => {
				ledCount = count;
				step += 1;
			}}
			onFinish={(count: number) => {
				ledCount = count;
				step += 2;
			}}
		/>
	{:else if step === 3}
		<LedCount2Section
			pin={dataPin ?? 0}
			ip={connectedIp}
			initialLedCount={ledCount}
			onPreview={previewOrientation}
			onSubmit={(count: number) => {
				ledCount = count;
				step += 1;
			}}
		/>
	{:else if step === 4}
		<LedSuccessSection {ledCount} onSubmit={handleFinalize} />
	{/if}
</div>
