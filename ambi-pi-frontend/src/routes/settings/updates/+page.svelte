<script lang="ts">
	/**
	 * Software update: shows the running version, checks GitHub for a newer
	 * release when opened, and installs it only when the user presses Update.
	 * The server verifies the release's signature, swaps the binary and
	 * restarts; this page waits for it to come back on the new version.
	 * "Beta updates" switches the device to the beta channel, which also
	 * offers prereleases.
	 */
	import { goto } from '$app/navigation';
	import {
		applyUpdate,
		checkForUpdate,
		getUpdateStatus,
		rollBackUpdate,
		setUpdateChannel,
		type UpdateChannel,
		type UpdateCheck,
		type UpdateStatus
	} from '$lib/api';
	import Button from '$lib/components/input/Button.svelte';
	import BreadCrumb from '$lib/components/layout/BreadCrumb.svelte';
	import Switch from '$lib/components/input/Switch.svelte';
	import SettingRow from '$lib/components/layout/SettingRow.svelte';
	import { onDestroy, onMount } from 'svelte';

	type Phase = 'idle' | 'installing' | 'restarting' | 'done';

	const RESTART_POLL_MS = 1500;
	const RESTART_TIMEOUT_MS = 120_000;

	let status = $state<UpdateStatus | null>(null);
	let loadError = $state('');
	let check = $state<UpdateCheck | null>(null);
	let checking = $state(false);
	let checkError = $state('');
	let phase = $state<Phase>('idle');
	let actionError = $state('');
	let doneMessage = $state('');
	let rollbackArmed = $state(false);
	let switchingChannel = $state(false);
	let channelError = $state('');
	let destroyed = false;

	const updateAvailable = $derived(Boolean(check?.updateAvailable));
	const working = $derived(phase === 'installing' || phase === 'restarting');

	onMount(() => {
		void load();
	});
	onDestroy(() => (destroyed = true));

	async function load() {
		try {
			status = await getUpdateStatus();
			loadError = '';
		} catch (error) {
			loadError = error instanceof Error ? error.message : 'Couldn’t reach the device';
			return;
		}
		if (status.configured) await runCheck();
	}

	async function runCheck() {
		checking = true;
		checkError = '';
		try {
			check = await checkForUpdate();
		} catch (error) {
			check = null;
			checkError = error instanceof Error ? error.message : 'Check failed';
		} finally {
			checking = false;
		}
	}

	/** Poll until the server answers again after restarting. */
	async function waitForRestart(startedAtMs: number): Promise<UpdateStatus | null> {
		const deadline = Date.now() + RESTART_TIMEOUT_MS;
		while (!destroyed && Date.now() < deadline) {
			await new Promise((resolve) => setTimeout(resolve, RESTART_POLL_MS));
			try {
				const next = await getUpdateStatus();
				if (next.startedAtMs !== startedAtMs) return next;
			} catch {
				// Restarting; not answering yet.
			}
		}
		return null;
	}

	async function runAction(action: () => Promise<unknown>, verb: string) {
		if (!status || working) return;
		const startedAtMs = status.startedAtMs;
		actionError = '';
		doneMessage = '';
		rollbackArmed = false;
		phase = 'installing';
		try {
			await action();
		} catch (error) {
			phase = 'idle';
			actionError = error instanceof Error ? error.message : `${verb} failed`;
			return;
		}
		phase = 'restarting';
		const next = await waitForRestart(startedAtMs);
		if (destroyed) return;
		if (!next) {
			phase = 'idle';
			actionError = 'The device hasn’t come back yet. Refresh this page in a minute.';
			return;
		}
		status = next;
		phase = 'done';
		doneMessage = `Now running version ${next.version}`;
		await runCheck();
	}

	const install = () => runAction(applyUpdate, 'Update');

	async function changeChannel(channel: UpdateChannel) {
		if (!status || working || switchingChannel) return;
		switchingChannel = true;
		channelError = '';
		try {
			status = await setUpdateChannel(channel);
		} catch (error) {
			channelError = error instanceof Error ? error.message : 'Couldn’t change the channel';
			return;
		} finally {
			switchingChannel = false;
		}
		check = null;
		doneMessage = '';
		await runCheck();
	}

	function rollBack() {
		if (!rollbackArmed) {
			rollbackArmed = true;
			return;
		}
		void runAction(rollBackUpdate, 'Rollback');
	}

	function formatTime(seconds: number | null | undefined): string {
		if (!seconds) return 'Unknown';
		return new Date(seconds * 1000).toLocaleString(undefined, {
			dateStyle: 'medium',
			timeStyle: 'short'
		});
	}

	function formatDate(iso: string | null | undefined): string {
		if (!iso) return '';
		return new Date(iso).toLocaleDateString(undefined, { dateStyle: 'medium' });
	}

	function platform(target: string): string {
		if (target.startsWith('aarch64') && target.includes('linux')) return 'Pi · 64-bit';
		if (target.startsWith('arm') && target.includes('linux')) return 'Pi · 32-bit';
		if (target.includes('apple')) return 'macOS';
		return target;
	}

	const latestLabel = $derived.by(() => {
		if (checking) return 'Checking for updates…';
		if (!check) return 'Not checked yet';
		return check.updateAvailable ? `Version ${check.latestVersion} available` : 'Up to date';
	});

	const latestDetail = $derived.by(() => {
		if (!check) return undefined;
		if (check.updateAvailable) {
			const published = formatDate(check.publishedAt);
			return published ? `Released ${published}` : undefined;
		}
		return check.channel === 'beta'
			? `Latest release ${check.latestVersion}`
			: `Latest stable ${check.latestVersion}`;
	});
