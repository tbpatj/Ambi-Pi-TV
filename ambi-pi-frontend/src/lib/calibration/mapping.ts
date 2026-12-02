import type { EdgeMapping, ScreenEdge, SourceConfig } from '$lib/types/ledDevice';

/**
 * A segment is one stretch of a screen edge (a "zone", stored as 0–1 along the
 * edge) assigned to a run of LEDs. It maps 1:1 to a backend `EdgeMapping`.
 *
 * Zones are a UI idea only: the backend just sees fractions. The zone presets
 * (whole / halves / thirds) set `edgeStart`/`edgeEnd`; users can then nudge
 * them, e.g. when the strip starts 40% of the way along instead of the middle.
 *
 * Direction, seen from the front of the TV: top/bottom run left→right and
 * left/right run top→bottom. `ledStart` sits at the zone's start. `reversed`
 * flips that, so `ledEnd` sits at the zone's start instead.
 */
export interface Segment {
	id: string;
	edge: ScreenEdge;
	edgeStart: number;
	edgeEnd: number;
	ledStart: number;
	ledEnd: number;
	reversed: boolean;
	/**
	 * LEDs (one decimal) between the zone's first LED (at `edgeStart`) and
	 * where the screen actually begins, e.g. behind the TV's frame. Those
	 * LEDs hold the start colour. 0.3 = the screen starts 30% of the way
	 * from the first LED to the second.
	 */
	padStart: number;
	/** Same at the `edgeEnd` end. */
	padEnd: number;
	color: SegmentColor;
}

export interface SegmentColor {
	name: string;
	/** Sent to the LEDs during live preview. */
	rgb: [number, number, number];
	/** CSS colour for the UI. */
	css: string;
}

export const SEGMENT_COLORS: SegmentColor[] = [
	{ name: 'Cyan', rgb: [0, 200, 255], css: '#22d3ee' },
	{ name: 'Emerald', rgb: [0, 255, 120], css: '#34d399' },
	{ name: 'Amber', rgb: [255, 150, 0], css: '#fbbf24' },
	{ name: 'Fuchsia', rgb: [255, 0, 200], css: '#e879f9' },
	{ name: 'Rose', rgb: [255, 30, 60], css: '#fb7185' },
	{ name: 'Lime', rgb: [150, 255, 0], css: '#a3e635' },
	{ name: 'Violet', rgb: [120, 60, 255], css: '#a78bfa' },
	{ name: 'Sky', rgb: [40, 120, 255], css: '#60a5fa' }
];

export const EDGES: ScreenEdge[] = ['top', 'right', 'bottom', 'left'];

export const EDGE_LABELS: Record<ScreenEdge, string> = {
	top: 'Top',
	bottom: 'Bottom',
	left: 'Left',
	right: 'Right'
};

/** How a zone's direction reads on screen, for labels. */
export const EDGE_DIRECTION: Record<ScreenEdge, [string, string]> = {
	top: ['left', 'right'],
	bottom: ['left', 'right'],
	left: ['top', 'bottom'],
	right: ['top', 'bottom']
};

export const ZONE_PRESETS = [
	{ label: 'Whole edge', zones: 1 },
	{ label: 'Halves', zones: 2 },
	{ label: 'Thirds', zones: 3 },
	{ label: 'Quarters', zones: 4 }
] as const;

/** Share of the perimeter each edge takes on a 16:9 screen; used for default LED counts. */
const EDGE_SHARE: Record<ScreenEdge, number> = {
	top: 16 / 50,
	bottom: 16 / 50,
	left: 9 / 50,
	right: 9 / 50
};

let nextId = 0;
const newId = () => `seg-${Date.now().toString(36)}-${nextId++}`;

const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));
const round3 = (v: number) => Math.round(v * 1000) / 1000;
const round1 = (v: number) => Math.round(v * 10) / 10;

/** Most padding a zone can take at one end, leaving at least 0.1 LED of screen. */
export function maxPadding(segment: Segment, otherEnd: number): number {
	return Math.max(0, round1(ledSpan(segment) - 1 - otherEnd - 0.1));
}

/** Padding clamped so the zone keeps some screen, e.g. after its LED range shrank. */
export function clampPadding(segment: Segment): { padStart: number; padEnd: number } {
	const padStart = Math.min(round1(Math.max(0, segment.padStart)), maxPadding(segment, 0));
	const padEnd = Math.min(round1(Math.max(0, segment.padEnd)), maxPadding(segment, padStart));
	return { padStart, padEnd };
}

export function nextColor(segments: Segment[]): SegmentColor {
	const used = new Set(segments.map((s) => s.color.name));
	return (
		SEGMENT_COLORS.find((c) => !used.has(c.name)) ??
		SEGMENT_COLORS[segments.length % SEGMENT_COLORS.length]
	);
}

