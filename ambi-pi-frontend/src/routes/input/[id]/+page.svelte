<script lang="ts">
	/**
	 * One video input (server "capture"): which camera it reads, how its frame
	 * edges are sampled, no-signal detection, which TV mappings use it, and
	 * deleting it. Every row saves as soon as it changes.
	 */
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import {
		deleteCapture,
		getCapture,
		getCaptureFormats,
		listCameras,
		patchCapture
	} from '$lib/api';
	import { STATUS_STYLES, captureStatus } from '$lib/calibration/status';
	import {
		DEFAULT_PROCESSOR,
		FPS_OPTIONS,
		aspectKey,
		aspectOptions,
		captureUsers,
		isUsbLink,
		resolutionKey,
		resolutionOptions
	} from '$lib/capture/inputs';
	import BreadCrumb from '$lib/components/layout/BreadCrumb.svelte';
	import SettingRow from '$lib/components/layout/SettingRow.svelte';
	import { deviceStore } from '$lib/stores/deviceStore';
	import type {
		CameraView,
		CaptureFormat,
		CapturePixelFormat,
		CapturePatch,
		CaptureView,
		ProcessorConfig
	} from '$lib/types/ledDevice';
	import { onMount } from 'svelte';

	const captureId = $derived(page.params.id ?? '');

	let view = $state<CaptureView | null>(null);
	let cameras = $state<CameraView[]>([]);
	let loadError = $state('');
	let notFound = $state(false);
	/** Local copy of the processor the fields edit; sent whole on save. */
	let processor = $state<ProcessorConfig | null>(null);

	async function load() {
		try {
			const next = await getCapture(captureId);
			view = next;
			loadError = '';
			processor = structuredClone({
				...next.processor,
				deadzone: next.processor.deadzone ?? DEFAULT_PROCESSOR.deadzone
			});
		} catch (error) {
			if (error instanceof Error && 'status' in error && error.status === 404) notFound = true;
			else loadError = error instanceof Error ? error.message : 'Could not load the input';
		}
	}

	/** What the camera offers; `null` while loading. */
	let formats = $state<CaptureFormat[] | null>(null);
	let formatsError = $state('');

	async function loadFormats() {
		formats = null;
		formatsError = '';
		try {
			formats = await getCaptureFormats(captureId);
		} catch (error) {
			formats = [];
			formatsError = error instanceof Error ? error.message : 'Could not read the camera formats';
		}
	}

	onMount(() => {
		void load();
		void loadFormats();
		void listCameras()
			.then((list) => (cameras = list))
			.catch(() => {});
		void deviceStore.refresh().catch(() => {});
		// Refresh the status when coming back to the tab (no constant polling).
		const onVisible = () => {
			if (!document.hidden)
				void getCapture(captureId)
					.then((next) => (view = next))
					.catch(() => {});
		};
		document.addEventListener('visibilitychange', onVisible);
		return () => document.removeEventListener('visibilitychange', onVisible);
	});

	const status = $derived(captureStatus(view));
	const users = $derived(captureUsers(Object.values($deviceStore.ledDevices), captureId));

	// ── Saving ────────────────────────────────────────────────────────────────
	let savingKey = $state<string | null>(null);
	let errors = $state<Record<string, string>>({});

	const save = async (key: string, patch: CapturePatch) => {
		savingKey = key;
		errors = { ...errors, [key]: '' };
		try {
			await patchCapture(captureId, patch);
			view = await getCapture(captureId);
		} catch (error) {
			errors = { ...errors, [key]: error instanceof Error ? error.message : 'Could not save' };
			await load(); // put the fields back to what the server has
		} finally {
			savingKey = null;
		}
	};

	/** Cameras this input could switch to: its own plus any no other input uses. */
	/** The detected camera this input is using now (the server matches by name). */
	const currentCamera = $derived(view ? cameras.find((c) => c.capture_id === view!.id) : undefined);
	const cameraValue = $derived(currentCamera ? String(currentCamera.index) : 'missing');
	const cameraOptions = $derived.by(() => {
		if (!view) return [];
		const options = cameras
			.filter((c) => c.capture_id === view!.id || !c.capture_id)
			.map((c) => ({ value: String(c.index), label: c.name }));
		if (!currentCamera) {
			const name = view.camera_name ?? `Camera ${view.camera_index}`;
			options.unshift({ value: 'missing', label: `${name} (not connected)` });
		}
		return options;
	});
	const cameraDetail = $derived(
		savingKey === 'camera'
			? 'Reopening the camera…'
			: view && !view.camera_name
				? 'Pick it again to remember it by name'
				: undefined
	);
	const chooseCamera = (value: string) => {
		const camera = cameras.find((c) => String(c.index) === value);
		if (!camera) return;
		void save('camera', { camera_index: camera.index, camera_name: camera.name }).then(loadFormats);
	};
	const fpsOptions = $derived(
		view && !FPS_OPTIONS.includes(view.fps)
			? [...FPS_OPTIONS, view.fps].sort((a, b) => a - b)
			: FPS_OPTIONS
	);

	// ── USB link (computer) inputs ────────────────────────────────────────────
	const link = $derived(isUsbLink(view));
	const linkInput = $derived(view?.input?.kind === 'usb_link' ? view.input : null);
	const displayValue = $derived(linkInput?.display ?? 'main');
	const displayOptions = $derived.by(() => {
		const displays = view?.displays ?? [];
		const options = [
			{ value: 'main', label: 'Main display' },
			...displays.map((d) => ({
				value: d.id,
				label: `${d.name}${d.primary ? ' (main)' : ''}`
			}))
		];
		if (displayValue !== 'main' && !displays.some((d) => d.id === displayValue)) {
			options.push({ value: displayValue, label: `Display ${displayValue} (not connected)` });
		}
		return options;
	});
	const displayDetail = $derived.by(() => {
		if (savingKey === 'display') return 'Switching display…';
		const active = view?.active_format;
		if (active) return active.format.replace(/^Screen: /, 'Now ');
		return view?.displays?.length ? undefined : 'Run ambi-desk on the computer to list them';
	});
	const chooseDisplay = (value: string) => {
		if (!linkInput) return;
		void save('display', {
			input: { ...linkInput, display: value === 'main' ? null : value }
		});
	};

	const resolutionChoices = $derived(resolutionOptions(formats ?? [], view?.resolution, link));
	/** Set when the camera refused the chosen size and opened at its default. */
	const resolutionFallback = $derived.by(() => {
		const active = view?.active_format;
		const wanted = view?.resolution;
		if (!active || !wanted || (active.width === wanted.width && active.height === wanted.height))
			return '';
		return `Not supported; using ${active.width}×${active.height}`;
	});
	const resolutionDetail = $derived.by(() => {
		if (link)
			return savingKey === 'resolution' ? 'Restarting capture…' : 'Scaled on the computer’s GPU';
		if (savingKey === 'resolution') return 'Reopening the camera…';
		if (formats === null) return 'Checking the camera…';
		const active = view?.active_format;
		if (active) return `Now ${active.width}×${active.height} ${active.format}`;
		return 'Smaller = less CPU';
	});
	const FORMAT_CHOICES: { value: string; label: string; format: CapturePixelFormat | null }[] = [
		{ value: 'auto', label: 'Auto', format: null },
		{ value: 'mjpeg', label: 'MJPEG', format: 'mjpeg' },
		{ value: 'yuyv', label: 'YUYV', format: 'yuyv' }
	];
	/** Set when the camera refused the chosen format and opened in its default. */
	const formatFallback = $derived.by(() => {
		const active = view?.active_format;
		const wanted = view?.format;
		if (!active || !wanted || active.format.toLowerCase() === wanted) return '';
		return `Not supported; using ${active.format}`;
	});
	const formatDetail = $derived(
		savingKey === 'format' ? 'Reopening the camera…' : 'YUYV = less lag'
	);
	/** A different format can mean a different size, and the server rescales
	 * box size and padding to match, so reload them. */
	const chooseFormat = async (value: string) => {
		const option = FORMAT_CHOICES.find((o) => o.value === value);
		if (!option) return;
		await save('format', { format: option.format });
		await load();
	};

	/** The server rescales box size and padding to match, so reload them. */
	const chooseResolution = async (value: string) => {
		const option = resolutionChoices.find((o) => o.value === value);
		if (!option) return;
		await save('resolution', { resolution: option.resolution });
		await load();
	};

	// Bounds for the number fields; out-of-range values are refused, not clamped.
	const LIMITS = {
		iterations: { min: 1, max: 300 },
		sample_size: { min: 1, max: 500 },
		padding: { min: 0, max: 1000 }
	} as const;

	function saveProcessor(key: string) {
		if (!processor || !view) return;
		for (const field of ['iterations', 'sample_size', 'padding'] as const) {
			const { min, max } = LIMITS[field];
			for (const axis of ['x', 'y'] as const) {
				const value = processor[field][axis];
				if (!Number.isInteger(value) || value < min || value > max) {
					errors = { ...errors, [key]: `Enter whole numbers from ${min} to ${max}` };
					processor[field][axis] = view.processor[field][axis];
					return;
				}
			}
		}
		const dz = processor.deadzone!;
		if (
			!Number.isFinite(dz.threshold) ||
			dz.threshold < 0 ||
			dz.threshold > 255 ||
			!Number.isFinite(dz.decrease) ||
			dz.decrease < 0 ||
			!Number.isFinite(dz.power) ||
			dz.power <= 0
		) {
			errors = { ...errors, [key]: 'Threshold 0–255; decrease 0 or more; power above 0' };
			return;
		}
		void save(key, { processor: $state.snapshot(processor) as ProcessorConfig });
	}

	const aspectChoices = $derived(aspectOptions(view?.processor.aspect_ratio));
	const chooseAspect = (key: string) => {
		const option = aspectChoices.find((o) => o.value === key);
		if (!processor || !option) return;
		processor.aspect_ratio = option.ratio;
		saveProcessor('aspect');
	};

	let advancedOpen = $state(false);
	/** A save error from a row hidden inside Advanced, shown on the toggle when closed. */
	const advancedError = $derived(
		errors.iterations || errors.sample_size || errors.padding || errors.deadzone || ''
	);

	// ── Delete ────────────────────────────────────────────────────────────────
	let confirmingDelete = $state(false);
	let deleting = $state(false);
	let deleteError = $state('');

	const onDelete = async () => {
		if (users.length > 0) return;
		if (!confirmingDelete) {
			confirmingDelete = true;
			return;
		}
		deleting = true;
		deleteError = '';
		try {
			await deleteCapture(captureId);
			goto('/');
		} catch (error) {
			deleteError = error instanceof Error ? error.message : 'Could not delete the input';
			deleting = false;
			confirmingDelete = false;
		}
	};

	const input =
		'focus:ring-primary h-10 rounded-lg bg-slate-800 px-2 text-right font-mono text-sm text-white outline-none focus:ring-2 disabled:opacity-50 [&::-webkit-inner-spin-button]:hidden [&::-webkit-outer-spin-button]:hidden';
	const select =
		'focus:ring-primary h-10 w-full cursor-pointer appearance-none truncate rounded-lg bg-slate-800 pr-8 pl-3 text-sm text-white outline-none focus:ring-2 disabled:opacity-50';
	const blurOnEnter = (e: KeyboardEvent) =>
		e.key === 'Enter' && (e.currentTarget as HTMLInputElement).blur();
