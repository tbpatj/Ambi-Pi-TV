import { requestCaptureWatch } from '$lib/api';
import type { CaptureView } from '$lib/types/ledDevice';

/** Renewal interval; the server keeps a watched input running for 15 s. */
const RENEW_MS = 5000;

/**
 * Keep an input running while a page shows its live picture. Inputs are idle
 * (camera closed, no processing) unless a device syncs from them or a page
 * watches them. Renews every few seconds while the tab is visible and stops
 * when hidden, so the input goes idle again shortly after the page closes.
 *
 * Returns a stop function; call it on destroy. `onView` gets each response.
 */
export function watchCapture(id: string, onView?: (view: CaptureView) => void): () => void {
	let stopped = false;
	const renew = () => {
		if (stopped || document.hidden) return;
		requestCaptureWatch(id).then(
			(view) => {
				if (!stopped) onView?.(view);
			},
			() => {
				// Server unreachable or input deleted; the next renewal retries.
			}
		);
	};
	renew();
	const timer = setInterval(renew, RENEW_MS);
	document.addEventListener('visibilitychange', renew);
	return () => {
		stopped = true;
		clearInterval(timer);
		document.removeEventListener('visibilitychange', renew);
	};
}