</script>

<div class="bg-background-dark relative mx-auto flex min-h-screen w-full max-w-md flex-col">
	<BreadCrumb onBack={() => goto('/settings')} title="Software update" />

	<main class="flex flex-1 flex-col gap-6 px-4 pb-8">
		{#if loadError}
			<p class="px-6 py-12 text-center text-sm text-red-400">{loadError}</p>
		{:else if !status}
			<p class="px-6 py-12 text-center text-slate-500">Loading…</p>
		{:else}
			<section>
				<h2 class="px-1 pb-2 text-xs font-semibold tracking-wider text-slate-500 uppercase">
					This device
				</h2>
				<div class="overflow-hidden rounded-2xl bg-slate-900/80">
					<SettingRow icon="memory" label="Version">
						<span class="font-mono text-sm text-slate-400">{status.version}</span>
					</SettingRow>
					<SettingRow icon="schedule" label="Last updated" divider>
						<span class="text-sm text-slate-400">{formatTime(status.installedAt)}</span>
					</SettingRow>
					<SettingRow icon="developer_board" label="Platform" divider>
						<span class="text-sm text-slate-400">{platform(status.target)}</span>
					</SettingRow>
				</div>
			</section>

			<section>
				<h2 class="px-1 pb-2 text-xs font-semibold tracking-wider text-slate-500 uppercase">
					Updates
				</h2>
				{#if !status.configured}
					<div class="rounded-2xl border border-dashed border-slate-700 p-5 text-center">
						<span class="material-symbols-outlined text-[28px]! text-slate-500">cloud_off</span>
						<p class="mt-2 text-sm text-slate-400">
							This build can’t update itself. Install a release build to get updates here.
						</p>
					</div>
				{:else}
					<div class="overflow-hidden rounded-2xl bg-slate-900/80">
						<SettingRow
							icon={updateAvailable ? 'new_releases' : 'verified'}
							label={latestLabel}
							detail={latestDetail}
							error={checkError || undefined}
							cta={updateAvailable}
						>
							{#if check && !checking}
								{#if updateAvailable}
									<span
										class="bg-primary/15 flex items-center gap-1.5 rounded-full px-2.5 py-1 text-xs font-medium text-blue-300"
									>
										<span class="bg-primary size-1.5 rounded-full"></span>New
									</span>
								{:else}
									<span
										class="flex items-center gap-1.5 rounded-full bg-emerald-500/10 px-2.5 py-1 text-xs font-medium text-emerald-300"
									>
										<span class="size-1.5 rounded-full bg-emerald-400"></span>Current
									</span>
								{/if}
							{/if}
						</SettingRow>
						{#if updateAvailable && check?.url}
							<a
								href={check.url}
								target="_blank"
								rel="noopener noreferrer"
								class="flex items-center gap-3 border-t border-white/5 px-4 py-3.5 transition-colors hover:bg-white/5"
							>
								<span
									class="bg-primary/15 flex size-9 shrink-0 items-center justify-center rounded-lg text-blue-300"
								>
									<span class="material-symbols-outlined text-[20px]!">description</span>
								</span>
								<span class="min-w-0 flex-1 text-sm font-semibold text-white">Release notes</span>
								<span class="material-symbols-outlined text-[20px]! text-slate-500"
									>open_in_new</span
								>
							</a>
						{/if}
						<SettingRow
							icon="science"
							label="Beta updates"
							detail="Offer test builds before release"
							error={channelError || undefined}
							divider
							for="beta-updates"
						>
							<Switch
								id="beta-updates"
								label="Beta updates"
								checked={status.channel === 'beta'}
								disabled={working || checking || switchingChannel}
								onchange={(on) => changeChannel(on ? 'beta' : 'stable')}
							/>
						</SettingRow>
						{#if status.lastRollback}
							<div class="flex items-center gap-3 border-t border-white/5 px-4 py-3">
								<span
									class="flex size-9 shrink-0 items-center justify-center rounded-lg bg-amber-500/10 text-amber-300"
								>
									<span class="material-symbols-outlined text-[20px]!">history</span>
								</span>
								<span class="min-w-0 flex-1">
									<span class="block text-sm font-semibold text-white">
										Rolled back from {status.lastRollback.from}
									</span>
									<span class="block truncate text-xs text-slate-400">
										{formatTime(status.lastRollback.at)}
									</span>
								</span>
							</div>
						{/if}
					</div>
				{/if}
			</section>

			{#if status.configured}
				<div class="mt-auto flex flex-col gap-3">
					{#if working}
						<p class="px-1 text-center text-xs text-slate-500">
							{phase === 'installing'
								? 'Downloading and verifying…'
								: 'Restarting. The LEDs turn off for a moment.'}
						</p>
					{:else if doneMessage}
						<p class="px-1 text-center text-sm text-emerald-300">{doneMessage}</p>
					{/if}
					{#if actionError}
						<p class="px-1 text-center text-sm text-red-400">{actionError}</p>
					{/if}

					{#if updateAvailable || working}
						<Button
							icon="system_update"
							loading={working}
							disabled={working || checking}
							onclick={install}
						>
							{working
								? phase === 'installing'
									? 'Installing update'
									: 'Restarting'
								: `Update to ${check?.latestVersion}`}
						</Button>
					{:else}
						<Button icon="refresh" loading={checking} disabled={checking} onclick={runCheck}>
							Check for updates
						</Button>
					{/if}

					{#if status.canRollBack && !working}
						<button
							type="button"
							onclick={rollBack}
							class="h-11 w-full rounded-lg text-sm font-semibold transition-colors {rollbackArmed
								? 'bg-red-600 text-white'
								: 'bg-red-500/10 text-red-400 hover:bg-red-500/20'}"
						>
							{rollbackArmed
								? 'Tap again to roll back'
								: `Roll back to ${status.previousVersion ?? 'previous version'}`}
						</button>
						{#if rollbackArmed}
							<button
								type="button"
								onclick={() => (rollbackArmed = false)}
								class="text-sm text-slate-400 hover:text-white"
							>
								Cancel
							</button>
						{/if}
					{/if}
				</div>
			{/if}
		{/if}
	</main>
</div>