export function ledSpan(segment: Pick<Segment, 'ledStart' | 'ledEnd'>): number {
	return Math.abs(segment.ledEnd - segment.ledStart) + 1;
}

/** For each LED, how many segments cover it. */
export function coverage(ledCount: number, segments: Segment[]): number[] {
	const counts = new Array<number>(ledCount).fill(0);
	for (const s of segments) {
		const lo = clamp(Math.min(s.ledStart, s.ledEnd), 0, ledCount - 1);
		const hi = clamp(Math.max(s.ledStart, s.ledEnd), 0, ledCount - 1);
		for (let i = lo; i <= hi; i++) counts[i]++;
	}
	return counts;
}

export function coverageStats(ledCount: number, segments: Segment[]) {
	const counts = coverage(ledCount, segments);
	let mapped = 0;
	let overlapping = 0;
	for (const c of counts) {
		if (c > 0) mapped++;
		if (c > 1) overlapping++;
	}
	return { mapped, overlapping, free: ledCount - mapped };
}

/** First run of unassigned LEDs at least `length` long (or the longest run). */
export function findFreeRange(
	ledCount: number,
	segments: Segment[],
	length: number
): { start: number; end: number } {
	const counts = coverage(ledCount, segments);
	let best = { start: 0, end: Math.max(0, Math.min(length, ledCount) - 1), size: 0 };
	let runStart = -1;
	for (let i = 0; i <= ledCount; i++) {
		const free = i < ledCount && counts[i] === 0;
		if (free && runStart < 0) runStart = i;
		if (!free && runStart >= 0) {
			const size = i - runStart;
			if (size >= length) return { start: runStart, end: runStart + length - 1 };
			if (size > best.size) best = { start: runStart, end: i - 1, size };
			runStart = -1;
		}
	}
	return { start: best.start, end: best.end };
}

/** A new segment covering the whole edge, on the next free LEDs. */
export function createWholeEdgeSegment(
	edge: ScreenEdge,
	ledCount: number,
	segments: Segment[]
): Segment {
	const length = Math.max(1, Math.round(ledCount * EDGE_SHARE[edge]));
	const { start, end } = findFreeRange(ledCount, segments, length);
	return {
		id: newId(),
		edge,
		edgeStart: 0,
		edgeEnd: 1,
		ledStart: start,
		ledEnd: end,
		reversed: false,
		padStart: 0,
		padEnd: 0,
		color: nextColor(segments)
	};
}

/** A new segment on the part of `edge` no other segment covers yet. */
export function createSegmentInGap(
	edge: ScreenEdge,
	ledCount: number,
	segments: Segment[]
): Segment {
	const onEdge = segments.filter((s) => s.edge === edge).sort((a, b) => a.edgeStart - b.edgeStart);
	// Largest uncovered stretch of the edge.
	let gap = { start: 0, end: 1 };
	let cursor = 0;
	let bestSize = 0;
	for (const s of [...onEdge, { edgeStart: 1, edgeEnd: 1 }]) {
		if (s.edgeStart - cursor > bestSize) {
			bestSize = s.edgeStart - cursor;
			gap = { start: cursor, end: s.edgeStart };
		}
		cursor = Math.max(cursor, s.edgeEnd);
	}
	if (bestSize < 0.01) gap = { start: 0, end: 1 };
	const length = Math.max(1, Math.round(ledCount * EDGE_SHARE[edge] * (gap.end - gap.start)));
	const { start, end } = findFreeRange(ledCount, segments, length);
	return {
		id: newId(),
		edge,
		edgeStart: round3(gap.start),
		edgeEnd: round3(gap.end),
		ledStart: start,
		ledEnd: end,
		reversed: false,
		padStart: 0,
		padEnd: 0,
		color: nextColor(segments)
	};
}

/**
 * Replace an edge's segments with `zones` equal zones. The LEDs the edge used
 * before are shared out across the new zones (in order), so splitting a mapped
 * edge keeps it mapped and you only fine-tune.
 */
export function splitEdge(
	edge: ScreenEdge,
	zones: number,
	ledCount: number,
	segments: Segment[]
): Segment[] {
	const others = segments.filter((s) => s.edge !== edge);
	const onEdge = segments.filter((s) => s.edge === edge);

	let lo: number;
	let hi: number;
	if (onEdge.length > 0) {
		lo = Math.min(...onEdge.map((s) => Math.min(s.ledStart, s.ledEnd)));
		hi = Math.max(...onEdge.map((s) => Math.max(s.ledStart, s.ledEnd)));
	} else {
		const whole = createWholeEdgeSegment(edge, ledCount, others);
		lo = whole.ledStart;
		hi = whole.ledEnd;
	}
	const total = hi - lo + 1;
	const created: Segment[] = [];
	for (let z = 0; z < zones; z++) {
		const ledFrom = lo + Math.floor((total * z) / zones);
		const ledTo = lo + Math.floor((total * (z + 1)) / zones) - 1;
		created.push({
			id: newId(),
			edge,
			edgeStart: round3(z / zones),
			edgeEnd: round3((z + 1) / zones),
			ledStart: ledFrom,
			ledEnd: Math.max(ledFrom, ledTo),
			reversed: false,
			padStart: 0,
			padEnd: 0,
			color: nextColor([...others, ...created])
		});
	}
	return [...others, ...created];
}

