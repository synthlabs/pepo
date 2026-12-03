export interface IndicatorRect {
	top: number;
	height: number;
}

const POSITION_EPSILON_PX = 0.5;

export function measureRelativeRect(
	container: HTMLElement | null,
	item: HTMLElement | null
): IndicatorRect | null {
	if (!container || !item) return null;
	const itemRect = item.getBoundingClientRect();
	if (itemRect.height <= 0) return null;
	const containerRect = container.getBoundingClientRect();
	return {
		top: itemRect.top - containerRect.top - container.clientTop,
		height: itemRect.height
	};
}

export class ActiveChannelIndicator {
	top = $state(0);
	height = $state(0);
	visible = $state(false);
	sliding = $state(false);
	animatePresence = $state(false);

	#lastContainer: HTMLElement | null = null;
	#lastActiveKey: string | null = null;
	#presenceFrameId: number | null = null;

	sync(container: HTMLElement | null, activeKey: string | null, item: HTMLElement | null): void {
		if (!container) {
			this.#reset();
			return;
		}

		const rect = measureRelativeRect(container, item);

		if (container !== this.#lastContainer) {
			this.#lastContainer = container;
			this.animatePresence = false;
			this.sliding = false;
			if (rect && activeKey) {
				this.top = rect.top;
				this.height = rect.height;
				this.visible = true;
				this.#lastActiveKey = activeKey;
			} else {
				this.visible = false;
				this.#lastActiveKey = null;
			}
			this.#enablePresenceNextFrame();
			return;
		}

		if (!rect || !activeKey) {
			this.visible = false;
			this.sliding = false;
			this.#lastActiveKey = null;
			return;
		}

		const switchedFromVisible = this.#lastActiveKey !== null && this.#lastActiveKey !== activeKey;
		this.sliding = switchedFromVisible;
		this.top = rect.top;
		this.height = rect.height;
		this.visible = true;
		this.#lastActiveKey = activeKey;
	}

	snap(container: HTMLElement | null, activeKey: string | null, item: HTMLElement | null): void {
		if (!container || container !== this.#lastContainer) return;
		const rect = measureRelativeRect(container, item);
		if (!rect || !activeKey) {
			if (this.visible) {
				this.visible = false;
				this.sliding = false;
				this.#lastActiveKey = null;
			}
			return;
		}
		if (
			this.visible &&
			this.#lastActiveKey === activeKey &&
			Math.abs(rect.top - this.top) < POSITION_EPSILON_PX &&
			Math.abs(rect.height - this.height) < POSITION_EPSILON_PX
		) {
			return;
		}
		this.sliding = false;
		this.top = rect.top;
		this.height = rect.height;
		this.visible = true;
		this.#lastActiveKey = activeKey;
	}

	dispose(): void {
		this.#cancelPresenceFrame();
		this.#reset();
	}

	#enablePresenceNextFrame(): void {
		this.#cancelPresenceFrame();
		if (typeof requestAnimationFrame === 'undefined') {
			this.animatePresence = true;
			return;
		}
		this.#presenceFrameId = requestAnimationFrame(() => {
			this.#presenceFrameId = null;
			this.animatePresence = true;
		});
	}

	#cancelPresenceFrame(): void {
		if (this.#presenceFrameId !== null && typeof cancelAnimationFrame !== 'undefined') {
			cancelAnimationFrame(this.#presenceFrameId);
			this.#presenceFrameId = null;
		}
	}

	#reset(): void {
		this.#lastContainer = null;
		this.#lastActiveKey = null;
		this.visible = false;
		this.sliding = false;
		this.animatePresence = false;
	}
}
