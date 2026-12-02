/**
 * One source of truth for "is there video?" and "is this mapping syncing?"
 * labels, so every screen agrees with the server's signal detection and
 * playback state. `live` on a capture only means its camera is open; whether
 * there is actually a picture comes from `signal`.
 */
import type { LEDDevice, SignalStatus } from '$lib/types/ledDevice';

export type StatusTone = 'live' | 'warn' | 'off';

export interface Status {
	label: string;
	tone: StatusTone;
	/** Longer explanation, e.g. why there's no video. */
	detail?: string;
}

/** Pill classes per tone (STYLE_GUIDE → Status pill). */
export const STATUS_STYLES: Record<StatusTone, { box: string; dot: string }> = {
	live: { box: 'bg-emerald-500/10 text-emerald-300', dot: 'bg-emerald-400' },
	warn: { box: 'bg-amber-500/10 text-amber-300', dot: 'bg-amber-400' },
	off: { box: 'bg-slate-800 text-slate-400', dot: 'bg-slate-500' }
};

export const SIGNAL_REASONS: Record<string, string> = {
	stale: 'No frames from the input',
	fingerprint: 'Showing a learned no-signal screen',
	black: 'Black screen',
	frozen: 'Picture frozen'
};

/**
 * Status of a video input: not needed → Idle, camera closed → Offline,
 * no picture → No video, else Live.
 */
export function captureStatus(
	view: { running?: boolean; live: boolean; signal?: SignalStatus | null } | null | undefined
): Status {
	if (view?.running === false) {
		return { label: 'Idle', tone: 'off', detail: 'Starts when a device syncs from it' };
	}
	if (!view || !view.live) return { label: 'Offline', tone: 'off', detail: 'Camera isn’t open' };
	const signal = view.signal;
	if (signal?.state === 'no_signal') {
		const reason = signal.reason ? (SIGNAL_REASONS[signal.reason] ?? signal.reason) : undefined;
		return { label: 'No video', tone: 'warn', detail: reason };
	}
	return { label: 'Live', tone: 'live' };
}

/**
 * Status of one TV mapping on a device, from the server's playback state:
 * Syncing (has video), No video (showing the fallback), Auto-off, or Not active
 * when a different source is selected.
 */
export function mappingStatus(device: LEDDevice | undefined, sourceId: string): Status {
	if (!device || device.selectedSource !== sourceId || device.controlMode !== 'follow') {
		return { label: 'Not active', tone: 'off' };
	}
	switch (device.playback?.state) {
		case 'syncing':
			return { label: 'Syncing', tone: 'live' };
		case 'no_video_fallback':
			return { label: 'No video', tone: 'warn' };
		case 'auto_off':
			return { label: 'Auto-off', tone: 'off' };
		case undefined:
			// Older servers without playback state: selected means syncing.
			return { label: 'Syncing', tone: 'live' };
		default:
			return { label: 'Not active', tone: 'off' };
	}
}
