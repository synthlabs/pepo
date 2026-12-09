const MAX_SPACER_PX = 10;
const PHYSICAL_PRECISION = 10_000;
const PHYSICAL_ROUNDING_BIAS = 1 / PHYSICAL_PRECISION;

function getOriginSpacerForDelta(
	currentHeightPx: number,
	deltaHeightPx: number,
	devicePixelRatio: number
): number {
	if (!Number.isFinite(devicePixelRatio) || devicePixelRatio <= 0) return 0;

	for (let periodPx = 1; periodPx <= MAX_SPACER_PX; periodPx++) {
		const physicalPeriod = Math.round(periodPx * devicePixelRatio);
		if (
			physicalPeriod === 0 ||
			Math.abs(periodPx * devicePixelRatio - physicalPeriod) > PHYSICAL_ROUNDING_BIAS
		)
			continue;

		const physicalHeight = (currentHeightPx + deltaHeightPx) * devicePixelRatio;
		const wrapped = ((physicalHeight % physicalPeriod) + physicalPeriod) % physicalPeriod;
		const remainder =
			(Math.round(wrapped * PHYSICAL_PRECISION) / PHYSICAL_PRECISION) % physicalPeriod;

		// Keep layout quantization from rounding an exact remainder down.
		return remainder === 0 ? 0 : (remainder + PHYSICAL_ROUNDING_BIAS) / devicePixelRatio;
	}

	return 0;
}

export function getHistoryOriginSpacer(
	currentHeightPx: number,
	removedHeightsPx: readonly number[],
	devicePixelRatio: number
): number {
	const removedHeightPx = removedHeightsPx.reduce((sum, height) => sum + height, 0);
	return getOriginSpacerForDelta(currentHeightPx, removedHeightPx, devicePixelRatio);
}

export function getPrependHistoryOriginSpacer(
	currentHeightPx: number,
	addedHeightPx: number,
	devicePixelRatio: number
): number {
	if (!Number.isFinite(addedHeightPx) || addedHeightPx <= 0) return currentHeightPx;
	return getOriginSpacerForDelta(currentHeightPx, -addedHeightPx, devicePixelRatio);
}

export function measureHistoryOriginSpacer(
	spacer: HTMLElement | undefined,
	messageRows: Iterable<HTMLElement>,
	removedKeys: ReadonlySet<string>,
	devicePixelRatio: number
): number {
	const rows = Array.from(messageRows);
	const removed = (row: HTMLElement) => removedKeys.has(row.dataset.chatMessageIndex ?? '');
	if (rows.every(removed)) return 0;

	return getHistoryOriginSpacer(
		spacer?.getBoundingClientRect().height ?? 0,
		rows.filter(removed).map((row) => row.getBoundingClientRect().height),
		devicePixelRatio
	);
}

export function measurePrefixHistoryOriginSpacer(
	spacer: HTMLElement | undefined,
	messageRows: ArrayLike<HTMLElement>,
	removedCount: number,
	devicePixelRatio: number
): number {
	const currentSpacerHeight = spacer?.getBoundingClientRect().height ?? 0;
	if (removedCount <= 0) return currentSpacerHeight;
	if (removedCount >= messageRows.length) return 0;

	const firstRemovedRect = messageRows[0].getBoundingClientRect();
	const firstRetainedRect = messageRows[removedCount].getBoundingClientRect();
	if (
		Number.isFinite(firstRemovedRect.top) &&
		Number.isFinite(firstRetainedRect.top) &&
		firstRetainedRect.top >= firstRemovedRect.top
	) {
		return getHistoryOriginSpacer(
			currentSpacerHeight,
			[firstRetainedRect.top - firstRemovedRect.top],
			devicePixelRatio
		);
	}

	const removedHeights: number[] = [];
	for (let index = 0; index < removedCount; index++) {
		removedHeights.push(messageRows[index].getBoundingClientRect().height);
	}
	return getHistoryOriginSpacer(currentSpacerHeight, removedHeights, devicePixelRatio);
}
