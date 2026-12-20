export const DEFAULT_ROW_HEIGHT_PX = 28;
export const DEFAULT_TRANSLATION_EXTRA_PX = 24;
export const DEFAULT_DIVIDER_HEIGHT_PX = 24;
export const FALLBACK_VIEWPORT_HEIGHT_PX = 600;
export const MIN_OVERSCAN_PX = 400;
const HYSTERESIS_FACTOR = 0.25;
const HEIGHT_EPSILON_PX = 0.01;

export interface VirtualItem {
	index: number;
	hasTranslation?: boolean;
}

export interface VirtualSelectionKeys {
	min: number;
	max: number;
}

export interface VirtualRangeInput {
	scrollTop: number;
	viewportHeight: number;
	pinned: boolean;
	selectionKeys?: VirtualSelectionKeys | null;
	force?: boolean;
}

export interface VirtualRangeResult {
	start: number;
	end: number;
	topSpacerPx: number;
	bottomSpacerPx: number;
	totalHeightPx: number;
	changed: boolean;
}

export class ChatVirtualizer {
	private items: readonly VirtualItem[] = [];
	private positionByKey = new Map<number, number>();
	private heights = new Map<number, number>();
	private dividerAfterPosition: number | null = null;
	private dividerHeightPx = DEFAULT_DIVIDER_HEIGHT_PX;
	private offsets = new Float64Array(1);
	private rangeStart = 0;
	private rangeEnd = 0;
	private hasRange = false;

	get count(): number {
		return this.items.length;
	}

	get start(): number {
		return this.rangeStart;
	}

	get end(): number {
		return this.rangeEnd;
	}

	get totalHeightPx(): number {
		return this.offsets[this.items.length] ?? 0;
	}

	get topSpacerPx(): number {
		return this.offsets[this.rangeStart] ?? 0;
	}

	get bottomSpacerPx(): number {
		return Math.max(0, this.totalHeightPx - (this.offsets[this.rangeEnd] ?? 0));
	}

	positionOf(key: number): number | undefined {
		return this.positionByKey.get(key);
	}

	offsetOfPosition(position: number): number {
		const clamped = Math.max(0, Math.min(position, this.items.length));
		return this.offsets[clamped] ?? 0;
	}

	measurePrefixHeight(count: number): number {
		const clamped = Math.max(0, Math.min(count, this.items.length));
		return this.offsets[clamped] ?? 0;
	}

	syncItems(items: readonly VirtualItem[], dividerAfterPosition: number | null): void {
		this.items = items;
		this.dividerAfterPosition =
			dividerAfterPosition !== null &&
			dividerAfterPosition >= 0 &&
			dividerAfterPosition < items.length
				? dividerAfterPosition
				: null;

		const nextPositions = new Map<number, number>();
		for (let i = 0; i < items.length; i++) {
			nextPositions.set(items[i].index, i);
		}
		this.positionByKey = nextPositions;

		for (const key of this.heights.keys()) {
			if (!nextPositions.has(key)) this.heights.delete(key);
		}

		this.rebuildOffsets();

		if (items.length === 0) {
			this.rangeStart = 0;
			this.rangeEnd = 0;
			this.hasRange = false;
		} else {
			this.rangeStart = Math.max(0, Math.min(this.rangeStart, items.length));
			this.rangeEnd = Math.max(this.rangeStart, Math.min(this.rangeEnd, items.length));
		}
	}

	recordHeight(key: number, heightPx: number): number {
		if (!Number.isFinite(heightPx) || heightPx <= 0) return 0;
		const pos = this.positionByKey.get(key);
		if (pos === undefined) return 0;

		const prevEffective = this.heights.get(key) ?? this.estimateItemHeight(this.items[pos]);
		const delta = heightPx - prevEffective;
		if (Math.abs(delta) < HEIGHT_EPSILON_PX) {
			if (!this.heights.has(key)) this.heights.set(key, heightPx);
			return 0;
		}

		this.heights.set(key, heightPx);
		for (let i = pos + 1; i < this.offsets.length; i++) {
			this.offsets[i] += delta;
		}
		return delta;
	}

	recordDividerHeight(heightPx: number): number {
		if (!Number.isFinite(heightPx) || heightPx <= 0) return 0;
		const delta = heightPx - this.dividerHeightPx;
		if (Math.abs(delta) < HEIGHT_EPSILON_PX) return 0;

		this.dividerHeightPx = heightPx;
		if (this.dividerAfterPosition !== null) {
			for (let i = this.dividerAfterPosition + 1; i < this.offsets.length; i++) {
				this.offsets[i] += delta;
			}
		}
		return delta;
	}

	invalidateHeight(key: number): number {
		const prev = this.heights.get(key);
		if (prev === undefined) return 0;
		const pos = this.positionByKey.get(key);
		this.heights.delete(key);
		if (pos === undefined) return 0;

		const nextEstimate = this.estimateItemHeight(this.items[pos]);
		const delta = nextEstimate - prev;
		if (Math.abs(delta) >= HEIGHT_EPSILON_PX) {
			for (let i = pos + 1; i < this.offsets.length; i++) {
				this.offsets[i] += delta;
			}
		}
		return delta;
	}

	invalidateAllHeights(): void {
		if (this.heights.size === 0) return;
		this.heights.clear();
		this.rebuildOffsets();
	}

	reset(): void {
		this.items = [];
		this.positionByKey.clear();
		this.heights.clear();
		this.dividerAfterPosition = null;
		this.offsets = new Float64Array(1);
		this.rangeStart = 0;
		this.rangeEnd = 0;
		this.hasRange = false;
	}

