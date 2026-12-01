<script lang="ts">
	/**
	 * Compact aspect-ratio picker for a video input, shown as a small badge
	 * (e.g. on the TV preview). Saves straight away; the processor then samples
	 * only the centred area of that shape.
	 */
	import { getCapture, patchCapture } from '$lib/api';
	import { aspectKey, aspectOptions } from '$lib/capture/inputs';
	import type { CaptureView, ProcessorConfig } from '$lib/types/ledDevice';

	interface Props {
		capture: CaptureView;
		/** Called with the input as the server has it after a save. */
		onSaved?: (capture: CaptureView) => void;
		class?: string;
	}

	let { capture, onSaved, class: className = '' }: Props = $props();

	const options = $derived(aspectOptions(capture.processor.aspect_ratio, true));
	const current = $derived(aspectKey(capture.processor.aspect_ratio));
	let saving = $state(false);
	let error = $state('');

	const choose = async (key: string) => {
		const option = options.find((o) => o.value === key);
		if (!option || key === current) return;
		saving = true;
		error = '';
		try {
			const processor: ProcessorConfig = {
				...capture.processor,
				aspect_ratio: option.ratio
			};
			await patchCapture(capture.id, { processor });
			onSaved?.(await getCapture(capture.id));
		} catch (e) {
			error = e instanceof Error ? e.message : 'Could not save';
		} finally {
			saving = false;
		}
	};
</script>

<label
	class="relative inline-flex items-center rounded-md bg-slate-900/80 ring-1 backdrop-blur-sm {error
		? 'ring-red-500/60'
		: 'ring-white/10'} {className}"
	title={error || 'Picture shape: only this area of the frame is sampled'}
>
	<span class="sr-only">Aspect ratio</span>
	<select
		value={current}
		onchange={(e) => choose((e.currentTarget as HTMLSelectElement).value)}
		disabled={saving}
		class="h-7 cursor-pointer appearance-none bg-transparent pr-6 pl-2 font-mono text-[11px] font-medium text-slate-200 outline-none disabled:opacity-50"
	>
		{#each options as option (option.value)}
			<option value={option.value}>{option.label}</option>
		{/each}
	</select>
	<span
		class="material-symbols-outlined pointer-events-none absolute right-1 text-[16px]! text-slate-400"
		>expand_more</span
	>
</label>
