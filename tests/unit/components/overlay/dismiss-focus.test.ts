import { flushSync, mount, tick, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { AuthPermissionsState, AuthPhase } from '#lib/bindings.ts';

const reportCloseHandlers = vi.hoisted(() => ({
	current: null as (() => void) | null
}));
const authPermissionsHarness = vi.hoisted(() => ({
	store: null as { ready: boolean; obj: AuthPermissionsState } | null
}));

vi.mock('$utils/inbound', () => ({
	ReportWizard: (_anchor: unknown, props: { onclose?: () => void }) => {
		reportCloseHandlers.current = props.onclose ?? null;
		return {};
	}
}));
vi.mock('#lib/stores/auth-permissions.svelte.ts', async () => {
	const { createAuthPermissionsMock } =
		await import('../../../support/unit/auth-permissions-mock.svelte');
	const store = createAuthPermissionsMock();
	authPermissionsHarness.store = store;
	return {
		authPermissions: store,
		hasScopeUpdateAvailable: (state: AuthPermissionsState) =>
			state.scope_status === 'update_available'
	};
});
vi.mock('#lib/stores/notifications.svelte.ts', () => ({
	sessionNotifications: {
		ready: true,
		obj: { latest_sequence: 0, last_read_sequence: 0, seen_sequences: [], items: [] }
	},
	countUnreadNotifications: () => 0,
	formatAvatarUnreadBadge: () => null,
	formatMenuUnreadBadge: () => null
}));

import {
	focusAppDismissTarget,
	isExternalFocusableTarget,
	resolveAppDismissFocusTarget
} from '#lib/overlay/dismiss-focus.ts';
import {
	ContentOverlayController,
	type AppOverlayPanel
} from '#lib/overlay/content-overlay.svelte.ts';
import NavUserDismissFixture from '../../../support/unit/fixtures/nav-user-dismiss.svelte';

let mounted: ReturnType<typeof mount> | undefined;

async function flushUi() {
	for (let pass = 0; pass < 3; pass++) {
		flushSync();
		await tick();
	}
}

beforeEach(() => {
	reportCloseHandlers.current = null;
	if (authPermissionsHarness.store) {
		authPermissionsHarness.store.ready = true;
		authPermissionsHarness.store.obj = {
			account_user_id: '2',
			account_login: 'jerod',
			scope_status: 'up_to_date',
			desired_scopes: ['user:read:chat'],
			granted_scopes: ['user:read:chat'],
			missing_scopes: [],
			extra_scopes: [],
			upgrade: { kind: 'idle' }
		};
	}
	vi.stubGlobal('matchMedia', () => ({
		matches: false,
		media: '',
		addEventListener() {},
		removeEventListener() {},
		dispatchEvent: () => false
	}));
});

afterEach(async () => {
	if (mounted) {
		await unmount(mounted);
		mounted = undefined;
	}
	await flushUi();
	document.body.replaceChildren();
	vi.unstubAllGlobals();
	vi.restoreAllMocks();
});

describe('dismiss-focus helpers', () => {
	it('prefers enabled chat input inside main and falls back to main on Home or when input is unavailable', () => {
		const main = document.createElement('main');
		main.setAttribute('data-app-main', '');
		main.tabIndex = -1;
		document.body.append(main);

		expect(resolveAppDismissFocusTarget()).toBe(main);
		expect(focusAppDismissTarget()).toBe(main);
		expect(document.activeElement).toBe(main);

		const chatInput = document.createElement('input');
		chatInput.setAttribute('data-chat-input', '');
		main.append(chatInput);

		expect(resolveAppDismissFocusTarget()).toBe(chatInput);
		expect(focusAppDismissTarget()).toBe(chatInput);
		expect(document.activeElement).toBe(chatInput);

		chatInput.disabled = true;
		expect(resolveAppDismissFocusTarget()).toBe(main);

		chatInput.disabled = false;
		chatInput.setAttribute('hidden', '');
		expect(resolveAppDismissFocusTarget()).toBe(main);
	});

	it('identifies external focusable controls while excluding non-focusable nodes and trigger root', () => {
		const trigger = document.createElement('button');
		const avatarSpan = document.createElement('span');
		trigger.append(avatarSpan);

		const externalButton = document.createElement('button');
		const externalLabel = document.createElement('span');
		externalButton.append(externalLabel);

		const plainDiv = document.createElement('div');
		const inertContainer = document.createElement('div');
		inertContainer.setAttribute('inert', '');
		const inertButton = document.createElement('button');
		inertContainer.append(inertButton);

		document.body.append(trigger, externalButton, plainDiv, inertContainer);

		expect(isExternalFocusableTarget(externalButton, trigger)).toBe(true);
		expect(isExternalFocusableTarget(externalLabel, trigger)).toBe(true);
		expect(isExternalFocusableTarget(trigger, trigger)).toBe(false);
		expect(isExternalFocusableTarget(avatarSpan, trigger)).toBe(false);
		expect(isExternalFocusableTarget(plainDiv, trigger)).toBe(false);
		expect(isExternalFocusableTarget(inertButton, trigger)).toBe(false);
		expect(isExternalFocusableTarget(null, trigger)).toBe(false);
	});
});

describe('NavUser dismiss focus behavior', () => {
	async function mountFixture(inChat: boolean, authPhase: AuthPhase = 'authorized') {
		const container = document.createElement('div');
		document.body.append(container);
		const contentOverlay = new ContentOverlayController<AppOverlayPanel>();
		mounted = mount(NavUserDismissFixture, {
			target: container,
			props: { inChat, authPhase, contentOverlay }
		});
		await flushUi();
		return { contentOverlay };
	}

	async function openAccountMenu() {
		const trigger = document.querySelector<HTMLButtonElement>('[data-account-menu-trigger]')!;
		trigger.focus();
		trigger.click();
		await flushUi();
		expect(document.querySelector('[data-account-menu-content][data-state="open"]')).not.toBeNull();
		return trigger;
	}

	it('focuses main on Home when dismissing account menu, overlay, or report sheet', async () => {
		const { contentOverlay } = await mountFixture(false);
		const main = document.querySelector<HTMLElement>('main[data-app-main]')!;

		// Escape from account menu focuses main, not avatar trigger.
		const trigger = await openAccountMenu();
		document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
		await flushUi();
		expect(document.querySelector('[data-account-menu-content][data-state="open"]')).toBeNull();
		expect(document.activeElement).toBe(main);
		expect(document.activeElement).not.toBe(trigger);

		// Opening Settings from menu wires dynamic dismiss focus to main on close.
		await openAccountMenu();
		const settingsItem = Array.from(
			document.querySelectorAll<HTMLElement>('[role="menuitem"]')
		).find((el) => el.textContent?.trim() === 'Settings')!;
		settingsItem.click();
		await flushUi();
		expect(contentOverlay.panel).toBe('settings');
		contentOverlay.close({ immediate: true });
		await flushUi();
		expect(document.activeElement).toBe(main);

		// Opening Report a bug sheet and closing via onclose focuses main.
		await openAccountMenu();
		const reportItem = Array.from(document.querySelectorAll<HTMLElement>('[role="menuitem"]')).find(
			(el) => el.textContent?.trim() === 'Report a bug'
		)!;
		reportItem.click();
		await flushUi();
		expect(reportCloseHandlers.current).not.toBeNull();
		reportCloseHandlers.current!();
		await flushUi();
		expect(document.activeElement).toBe(main);
	});

	it('focuses chat input in chat rooms when dismissing account menu, overlay, or report sheet', async () => {
		const { contentOverlay } = await mountFixture(true);
		const chatInput = document.querySelector<HTMLInputElement>('[data-chat-input]')!;

		// Escape from account menu focuses chat input.
		await openAccountMenu();
		document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
		await flushUi();
		expect(document.activeElement).toBe(chatInput);

		// Opening Notifications -> morphing to Settings -> closing focuses chat input.
		await openAccountMenu();
		document.querySelector<HTMLElement>('[data-account-menu-notifications]')!.click();
		await flushUi();
		expect(contentOverlay.panel).toBe('notifications');
		contentOverlay.open('settings', { settingsCategory: 'notifications' });
		contentOverlay.close({ immediate: true });
		await flushUi();
		expect(document.activeElement).toBe(chatInput);

		// Report a bug sheet Escape focuses chat input.
		await openAccountMenu();
		const reportItem = Array.from(document.querySelectorAll<HTMLElement>('[role="menuitem"]')).find(
			(el) => el.textContent?.trim() === 'Report a bug'
		)!;
		reportItem.click();
		await flushUi();
		document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
		await flushUi();
		expect(document.activeElement).toBe(chatInput);
	});

	it('does not steal focus when dismissing the account menu onto another focusable control', async () => {
		await mountFixture(true);
		const externalControl = document.querySelector<HTMLButtonElement>('[data-external-control]')!;
		const chatInput = document.querySelector<HTMLInputElement>('[data-chat-input]')!;

		await openAccountMenu();
		externalControl.dispatchEvent(
			new PointerEvent('pointerdown', {
				bubbles: true,
				cancelable: true,
				pointerType: 'mouse',
				clientX: 100,
				clientY: 100
			})
		);
		await new Promise((resolve) => setTimeout(resolve, 25));
		await flushUi();

		expect(document.querySelector('[data-account-menu-content][data-state="open"]')).toBeNull();
		expect(document.activeElement).toBe(externalControl);
		expect(document.activeElement).not.toBe(chatInput);
	});

	it('closes any open or transitioning content overlay immediately when opening the account menu without stealing focus', async () => {
		const { contentOverlay } = await mountFixture(true);
		const chatInput = document.querySelector<HTMLInputElement>('[data-chat-input]')!;

		// Open Notifications from account menu and settle to open.
		await openAccountMenu();
		document.querySelector<HTMLElement>('[data-account-menu-notifications]')!.click();
		await flushUi();
		expect(contentOverlay.panel).toBe('notifications');
		contentOverlay.markOpen();
		expect(contentOverlay.phase).toBe('open');

		// Clicking the avatar trigger closes Notifications immediately without returning focus to chat input.
		await openAccountMenu();
		expect(contentOverlay.phase).toBe('closed');
		expect(contentOverlay.panel).toBeNull();
		expect(document.activeElement).not.toBe(chatInput);

		// Dismissing the swapped-in account menu via Escape still focuses chat input.
		document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
		await flushUi();
		expect(document.querySelector('[data-account-menu-content][data-state="open"]')).toBeNull();
		expect(document.activeElement).toBe(chatInput);

		// Same swap behavior when Settings is open.
		await openAccountMenu();
		const settingsItem = Array.from(
			document.querySelectorAll<HTMLElement>('[role="menuitem"]')
		).find((el) => el.textContent?.trim() === 'Settings')!;
		settingsItem.click();
		await flushUi();
		expect(contentOverlay.panel).toBe('settings');
		contentOverlay.markOpen();

		await openAccountMenu();
		expect(contentOverlay.phase).toBe('closed');
		expect(contentOverlay.panel).toBeNull();
		expect(document.activeElement).not.toBe(chatInput);

		// Opening the account menu mid-opening cancels the opening overlay cleanly.
		document.querySelector<HTMLElement>('[data-account-menu-notifications]')!.click();
		await flushUi();
		expect(contentOverlay.phase).toBe('opening');
		await openAccountMenu();
		expect(contentOverlay.phase).toBe('closed');
		expect(contentOverlay.panel).toBeNull();

		// Opening the account menu mid-closing clears pending return focus so finishClose cannot steal focus.
		document.querySelector<HTMLElement>('[data-account-menu-notifications]')!.click();
		await flushUi();
		contentOverlay.markOpen();
		contentOverlay.close();
		expect(contentOverlay.phase).toBe('closing');
		await openAccountMenu();
		expect(contentOverlay.phase).toBe('closed');
		expect(contentOverlay.panel).toBeNull();
		contentOverlay.finishClose();
		expect(document.activeElement).not.toBe(chatInput);
	});

	it('unwinds Settings and Notifications back to the account menu with item focus, then dismisses menu on Back', async () => {
		const { contentOverlay } = await mountFixture(true);
		const chatInput = document.querySelector<HTMLInputElement>('[data-chat-input]')!;

		// Direct Account menu -> Back closes menu and focuses chat input.
		await openAccountMenu();
		expect(contentOverlay.trail).toHaveLength(1);
		expect(contentOverlay.stepBack()).toBe(false);
		await flushUi();
		expect(document.querySelector('[data-account-menu-content][data-state="open"]')).toBeNull();
		expect(document.activeElement).toBe(chatInput);

		// Account menu -> Settings -> Back returns to menu focusing Settings item.
		await openAccountMenu();
		document.querySelector<HTMLElement>('[data-account-menu-settings]')!.click();
		await flushUi();
		expect(contentOverlay.panel).toBe('settings');
		expect(contentOverlay.backLabel).toBe('Back to account menu');

		expect(contentOverlay.stepBack()).toBe(true);
		contentOverlay.finishClose();
		await flushUi();
		expect(document.querySelector('[data-account-menu-content][data-state="open"]')).not.toBeNull();
		expect(document.activeElement?.hasAttribute('data-account-menu-settings')).toBe(true);

		// Next Back dismisses account menu and focuses chat input.
		expect(contentOverlay.stepBack()).toBe(false);
		await flushUi();
		expect(document.querySelector('[data-account-menu-content][data-state="open"]')).toBeNull();
		expect(document.activeElement).toBe(chatInput);

		// Account menu -> Notifications -> Back returns to menu focusing Notifications item.
		await openAccountMenu();
		document.querySelector<HTMLElement>('[data-account-menu-notifications]')!.click();
		await flushUi();
		expect(contentOverlay.panel).toBe('notifications');

		expect(contentOverlay.stepBack()).toBe(true);
		contentOverlay.finishClose();
		await flushUi();
		expect(document.querySelector('[data-account-menu-content][data-state="open"]')).not.toBeNull();
		expect(document.activeElement?.hasAttribute('data-account-menu-notifications')).toBe(true);

		expect(contentOverlay.stepBack()).toBe(false);
		await flushUi();
		expect(document.activeElement).toBe(chatInput);
	});

	it('shows Permissions update available in account menu, deep-links to Settings -> App, and restores focus on Back', async () => {
		const { contentOverlay } = await mountFixture(true);

		// Up-to-date permissions render static "Signed in" without an interactive update item.
		await openAccountMenu();
		expect(document.querySelector('[data-account-menu-permissions-update]')).toBeNull();
		expect(document.querySelector('[data-account-menu-content]')?.textContent).toContain(
			'Signed in'
		);

		// Switching scope_status to update_available swaps the status line to the interactive item.
		authPermissionsHarness.store!.obj = {
			...authPermissionsHarness.store!.obj,
			scope_status: 'update_available',
			desired_scopes: ['user:read:chat', 'user:read:moderated_channels'],
			missing_scopes: ['user:read:moderated_channels']
		};
		await flushUi();

		const updateItem = document.querySelector<HTMLElement>(
			'[data-account-menu-permissions-update]'
		);
		expect(updateItem).not.toBeNull();
		expect(updateItem?.textContent?.trim()).toBe('Permissions update available');

		// Clicking it opens Settings -> App targeting the Update permissions button.
		updateItem!.click();
		await flushUi();
		expect(contentOverlay.panel).toBe('settings');
		expect(contentOverlay.settingsCategory).toBe('app');
		expect(contentOverlay.peekPendingOpenFocusSelector()).toBe('[data-update-permissions-button]');

		// Returning via Back reopens the account menu and focuses the permissions update item.
		expect(contentOverlay.stepBack()).toBe(true);
		contentOverlay.finishClose();
		await flushUi();
		expect(document.querySelector('[data-account-menu-content][data-state="open"]')).not.toBeNull();
		expect(document.activeElement?.hasAttribute('data-account-menu-permissions-update')).toBe(true);

		// Open again, simulate permissions becoming up to date, and verify Back falls back to Settings.
		document.querySelector<HTMLElement>('[data-account-menu-permissions-update]')!.click();
		await flushUi();
		authPermissionsHarness.store!.obj = {
			...authPermissionsHarness.store!.obj,
			scope_status: 'up_to_date',
			granted_scopes: ['user:read:chat', 'user:read:moderated_channels'],
			missing_scopes: []
		};
		await flushUi();

		expect(contentOverlay.stepBack()).toBe(true);
		contentOverlay.finishClose();
		await flushUi();
		expect(document.querySelector('[data-account-menu-permissions-update]')).toBeNull();
		expect(document.activeElement?.hasAttribute('data-account-menu-settings')).toBe(true);
	});

	it('keeps static Reauthentication needed when signed out even if scope_status is update_available', async () => {
		authPermissionsHarness.store!.obj = {
			...authPermissionsHarness.store!.obj,
			scope_status: 'update_available',
			missing_scopes: ['user:read:moderated_channels']
		};
		await mountFixture(true, 'unauthorized');

		await openAccountMenu();
		expect(document.querySelector('[data-account-menu-permissions-update]')).toBeNull();
		expect(document.querySelector('[data-account-menu-content]')?.textContent).toContain(
			'Reauthentication needed'
		);
	});
});