	computeRange(input: VirtualRangeInput): VirtualRangeResult {
		const n = this.items.length;
		if (n === 0) {
			const changed = this.rangeStart !== 0 || this.rangeEnd !== 0 || this.hasRange;
			this.rangeStart = 0;
			this.rangeEnd = 0;
			this.hasRange = false;
			return {
				start: 0,
				end: 0,
				topSpacerPx: 0,
				bottomSpacerPx: 0,
				totalHeightPx: 0,
				changed
			};
		}

		const vp = input.viewportHeight > 0 ? input.viewportHeight : FALLBACK_VIEWPORT_HEIGHT_PX;
		const overscan = Math.max(vp, MIN_OVERSCAN_PX);
		const total = this.totalHeightPx;

		let nextStart: number;
		let nextEnd: number;

		if (input.pinned) {
			nextEnd = n;
			const visibleTop = Math.max(0, total - vp);
			const targetTop = Math.max(0, visibleTop - overscan);
			const targetStart = this.indexAtOffset(targetTop);

			if (!input.force && this.hasRange && this.rangeStart < n) {
				const mountedTop = this.offsets[this.rangeStart];
				const bufferAbove = visibleTop - mountedTop;
				const enoughAbove = this.rangeStart === 0 || bufferAbove >= overscan * 0.5;
				const notExcessiveAbove = bufferAbove <= overscan * 1.5;
				nextStart = enoughAbove && notExcessiveAbove ? this.rangeStart : targetStart;
			} else {
				nextStart = targetStart;
			}
		} else {
			const maxTop = Math.max(0, total - vp);
			const clampedScrollTop = Math.max(0, Math.min(input.scrollTop, maxTop));
			const visibleTop = clampedScrollTop;
			const visibleBottom = clampedScrollTop + vp;
			const targetStart = this.indexAtOffset(Math.max(0, visibleTop - overscan));
			const targetEnd = Math.min(n, this.indexAtOffset(visibleBottom + overscan) + 1);

			if (!input.force && this.hasRange && this.rangeStart < this.rangeEnd && this.rangeEnd <= n) {
				const mountedTop = this.offsets[this.rangeStart];
				const mountedBottom = this.offsets[this.rangeEnd];
				const margin = vp * HYSTERESIS_FACTOR;
				const topOk = this.rangeStart === 0 || mountedTop <= visibleTop - margin;
				const bottomOk = this.rangeEnd === n || mountedBottom >= visibleBottom + margin;
				const spanOk = mountedBottom - mountedTop <= vp + overscan * 3.5;

				if (topOk && bottomOk && spanOk) {
					nextStart = this.rangeStart;
					nextEnd = this.rangeEnd;
				} else {
					nextStart = targetStart;
					nextEnd = targetEnd;
				}
			} else {
				nextStart = targetStart;
				nextEnd = targetEnd;
			}
		}

		if (input.selectionKeys) {
			const minPos = this.positionByKey.get(input.selectionKeys.min);
			const maxPos = this.positionByKey.get(input.selectionKeys.max);
			if (minPos !== undefined && maxPos !== undefined) {
				const low = Math.min(minPos, maxPos);
				const high = Math.max(minPos, maxPos);
				nextStart = Math.min(nextStart, low);
				nextEnd = Math.max(nextEnd, high + 1);
			} else if (minPos !== undefined) {
				nextStart = Math.min(nextStart, minPos);
				nextEnd = Math.max(nextEnd, minPos + 1);
			} else if (maxPos !== undefined) {
				nextStart = Math.min(nextStart, maxPos);
				nextEnd = Math.max(nextEnd, maxPos + 1);
			}
		}

		nextStart = Math.max(0, Math.min(nextStart, n - 1));
		nextEnd = Math.max(nextStart + 1, Math.min(nextEnd, n));

		const changed = !this.hasRange || nextStart !== this.rangeStart || nextEnd !== this.rangeEnd;
		this.rangeStart = nextStart;
		this.rangeEnd = nextEnd;
		this.hasRange = true;

		return {
			start: nextStart,
			end: nextEnd,
			topSpacerPx: this.offsets[nextStart],
			bottomSpacerPx: Math.max(0, total - this.offsets[nextEnd]),
			totalHeightPx: total,
			changed
		};
	}

	private estimateItemHeight(item: VirtualItem): number {
		return item.hasTranslation
			? DEFAULT_ROW_HEIGHT_PX + DEFAULT_TRANSLATION_EXTRA_PX
			: DEFAULT_ROW_HEIGHT_PX;
	}

	private rebuildOffsets(): void {
		const n = this.items.length;
		if (this.offsets.length !== n + 1) {
			this.offsets = new Float64Array(n + 1);
		}
		this.offsets[0] = 0;
		for (let i = 0; i < n; i++) {
			const item = this.items[i];
			const h = this.heights.get(item.index) ?? this.estimateItemHeight(item);
			const divider = i === this.dividerAfterPosition ? this.dividerHeightPx : 0;
			this.offsets[i + 1] = this.offsets[i] + h + divider;
		}
	}

	private indexAtOffset(offsetPx: number): number {
		const n = this.items.length;
		if (n === 0 || offsetPx <= 0) return 0;
		if (offsetPx >= this.offsets[n]) return n - 1;

		let low = 0;
		let high = n - 1;
		while (low < high) {
			const mid = (low + high + 1) >>> 1;
			if (this.offsets[mid] <= offsetPx) low = mid;
			else high = mid - 1;
		}
		return low;
	}
}
