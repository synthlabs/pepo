import { IsMobile } from '#lib/hooks/is-mobile.svelte.ts';
import { getContext, setContext } from 'svelte';
import { SIDEBAR_KEYBOARD_SHORTCUT } from './constants.js';

type Getter<T> = () => T;
export type SidebarVisualState = 'expanded' | 'expanding' | 'collapsing' | 'collapsed';

export type SidebarStateProps = {
	/**
	 * A getter function that returns the current open state of the sidebar.
	 * We use a getter function here to support `bind:open` on the `Sidebar.Provider`
	 * component.
	 */
	open: Getter<boolean>;

	/**
	 * A function that sets the open state of the sidebar. To support `bind:open`, we need
	 * a source of truth for changing the open state to ensure it will be synced throughout
	 * the sub-components and any `bind:` references.
	 */
	setOpen: (open: boolean) => void;
};

class SidebarState {
	readonly props: SidebarStateProps;
	open = $derived.by(() => this.props.open());
	openMobile = $state(false);
	onMobileDismiss: (() => void) | null = null;
	setOpen: SidebarStateProps['setOpen'];
	#isMobile: IsMobile;
	#settledOpen = $state(true);
	#widthTransitioning = $state(false);
	state: 'expanded' | 'collapsed' = $derived.by(() => (this.open ? 'expanded' : 'collapsed'));
	visualState: SidebarVisualState = $derived.by(() => {
		if (!this.isMobile && (this.#widthTransitioning || this.open !== this.#settledOpen)) {
			return this.open ? 'expanding' : 'collapsing';
		}
		return this.state;
	});

	constructor(props: SidebarStateProps) {
		this.setOpen = props.setOpen;
		this.#isMobile = new IsMobile();
		this.props = props;
		this.#settledOpen = props.open();
	}

	beginWidthTransition() {
		this.#widthTransitioning = true;
	}

	settleWidthTransition(open: boolean) {
		this.#settledOpen = open;
		this.#widthTransitioning = false;
	}

	// Convenience getter for checking if the sidebar is mobile
	// without this, we would need to use `sidebar.isMobile.current` everywhere
	get isMobile() {
		return this.#isMobile.current;
	}

	// Event handler to apply to the `<svelte:window>`
	handleShortcutKeydown = (e: KeyboardEvent) => {
		if (e.key === SIDEBAR_KEYBOARD_SHORTCUT && (e.metaKey || e.ctrlKey)) {
			e.preventDefault();
			this.toggle();
		}
	};

	setOpenMobile = (value: boolean) => {
		if (value) this.onMobileDismiss = null;
		this.openMobile = value;
	};

	toggle = () => {
		return this.#isMobile.current ? (this.openMobile = !this.openMobile) : this.setOpen(!this.open);
	};
}

const SYMBOL_KEY = 'scn-sidebar';

/**
 * Instantiates a new `SidebarState` instance and sets it in the context.
 *
 * @param props The constructor props for the `SidebarState` class.
 * @returns  The `SidebarState` instance.
 */
export function setSidebar(props: SidebarStateProps): SidebarState {
	return setContext(Symbol.for(SYMBOL_KEY), new SidebarState(props));
}

/**
 * Retrieves the `SidebarState` instance from the context. This is a class instance,
 * so you cannot destructure it.
 * @returns The `SidebarState` instance.
 */
export function useSidebar(): SidebarState {
	return getContext(Symbol.for(SYMBOL_KEY));
}