</script>

{#snippet sectionLabel(text: string)}
	<h2 class="px-1 pb-2 text-xs font-semibold tracking-wider text-slate-500 uppercase">{text}</h2>
{/snippet}

{#snippet chevronDown()}
	<span
		class="material-symbols-outlined pointer-events-none absolute top-1/2 right-2 -translate-y-1/2 text-[18px]! text-slate-400"
		>expand_more</span
	>
{/snippet}

{#snippet pair(field: 'iterations' | 'sample_size' | 'padding', key: string, label: string)}
	{#if processor}
		<div class="flex items-center gap-1.5">
			<input
				type="number"
				inputmode="numeric"
				bind:value={processor[field].x}
				onchange={() => saveProcessor(key)}
				onkeydown={blurOnEnter}
				disabled={savingKey === key}
				aria-label="{label} x"
				class="{input} w-14"
			/>
			<span class="text-xs text-slate-500">×</span>
			<input
				type="number"
				inputmode="numeric"
				bind:value={processor[field].y}
				onchange={() => saveProcessor(key)}
				onkeydown={blurOnEnter}
				disabled={savingKey === key}
				aria-label="{label} y"
				class="{input} w-14"
			/>
		</div>
	{/if}
{/snippet}

{#snippet deadzoneField(field: 'threshold' | 'decrease' | 'power', step: string)}
	{#if processor?.deadzone}
		<input
			type="number"
			inputmode="decimal"
			{step}
			bind:value={processor.deadzone[field]}
			onchange={() => saveProcessor('deadzone')}
			onkeydown={blurOnEnter}
			disabled={savingKey === 'deadzone'}
			aria-label="Dark areas {field}"
			class="{input} w-20"
		/>
	{/if}
{/snippet}

<div class="bg-background-dark relative mx-auto flex min-h-screen w-full max-w-md flex-col">
	<BreadCrumb onBack={() => goto('/')} title="Input" />

	{#if notFound}
		<p class="px-6 py-12 text-center text-slate-500">This input no longer exists.</p>
	{:else if !view || !processor}
		<p class="px-6 py-12 text-center {loadError ? 'text-red-400' : 'text-slate-500'}">
			{loadError || 'Loading…'}
		</p>
	{:else}
		<main class="flex flex-1 flex-col gap-6 px-4 pt-2 pb-8">
			<div class="flex items-center justify-between gap-3 px-1">
				<div class="min-w-0">
					<h1 class="truncate text-xl font-bold text-white">{view.id}</h1>
					<p class="truncate text-xs text-slate-400">
						{status.detail ??
							`${2 * view.processor.iterations.x + 2 * view.processor.iterations.y} edge samples`}
					</p>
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

			<section>
				{@render sectionLabel(link ? 'Computer' : 'Camera')}
				<div class="overflow-hidden rounded-2xl bg-slate-900/80">
					{#if link}
						<SettingRow
							icon="desktop_windows"
							label="Display"
							detail={displayDetail}
							for="input-display"
							error={errors.display}
						>
							<div class="relative w-40">
								<select
									id="input-display"
									value={displayValue}
									onchange={(e) => chooseDisplay((e.currentTarget as HTMLSelectElement).value)}
									disabled={savingKey === 'display'}
									class={select}
								>
									{#each displayOptions as option (option.value)}
										<option value={option.value}>{option.label}</option>
									{/each}
								</select>
								{@render chevronDown()}
							</div>
						</SettingRow>
					{:else}
						<SettingRow
							icon="videocam"
							label="Camera"
							detail={cameraDetail}
							for="input-camera"
							error={errors.camera}
						>
							<div class="relative w-40">
								<select
									id="input-camera"
									value={cameraValue}
									onchange={(e) => chooseCamera((e.currentTarget as HTMLSelectElement).value)}
									disabled={savingKey === 'camera'}
									class={select}
								>
									{#each cameraOptions as option (option.value)}
										<option value={option.value}>{option.label}</option>
									{/each}
								</select>
								{@render chevronDown()}
							</div>
						</SettingRow>
					{/if}
					<SettingRow icon="speed" label="Frame rate" for="input-fps" error={errors.fps} divider>
						<div class="relative w-28">
							<select
								id="input-fps"
								value={view.fps}
								onchange={(e) =>
									save('fps', { fps: Number((e.currentTarget as HTMLSelectElement).value) })}
								disabled={savingKey === 'fps'}
								class={select}
							>
								{#each fpsOptions as fps (fps)}
									<option value={fps}>{fps} fps</option>
								{/each}
							</select>
							{@render chevronDown()}
						</div>
					</SettingRow>
					<SettingRow
						icon="photo_size_select_large"
						label={link ? 'Capture size' : 'Resolution'}
						detail={resolutionDetail}
						for="input-resolution"
						error={errors.resolution || resolutionFallback || formatsError}
						divider
					>
						<div class="relative w-32">
							<select
								id="input-resolution"
								value={resolutionKey(view.resolution)}
								onchange={(e) => chooseResolution((e.currentTarget as HTMLSelectElement).value)}
								disabled={savingKey === 'resolution' || formats === null}
								class={select}
							>
								{#each resolutionChoices as option (option.value)}
									<option value={option.value}>{option.label}</option>
								{/each}
							</select>
							{@render chevronDown()}
						</div>
					</SettingRow>
					{#if !link}
						<SettingRow
							icon="video_settings"
							label="Format"
							detail={formatDetail}
							for="input-format"
							error={errors.format || formatFallback}
							divider
						>
							<div class="relative w-32">
								<select
									id="input-format"
									value={view.format ?? 'auto'}
									onchange={(e) => chooseFormat((e.currentTarget as HTMLSelectElement).value)}
									disabled={savingKey === 'format'}
									class={select}
								>
									{#each FORMAT_CHOICES as option (option.value)}
										<option value={option.value}>{option.label}</option>
									{/each}
								</select>
								{@render chevronDown()}
							</div>
						</SettingRow>
					{/if}
				</div>
			</section>

			<section>
				{@render sectionLabel('Processing')}
				<div class="overflow-hidden rounded-2xl bg-slate-900/80">
					<SettingRow
						icon="aspect_ratio"
						label="Aspect ratio"
						detail="Shape of the picture"
						for="input-aspect"
						error={errors.aspect}
					>
						<div class="relative w-36">
							<select
								id="input-aspect"
								value={aspectKey(view.processor.aspect_ratio)}
								onchange={(e) => chooseAspect((e.currentTarget as HTMLSelectElement).value)}
								disabled={savingKey === 'aspect'}
								class={select}
							>
								{#each aspectChoices as option (option.value)}
									<option value={option.value}>{option.label}</option>
								{/each}
							</select>
							{@render chevronDown()}
						</div>
					</SettingRow>
					<button
						type="button"
						onclick={() => (advancedOpen = !advancedOpen)}
						class="flex w-full items-center gap-3 border-t border-white/5 px-4 py-3 text-left transition-colors hover:bg-white/5"
						aria-expanded={advancedOpen}
					>
						<span
							class="bg-primary/15 flex size-9 shrink-0 items-center justify-center rounded-lg text-blue-300"
						>
							<span class="material-symbols-outlined text-[20px]!">tune</span>
						</span>
						<span class="min-w-0 flex-1">
							<span class="block text-sm font-semibold text-white">Advanced</span>
							{#if !advancedOpen && advancedError}
								<span class="block text-xs text-red-400">{advancedError}</span>
							{:else}
								<span class="block truncate text-xs text-slate-400">
									Samples, edge inset and dark areas
								</span>
							{/if}
						</span>
						<span
							class="material-symbols-outlined text-[18px]! text-slate-500 transition-transform {advancedOpen
								? 'rotate-180'
								: ''}">expand_more</span
						>
					</button>
					{#if advancedOpen}
						<SettingRow
							icon="grid_on"
							label="Samples"
							detail="Top/bottom × sides"
							error={errors.iterations}
							divider
						>
							{@render pair('iterations', 'iterations', 'Samples')}
						</SettingRow>
						<SettingRow
							icon="crop_square"
							label="Sample size"
							detail="Pixels averaged"
							error={errors.sample_size}
							divider
						>
							{@render pair('sample_size', 'sample_size', 'Sample size')}
						</SettingRow>
						<SettingRow
							icon="padding"
							label="Edge inset"
							detail="Pixels from edge"
							error={errors.padding}
							divider
						>
							{@render pair('padding', 'padding', 'Edge inset')}
						</SettingRow>
						<SettingRow
							icon="contrast"
							label="Dark areas"
							detail="Dim below (0–255)"
							error={errors.deadzone}
							divider
						>
							{@render deadzoneField('threshold', '1')}
						</SettingRow>
						<SettingRow icon="trending_down" label="Dimming" detail="How much to dim" divider>
							{@render deadzoneField('decrease', '1')}
						</SettingRow>
						<SettingRow icon="show_chart" label="Curve" detail="Higher fades more sharply" divider>
							{@render deadzoneField('power', '0.1')}
						</SettingRow>
					{/if}
				</div>
				{#if advancedOpen}
					<p class="px-1 pt-2 text-xs leading-relaxed text-slate-500">
						TV zones are stored as a share of each edge, so changing the sample count keeps your
						mappings.
					</p>
				{/if}
			</section>

			<section>
				{@render sectionLabel('Signal')}
				<div class="overflow-hidden rounded-2xl bg-slate-900/80">
					<SettingRow
						icon="signal_disconnected"
						label="No-signal detection"
						detail="When to treat the input as off"
						href="/input/{encodeURIComponent(captureId)}/signal"
					/>
				</div>
			</section>

			<section>
				{@render sectionLabel('Used by')}
				<div class="overflow-hidden rounded-2xl bg-slate-900/80">
					{#each users as user, i (`${user.device.id}/${user.sourceId}`)}
						<SettingRow
							icon={user.device.icon ?? 'tv'}
							label={user.device.name}
							detail="TV mapping · {user.sourceId}"
							href="/device/{user.device.id}/sync/{encodeURIComponent(user.sourceId)}"
							divider={i > 0}
						/>
					{:else}
						<p class="px-4 py-3.5 text-sm text-slate-400">No TV mappings use this input yet.</p>
					{/each}
				</div>
			</section>

			<div class="mt-auto pt-4">
				{#if deleteError}
					<p class="mb-2 text-center text-sm text-red-400">{deleteError}</p>
				{/if}
				<button
					type="button"
					onclick={onDelete}
					disabled={deleting || users.length > 0}
					class="flex w-full items-center justify-center gap-2 rounded-xl px-4 py-3.5 text-sm font-semibold transition-colors disabled:opacity-50 {confirmingDelete
						? 'bg-red-600 text-white hover:bg-red-500'
						: 'bg-red-500/10 text-red-400 hover:bg-red-500/20'}"
				>
					<span class="material-symbols-outlined text-[20px]!">delete</span>
					{#if deleting}
						Deleting…
					{:else if confirmingDelete}
						Tap again to delete {view.id}
					{:else}
						Delete input
					{/if}
				</button>
				{#if users.length > 0}
					<p class="mt-2 text-center text-xs text-slate-500">
						Delete the TV mappings that use this input first.
					</p>
				{:else if confirmingDelete && !deleting}
					<button
						type="button"
						onclick={() => (confirmingDelete = false)}
						class="mt-2 w-full py-2 text-xs text-slate-400 hover:text-white"
					>
						Cancel
					</button>
				{/if}
			</div>
		</main>
	{/if}
</div>
