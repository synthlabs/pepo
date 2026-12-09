export type Point = readonly [number, number];
export type TooltipSide = 'top' | 'right' | 'bottom' | 'left';
export type RectLike = Pick<
	DOMRectReadOnly,
	'left' | 'right' | 'top' | 'bottom' | 'width' | 'height'
>;

export function isPointInPolygon(point: Point, polygon: readonly Point[]): boolean {
	const [x, y] = point;
	let isInside = false;
	for (let i = 0, j = polygon.length - 1; i < polygon.length; j = i++) {
		const [xi, yi] = polygon[i] ?? [0, 0];
		const [xj, yj] = polygon[j] ?? [0, 0];
		const intersect = yi >= y !== yj >= y && x <= ((xj - xi) * (y - yi)) / (yj - yi) + xi;
		if (intersect) isInside = !isInside;
	}
	return isInside;
}

export function isInsideRect(point: Point, rect: RectLike): boolean {
	return (
		point[0] >= rect.left &&
		point[0] <= rect.right &&
		point[1] >= rect.top &&
		point[1] <= rect.bottom
	);
}

export function getTooltipSide(triggerRect: RectLike, contentRect: RectLike): TooltipSide {
	const triggerCenterX = triggerRect.left + triggerRect.width / 2;
	const triggerCenterY = triggerRect.top + triggerRect.height / 2;
	const contentCenterX = contentRect.left + contentRect.width / 2;
	const contentCenterY = contentRect.top + contentRect.height / 2;
	const deltaX = contentCenterX - triggerCenterX;
	const deltaY = contentCenterY - triggerCenterY;
	if (Math.abs(deltaX) > Math.abs(deltaY)) {
		return deltaX > 0 ? 'right' : 'left';
	}
	return deltaY > 0 ? 'bottom' : 'top';
}

function flipSide(side: TooltipSide): TooltipSide {
	switch (side) {
		case 'top':
			return 'bottom';
		case 'bottom':
			return 'top';
		case 'left':
			return 'right';
		case 'right':
			return 'left';
	}
}

function getCorridorPolygon(
	triggerRect: RectLike,
	contentRect: RectLike,
	side: TooltipSide,
	buffer: number
): Point[] {
	switch (side) {
		case 'top':
			return [
				[Math.min(triggerRect.left, contentRect.left) - buffer, triggerRect.top],
				[Math.min(triggerRect.left, contentRect.left) - buffer, contentRect.bottom],
				[Math.max(triggerRect.right, contentRect.right) + buffer, contentRect.bottom],
				[Math.max(triggerRect.right, contentRect.right) + buffer, triggerRect.top]
			];
		case 'bottom':
			return [
				[Math.min(triggerRect.left, contentRect.left) - buffer, triggerRect.bottom],
				[Math.min(triggerRect.left, contentRect.left) - buffer, contentRect.top],
				[Math.max(triggerRect.right, contentRect.right) + buffer, contentRect.top],
				[Math.max(triggerRect.right, contentRect.right) + buffer, triggerRect.bottom]
			];
		case 'left':
			return [
				[triggerRect.left, Math.min(triggerRect.top, contentRect.top) - buffer],
				[contentRect.right, Math.min(triggerRect.top, contentRect.top) - buffer],
				[contentRect.right, Math.max(triggerRect.bottom, contentRect.bottom) + buffer],
				[triggerRect.left, Math.max(triggerRect.bottom, contentRect.bottom) + buffer]
			];
		case 'right':
			return [
				[triggerRect.right, Math.min(triggerRect.top, contentRect.top) - buffer],
				[contentRect.left, Math.min(triggerRect.top, contentRect.top) - buffer],
				[contentRect.left, Math.max(triggerRect.bottom, contentRect.bottom) + buffer],
				[triggerRect.right, Math.max(triggerRect.bottom, contentRect.bottom) + buffer]
			];
	}
}

function getSafePolygon(
	exitPoint: Point,
	targetRect: RectLike,
	side: TooltipSide,
	exitTarget: 'content' | 'trigger',
	buffer: number
): Point[] {
	const pad = buffer * 4;
	const [x, y] = exitPoint;
	const effectiveSide = exitTarget === 'trigger' ? flipSide(side) : side;
	switch (effectiveSide) {
		case 'top':
			return [
				[x - pad, y + pad],
				[x + pad, y + pad],
				[targetRect.right + pad, targetRect.bottom],
				[targetRect.right + pad, targetRect.top],
				[targetRect.left - pad, targetRect.top],
				[targetRect.left - pad, targetRect.bottom]
			];
		case 'bottom':
			return [
				[x - pad, y - pad],
				[x + pad, y - pad],
				[targetRect.right + pad, targetRect.top],
				[targetRect.right + pad, targetRect.bottom],
				[targetRect.left - pad, targetRect.bottom],
				[targetRect.left - pad, targetRect.top]
			];
		case 'left':
			return [
				[x + pad, y - pad],
				[x + pad, y + pad],
				[targetRect.right, targetRect.bottom + pad],
				[targetRect.left, targetRect.bottom + pad],
				[targetRect.left, targetRect.top - pad],
				[targetRect.right, targetRect.top - pad]
			];
		case 'right':
			return [
				[x - pad, y - pad],
				[x - pad, y + pad],
				[targetRect.left, targetRect.bottom + pad],
				[targetRect.right, targetRect.bottom + pad],
				[targetRect.right, targetRect.top - pad],
				[targetRect.left, targetRect.top - pad]
			];
	}
}

export function isPointInSafeTransit(options: {
	point: Point;
	exitPoint: Point;
	exitTarget: 'content' | 'trigger';
	triggerRect: RectLike;
	contentRect: RectLike;
	buffer?: number;
}): boolean {
	const { point, exitPoint, exitTarget, triggerRect, contentRect, buffer = 1 } = options;
	const targetRect = exitTarget === 'content' ? contentRect : triggerRect;
	if (isInsideRect(point, targetRect)) return true;

	const side = getTooltipSide(triggerRect, contentRect);
	const corridor = getCorridorPolygon(triggerRect, contentRect, side, buffer);
	if (isPointInPolygon(point, corridor)) return true;

	const safePoly = getSafePolygon(exitPoint, targetRect, side, exitTarget, buffer);
	return isPointInPolygon(point, safePoly);
}
