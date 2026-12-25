import { flushSync, mount, tick, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ChannelCache, ChannelStatus } from '#lib/bindings.ts';
import { NetworkStatusController } from '#lib/network/status.svelte.ts';

const mocks = vi.hoisted(() => ({
	goto: vi.fn(),
	logout: vi.fn(async () => ({ status: 'ok', data: null })),
	page: { url: new URL('http://localhost/app') },
	authState: {
		ready: true,
		obj: {
			phase: 'authorized' as const,
			device_code: '',
			verification_uri: '',
			token: {
				access_token: 'a',
				client_id: 'c',
				login: 'jerod',
				user_id: '2',
				refresh_token: null,
				expires_in: 3600,
				profile_image_url: ''
			}
		}
	}
}));

const storeHarness = vi.hoisted(() => ({
	cache: null as { ready: boolean; obj: ChannelCache } | null
}));

vi.mock('$app/state', async () => {
	const { createPageMock } = await import('../../support/unit/channel-cache-mock.svelte');
	const pageState = createPageMock();
	mocks.page = pageState;
	return { page: pageState };
});
vi.mock('$app/navigation', () => ({ goto: mocks.goto }));
vi.mock('$app/paths', () => ({
	resolve: (path: string) => (path.startsWith('/') ? path : '/' + path)
}));
vi.mock('$utils/log', () => ({ default: { debug: vi.fn(), error: vi.fn() } }));
vi.mock('$utils/inbound', () => ({
	ReportWizard: () => ({})
}));
vi.mock('#lib/bindings.ts', () => ({
	commands: { logout: mocks.logout }
}));
vi.mock('#lib/bindings.ts', () => ({
	commands: { logout: mocks.logout }
}));
vi.mock('#lib/stores/auth.svelte.ts', () => ({
	authState: mocks.authState
}));
vi.mock('#lib/stores/channel-cache.svelte.ts', async () => {
	const { createChannelCacheMock } = await import('../../support/unit/channel-cache-mock.svelte');
	const cache = createChannelCacheMock();
	storeHarness.cache = cache;
	return { channelCache: cache };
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
vi.mock('#lib/stores/auth-permissions.svelte.ts', async () => {
	const { createAuthPermissionsMock } =
		await import('../../support/unit/auth-permissions-mock.svelte');
	return {
		authPermissions: createAuthPermissionsMock(),
		hasScopeUpdateAvailable: (state: { scope_status: string }) =>
			state.scope_status === 'update_available'
	};
});

import AppSidebarFixture from '../../support/unit/fixtures/app-sidebar.svelte';

function makeChannel(overrides: Partial<ChannelStatus> = {}): ChannelStatus {
	return {
		broadcaster_id: '1',
		login: 'maya',
		display_name: 'Maya',
		profile_image_url: 'https://example.com/maya.png',
		is_live: false,
		is_partner: false,
		is_followed: true,
		is_joined: false,
		is_watched: false,
		stream: null,
		...overrides
	};
}

let component: ReturnType<typeof mount> | undefined;
const originalGetAnimations = Object.getOwnPropertyDescriptor(Element.prototype, 'getAnimations');

async function flushUi() {
	flushSync();
	await tick();
	flushSync();
}

beforeEach(() => {
	mocks.goto.mockReset();
	mocks.logout.mockClear();
	mocks.page.url = new URL('http://localhost/app');
	if (storeHarness.cache) {
		storeHarness.cache.ready = true;
		storeHarness.cache.obj = {
			providers: {
				twitch: {
					channels: {},
					load_state: 'idle',
					last_refreshed_at: null
				}
			}
		};
	}
	vi.stubGlobal('matchMedia', () => ({
		matches: false,
		media: '',
		addEventListener() {},
		removeEventListener() {},
		dispatchEvent: () => false
	}));
	vi.stubGlobal(
		'ResizeObserver',
		class {
			observe() {}
			unobserve() {}
			disconnect() {}
		}
	);
	Object.defineProperty(Element.prototype, 'getAnimations', {
		configurable: true,
		value: () => []
	});
});

afterEach(async () => {
	if (component) await unmount(component);
	component = undefined;
	await flushUi();
	document.body.replaceChildren();
	vi.unstubAllGlobals();
	if (originalGetAnimations) {
		Object.defineProperty(Element.prototype, 'getAnimations', originalGetAnimations);
	} else {
		Reflect.deleteProperty(Element.prototype, 'getAnimations');
	}
});

async function render(network?: NetworkStatusController) {
	const target = document.createElement('div');
	document.body.append(target);
	component = mount(AppSidebarFixture, { target, props: { open: true, network } });
	await flushUi();
}

function followingLinks(): HTMLAnchorElement[] {
	return Array.from(
		document.querySelectorAll<HTMLAnchorElement>('[data-sidebar-following-list] a')
	);
}

describe('AppSidebar driven by SyncedState<ChannelCache>', () => {
	it('renders persisted followed channels immediately on mount without waiting on RPCs', async () => {
		storeHarness.cache!.obj = {
			providers: {
				twitch: {
					channels: {
						zeta: makeChannel({ broadcaster_id: '2', login: 'zeta', display_name: 'Zeta' }),
						maya: makeChannel({
							broadcaster_id: '1',
							login: 'maya',
							display_name: 'Maya',
							is_live: true,
							stream: {
								game_id: 'g',
								game_name: 'Game',
								id: 's1',
								language: 'en',
								is_mature: false,
								started_at: '2026-01-01T00:00:00Z',
								tags: [],
								thumbnail_url: '',
								title: 'Live stream',
								user_id: '1',
								user_name: 'Maya',
								user_login: 'maya',
								viewer_count: 120
							}
						})
					},
					load_state: 'loading',
					last_refreshed_at: 1700000000000
				}
			}
		};

		await render();

		expect(followingLinks().map((a) => a.getAttribute('href'))).toEqual([
			'/app/chat/twitch/maya',
			'/app/chat/twitch/zeta'
		]);
		expect(document.querySelector('[data-sidebar-following-state]')).toBeNull();
	});

	it('recovers from loading -> error -> ready without remounting and opens shared Background activity', async () => {
		const network = new NetworkStatusController();
		const showSpy = vi.spyOn(network, 'show');
		storeHarness.cache!.obj = {
			providers: {
				twitch: {
					channels: {},
					load_state: 'loading',
					last_refreshed_at: null
				}
			}
		};

		await render(network);
		expect(document.querySelector('[data-sidebar-following-state="loading"]')).not.toBeNull();

		storeHarness.cache!.obj = {
			providers: {
				twitch: {
					channels: {},
					load_state: 'error',
					last_refreshed_at: null
				}
			}
		};
		await flushUi();
		expect(document.querySelector('[data-sidebar-following-state="error"]')).not.toBeNull();

		const button = document.querySelector<HTMLButtonElement>(
			'[data-sidebar-open-background-activity]'
		);
		expect(button).not.toBeNull();
		button!.click();
		expect(showSpy).toHaveBeenCalledWith(button);

		storeHarness.cache!.obj = {
			providers: {
				twitch: {
					channels: {
						maya: makeChannel({ login: 'maya', display_name: 'Maya' })
					},
					load_state: 'ready',
					last_refreshed_at: 1700000000000
				}
			}
		};
		await flushUi();

		expect(document.querySelector('[data-sidebar-following-state]')).toBeNull();
		expect(followingLinks().map((a) => a.getAttribute('href'))).toEqual(['/app/chat/twitch/maya']);
	});

	it('keeps cached followed channels visible when a background refresh fails', async () => {
		storeHarness.cache!.obj = {
			providers: {
				twitch: {
					channels: {
						maya: makeChannel({ login: 'maya', display_name: 'Maya' })
					},
					load_state: 'error',
					last_refreshed_at: 1700000000000
				}
			}
		};

		await render();
		expect(followingLinks().map((a) => a.getAttribute('href'))).toEqual(['/app/chat/twitch/maya']);
		expect(document.querySelector('[data-sidebar-following-state="error"]')).toBeNull();
	});

	it('reacts to follow/unfollow, metadata updates, search, and empty state', async () => {
		storeHarness.cache!.obj = {
			providers: {
				twitch: {
					channels: {
						korean: makeChannel({ broadcaster_id: '1', login: 'korean', display_name: '마야' }),
						maya: makeChannel({ broadcaster_id: '2', login: 'maya', display_name: 'Maya' })
					},
					load_state: 'ready',
					last_refreshed_at: 1700000000000
				}
			}
		};

		await render();
		const searchInput = document.querySelector<HTMLInputElement>('#search')!;
		searchInput.value = '마야';
		searchInput.dispatchEvent(new Event('input', { bubbles: true }));
		await flushUi();
		expect(followingLinks().map((a) => a.getAttribute('href'))).toEqual([
			'/app/chat/twitch/korean'
		]);

		searchInput.value = 'nomatch';
		searchInput.dispatchEvent(new Event('input', { bubbles: true }));
		await flushUi();
		expect(document.querySelector('[data-sidebar-following-state="no-matches"]')).not.toBeNull();

		searchInput.value = '';
		searchInput.dispatchEvent(new Event('input', { bubbles: true }));
		await flushUi();

		storeHarness.cache!.obj = {
			providers: {
				twitch: {
					channels: {
						maya: makeChannel({
							broadcaster_id: '2',
							login: 'maya',
							display_name: 'Maya Updated',
							profile_image_url: 'https://example.com/updated.png'
						})
					},
					load_state: 'ready',
					last_refreshed_at: 1700000001000
				}
			}
		};
		await flushUi();
		expect(followingLinks()).toHaveLength(1);
		expect(followingLinks()[0].textContent).toContain('Maya Updated');

		storeHarness.cache!.obj = {
			providers: {
				twitch: {
					channels: {},
					load_state: 'ready',
					last_refreshed_at: 1700000002000
				}
			}
		};
		await flushUi();
		expect(document.querySelector('[data-sidebar-following-state="empty"]')).not.toBeNull();
	});

	it('shows only the active non-followed route in the extra group and navigates cleanly on search submit', async () => {
		mocks.page.url = new URL('http://localhost/app/chat/twitch/Summit1G');
		storeHarness.cache!.obj = {
			providers: {
				twitch: {
					channels: {
						maya: makeChannel({ broadcaster_id: '1', login: 'maya', is_followed: true }),
						summit1g: makeChannel({
							broadcaster_id: '2',
							login: 'summit1g',
							display_name: 'summit1g',
							is_followed: false,
							is_joined: true
						}),
						other_guest: makeChannel({
							broadcaster_id: '3',
							login: 'other_guest',
							display_name: 'Other Guest',
							is_followed: false,
							is_joined: true
						})
					},
					load_state: 'ready',
					last_refreshed_at: 1700000000000
				}
			}
		};

		await render();
		const extraLinks = Array.from(
			document.querySelectorAll<HTMLAnchorElement>('[data-sidebar-extra-channel] a')
		);
		expect(extraLinks.map((a) => a.getAttribute('href'))).toEqual(['/app/chat/twitch/summit1g']);
		expect(followingLinks().map((a) => a.getAttribute('href'))).toEqual(['/app/chat/twitch/maya']);

		mocks.page.url = new URL('http://localhost/app');
		await flushUi();
		expect(document.querySelector('[data-sidebar-extra-channel]')).toBeNull();

		const searchInput = document.querySelector<HTMLInputElement>('#search')!;
		searchInput.value = ' Lirik ';
		searchInput.dispatchEvent(new Event('input', { bubbles: true }));
		searchInput.closest('form')!.requestSubmit();
		await flushUi();
		expect(mocks.goto).toHaveBeenCalledWith('/app/chat/twitch/lirik');
	});
});

describe('AppSidebar active channel indicator', () => {
	const originalGetBoundingClientRect = Element.prototype.getBoundingClientRect;

	function mockSidebarGeometry() {
		Element.prototype.getBoundingClientRect = function () {
			const el = this as HTMLElement;
			const content = document.querySelector<HTMLElement>('[data-sidebar="content"]');
			const listWrap = content?.firstElementChild as HTMLElement | null;
			if (el === listWrap) {
				return {
					x: 0,
					y: 48,
					top: 48,
					left: 0,
					right: 256,
					bottom: 448,
					width: 256,
					height: 400,
					toJSON: () => ({})
				} as DOMRect;
			}
			if (el.matches('[data-sidebar="menu-item"]')) {
				const extraGroup = el.closest('[data-sidebar-extra-channel]');
				if (extraGroup) {
					return {
						x: 8,
						y: 52,
						top: 52,
						left: 8,
						right: 248,
						bottom: 92,
						width: 240,
						height: 40,
						toJSON: () => ({})
					} as DOMRect;
				}
				const followingItems = Array.from(
					document.querySelectorAll<HTMLElement>(
						'[data-sidebar-following-list] [data-sidebar="menu-item"]'
					)
				);
				const index = followingItems.indexOf(el);
				if (index >= 0) {
					const extraOffset = document.querySelector('[data-sidebar-extra-channel]') ? 56 : 0;
					const top = 48 + extraOffset + 36 + index * 48;
					return {
						x: 8,
						y: top,
						top,
						left: 8,
						right: 248,
						bottom: top + 40,
						width: 240,
						height: 40,
						toJSON: () => ({})
					} as DOMRect;
				}
			}
			return originalGetBoundingClientRect.call(this);
		};
	}

	afterEach(() => {
		Element.prototype.getBoundingClientRect = originalGetBoundingClientRect;
	});

	function indicatorEl(): HTMLElement {
		const el = document.querySelector<HTMLElement>('[data-sidebar-active-indicator]');
		expect(el).not.toBeNull();
		return el!;
	}

	it('slides on channel switches across followed and unfollowed groups and snaps on reorders or search', async () => {
		mockSidebarGeometry();
		mocks.page.url = new URL('http://localhost/app/chat/twitch/alpha');
		storeHarness.cache!.obj = {
			providers: {
				twitch: {
					channels: {
						alpha: makeChannel({ broadcaster_id: '1', login: 'alpha', display_name: 'Alpha' }),
						beta: makeChannel({ broadcaster_id: '2', login: 'beta', display_name: 'Beta' }),
						gamma: makeChannel({ broadcaster_id: '3', login: 'gamma', display_name: 'Gamma' }),
						guest: makeChannel({
							broadcaster_id: '4',
							login: 'guest',
							display_name: 'Guest',
							is_followed: false,
							is_joined: true
						})
					},
					load_state: 'ready',
					last_refreshed_at: 1700000000000
				}
			}
		};

		await render();

		// Initial mount snaps to Alpha without sliding.
		expect(indicatorEl().dataset.state).toBe('visible');
		expect(indicatorEl().dataset.sliding).toBe('false');
		expect(indicatorEl().style.transform).toBe('translateY(36px)');
		expect(indicatorEl().style.height).toBe('40px');
		expect(
			document.querySelector('a[href="/app/chat/twitch/alpha"]')?.getAttribute('aria-current')
		).toBe('page');

		// Switching within Following slides to Gamma.
		mocks.page.url = new URL('http://localhost/app/chat/twitch/gamma');
		await flushUi();
		expect(indicatorEl().dataset.state).toBe('visible');
		expect(indicatorEl().dataset.sliding).toBe('true');
		expect(indicatorEl().style.transform).toBe('translateY(132px)');

		// Switching to an unfollowed channel slides across the Following header into extra_channel.
		mocks.page.url = new URL('http://localhost/app/chat/twitch/guest');
		await flushUi();
		expect(indicatorEl().dataset.state).toBe('visible');
		expect(indicatorEl().dataset.sliding).toBe('true');
		expect(indicatorEl().style.transform).toBe('translateY(4px)');

		// Switching back to a followed channel slides down across the Following header.
		mocks.page.url = new URL('http://localhost/app/chat/twitch/gamma');
		await flushUi();
		expect(indicatorEl().dataset.state).toBe('visible');
		expect(indicatorEl().dataset.sliding).toBe('true');
		expect(indicatorEl().style.transform).toBe('translateY(132px)');

		// Live status reorder moves Gamma to the top of Following without sliding.
		storeHarness.cache!.obj = {
			...storeHarness.cache!.obj,
			providers: {
				twitch: {
					...storeHarness.cache!.obj.providers.twitch!,
					channels: {
						...storeHarness.cache!.obj.providers.twitch?.channels,
						gamma: makeChannel({
							broadcaster_id: '3',
							login: 'gamma',
							display_name: 'Gamma',
							is_live: true
						})
					}
				}
			}
		};
		await flushUi();
		expect(indicatorEl().dataset.state).toBe('visible');
		expect(indicatorEl().dataset.sliding).toBe('false');
		expect(indicatorEl().style.transform).toBe('translateY(36px)');

		// Switching to Beta (now index 2 -> 132px) then filtering via search shifts Beta up without sliding.
		mocks.page.url = new URL('http://localhost/app/chat/twitch/beta');
		await flushUi();
		expect(indicatorEl().dataset.sliding).toBe('true');
		expect(indicatorEl().style.transform).toBe('translateY(132px)');

		const searchInput = document.querySelector<HTMLInputElement>('#search')!;
		searchInput.value = 'beta';
		searchInput.dispatchEvent(new Event('input', { bubbles: true }));
		await flushUi();
		expect(indicatorEl().dataset.state).toBe('visible');
		expect(indicatorEl().dataset.sliding).toBe('false');
		expect(indicatorEl().style.transform).toBe('translateY(36px)');

		// Filtering out the active channel hides the indicator in place.
		searchInput.value = 'alpha';
		searchInput.dispatchEvent(new Event('input', { bubbles: true }));
		await flushUi();
		expect(indicatorEl().dataset.state).toBe('hidden');
		expect(indicatorEl().style.transform).toBe('translateY(36px)');

		// Clearing search restores Beta in place without sliding.
		searchInput.value = '';
		searchInput.dispatchEvent(new Event('input', { bubbles: true }));
		await flushUi();
		expect(indicatorEl().dataset.state).toBe('visible');
		expect(indicatorEl().dataset.sliding).toBe('false');
		expect(indicatorEl().style.transform).toBe('translateY(132px)');

		// Leaving to /app hides in place; entering Alpha snaps to Alpha without sliding.
		mocks.page.url = new URL('http://localhost/app');
		await flushUi();
		expect(indicatorEl().dataset.state).toBe('hidden');
		expect(indicatorEl().style.transform).toBe('translateY(132px)');

		mocks.page.url = new URL('http://localhost/app/chat/twitch/alpha');
		await flushUi();
		expect(indicatorEl().dataset.state).toBe('visible');
		expect(indicatorEl().dataset.sliding).toBe('false');
		expect(indicatorEl().style.transform).toBe('translateY(84px)');
	});
});