export function toEdgeMappings(segments: Segment[]): EdgeMapping[] {
	return segments.map((s) => {
		const { padStart, padEnd } = clampPadding(s);
		return {
			edge: s.edge,
			edge_start: round3(clamp(s.edgeStart, 0, 1)),
			edge_end: round3(clamp(s.edgeEnd, 0, 1)),
			led_start: s.reversed ? s.ledEnd : s.ledStart,
			led_end: s.reversed ? s.ledStart : s.ledEnd,
			...(padStart > 0 && { pad_start: padStart }),
			...(padEnd > 0 && { pad_end: padEnd })
		};
	});
}

/** Rebuild editable segments from a saved capture source. */
export function segmentsFromSource(source: SourceConfig | undefined): Segment[] {
	const segments: Segment[] = [];
	for (const m of source?.edge_mappings ?? []) {
		// Normalise so the zone always reads start→end along the edge, and the
		// LED range always reads low→high; direction goes into `reversed`.
		let edgeStart = m.edge_start;
		let edgeEnd = m.edge_end;
		let ledAtStart = m.led_start;
		let ledAtEnd = m.led_end;
		let padStart = m.pad_start ?? 0;
		let padEnd = m.pad_end ?? 0;
		if (edgeStart > edgeEnd) {
			[edgeStart, edgeEnd] = [edgeEnd, edgeStart];
			[ledAtStart, ledAtEnd] = [ledAtEnd, ledAtStart];
			[padStart, padEnd] = [padEnd, padStart];
		}
		segments.push({
			id: newId(),
			edge: m.edge,
			edgeStart,
			edgeEnd,
			ledStart: Math.min(ledAtStart, ledAtEnd),
			ledEnd: Math.max(ledAtStart, ledAtEnd),
			reversed: ledAtStart > ledAtEnd,
			padStart,
			padEnd,
			color: nextColor(segments)
		});
	}
	return segments;
}

/** Lights the LEDs in a zone's padding (behind the TV frame) in the preview. */
const PADDING_RGB: [number, number, number] = [255, 110, 0];

/**
 * How much of LED `i` (0 = the zone's first LED) is in the padding, 0–1.
 * LEDs fully past the screen edge are 1; the one the edge falls just past
 * blends by the fraction, so every 0.1 step is visible on the strip.
 */
export function paddingAmount(segment: Segment, i: number): number {
	const { padStart, padEnd } = clampPadding(segment);
	const last = ledSpan(segment) - 1;
	return Math.max(clamp(padStart - i, 0, 1), clamp(padEnd - (last - i), 0, 1));
}

/**
 * Pixels for the live preview on the real strip: each segment in its colour,
 * the one being edited at full brightness and the rest dimmed, everything
 * else off. Padding LEDs show amber. The first LED of the active segment
 * flashes white so you can see which way it runs (unless it's padding, where
 * the amber already shows the start).
 */
export function previewPixels(
	ledCount: number,
	segments: Segment[],
	activeId: string | null,
	markStart = true
): [number, number, number][] {
	const pixels: [number, number, number][] = Array.from({ length: ledCount }, () => [0, 0, 0]);
	// Paint the active segment last so it wins where segments overlap.
	const ordered = [
		...segments.filter((s) => s.id !== activeId),
		...segments.filter((s) => s.id === activeId)
	];
	for (const s of ordered) {
		const active = s.id === activeId;
		const scale = active || activeId === null ? 1 : 0.18;
		const color: [number, number, number] = [
			Math.round(s.color.rgb[0] * scale),
			Math.round(s.color.rgb[1] * scale),
			Math.round(s.color.rgb[2] * scale)
		];
		const lo = Math.min(s.ledStart, s.ledEnd);
		const hi = Math.max(s.ledStart, s.ledEnd);
		for (let led = Math.max(lo, 0); led <= Math.min(hi, ledCount - 1); led++) {
			// Position from the zone's first LED, which sits at the From end.
			const pad = paddingAmount(s, s.reversed ? hi - led : led - lo);
			pixels[led] = color.map((c, k) => Math.round(c + (PADDING_RGB[k] * scale - c) * pad)) as [
				number,
				number,
				number
			];
		}
		if (active && markStart && clampPadding(s).padStart === 0) {
			const first = clamp(s.reversed ? s.ledEnd : s.ledStart, 0, ledCount - 1);
			pixels[first] = [255, 255, 255];
		}
	}
	return pixels;
}

export function formatPercent(fraction: number): string {
	return `${Math.round(fraction * 100)}%`;
}
