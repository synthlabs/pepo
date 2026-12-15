import { flushSync, mount, tick, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AppSettings, SessionNotification, SessionNotificationsState } from '$lib/bindings';
import { DEFAULT_APP_SETTINGS } from '$lib/settings';
import type { DeliveryMode, StateUpdatePayload } from 'tauri-svelte-synced-store';
import { createSyncedStoreMock, MockChannel } from '../../../support/unit/synced-store-mock';

const native = vi.hoisted(() => ({
	mock: null as ReturnType<typeof createSyncedStoreMock> | null,
	emitSettings(value: AppSettings) {
		this.mock!.emitSnapshot('app_settings', value);
	}
}));

vi.mock('$app/paths', () => ({ resolve: (path: string) => path }));
vi.mock('@tauri-apps/api/core', () => ({
	Channel: MockChannel,
	invoke: async (
		command: string,
		args: {
			name?: string;
			subscriberId?: string;
			mode?: DeliveryMode;
			channel?: MockChannel;
			state?: StateUpdatePayload<AppSettings>;
		}
	) => {
		if (!native.mock) {
			native.mock = createSyncedStoreMock();
		}
		if (
			command === 'mark_session_notifications_read' ||
			command === 'clear_session_notifications'
		) {
			return null;
		}
		const result = await native.mock.invoke(command, args);
		if (result === undefined) throw new Error(`Unexpected command ${command}`);
		return result;
	}
}));

import NotificationsPanel from '$lib/components/notifications/notifications-panel.svelte';
import { createLocalUsersStore } from '$lib/stores/users.svelte';

let mounted: ReturnType<typeof mount> | undefined;

async function flushUi() {
	for (let pass = 0; pass < 3; pass++) {
		flushSync();
		await tick();
	}
}

function makeMention(
	sequence: number,
	overrides: Partial<Extract<SessionNotification, { kind: 'mention' }>> = {}
): SessionNotification {
	return {
		kind: 'mention',
		sequence,
		provider: 'twitch',
		timestamp: '2026-12-13T12:00:00Z',
		formatted_time: '12:00 PM',
		channel_id: 'ch-maya',
		channel_login: 'maya',
		channel_display_name: 'Maya',
		sender_id: 'u-alex',
		sender_login: 'alex',
		sender_name: 'Alex',
		sender_color: '#34d399',
		badges: [
			{
				set_id: 'moderator',
				id: '1',
				info: '',
				badge: {
					set_id: 'moderator',
					id: '1',
					image_url_1x: 'https://cdn.example/mod-1x.png',
					image_url_2x: 'https://cdn.example/mod-2x.png',
					image_url_4x: 'https://cdn.example/mod-4x.png',
					title: 'Moderator',
					description: 'Channel moderator'
				}
			}
		],
		message_id: `msg-${sequence}`,
		text: 'hey @jerod peepoHey',
		fragments: [
			{ Text: { index: 0, text: 'hey ' } },
			{
				Mention: {
					index: 1,
					text: '@jerod',
					user_id: 'u-jerod',
					login: 'jerod',
					display_name: 'Jerod'
				}
			},
			{ Text: { index: 2, text: ' ' } },
			{
				Emote: {
					index: 3,
					emote: {
						id: 'e-1',
						name: 'peepoHey',
						tier: '',
						emote_type: '',
						emote_set_id: '',
						format: ['static'],
						scale: ['1.0'],
						theme_mode: ['dark'],
						url: 'https://cdn.example/peepoHey.png',
						provider: '7TV',
						scope: 'Channel'
					}
				}
			}
		],
		...overrides
	};
}

function makeWentLive(sequence: number): SessionNotification {
	return {
		kind: 'went_live',
		sequence,
		provider: 'twitch',
		timestamp: '2026-12-13T12:05:00Z',
		formatted_time: '12:05 PM',
		channel_id: 'ch-luna',
		channel_login: 'luna',
		channel_display_name: 'Luna',
		profile_image_url: 'https://cdn.example/luna.png',
		stream_id: `stream-${sequence}`,
		title: 'Evening chill stream',
		game_name: 'Hollow Knight',
		started_at: '2026-12-13T12:05:00Z'
	};
}

beforeEach(async () => {
	vi.spyOn(console, 'log').mockImplementation(() => {});
	if (native.mock) {
		native.emitSettings(structuredClone(DEFAULT_APP_SETTINGS));
	}
	await flushUi();
});

afterEach(async () => {
	if (mounted) {
		await unmount(mounted);
		mounted = undefined;
	}
	document.body.replaceChildren();
	vi.restoreAllMocks();
});

describe('NotificationsPanel', () => {
	it('renders rich mention and went-live rows newest-first, filters by type, and keeps user clicks separate from channel navigation', async () => {
		const host = document.createElement('div');
		document.body.append(host);
		const openedChannels: Array<[string, string]> = [];
		const activatedUsers: string[] = [];
		const readMarks: number[] = [];
		const { store: users } = createLocalUsersStore();

		const state: SessionNotificationsState = {
			latest_sequence: 2,
			last_read_sequence: 1,
			seen_sequences: [],
			items: [makeMention(1), makeWentLive(2)]
		};

		mounted = mount(NotificationsPanel, {
			target: host,
			props: {
				notificationsState: state,
				users,
				onopenchannel: (provider, login) => openedChannels.push([provider, login]),
				onopensettings: () => {},
				onactivateuser: (_provider, target) => activatedUsers.push(target.login),
				onmarkread: (seq) => readMarks.push(seq),
				onclear: () => {}
			}
		});
		await flushUi();

		const rows = Array.from(host.querySelectorAll<HTMLElement>('[data-notification-row]'));
		expect(rows.map((row) => row.dataset.notificationSequence)).toEqual(['2', '1']);
		expect(rows[0].dataset.notificationUnread).toBe('true');
		expect(rows[1].dataset.notificationUnread).toBeUndefined();

		// Rich mention rendering: badge, author username, inline emote.
		expect(host.querySelector('img[alt="peepoHey"]')).not.toBeNull();
		const authorBtn = host.querySelector<HTMLButtonElement>('[data-chat-username="author"]')!;
		expect(authorBtn.textContent?.trim()).toBe('Alex');
		authorBtn.click();
		await flushUi();
		expect(activatedUsers).toEqual(['alex']);
		expect(openedChannels).toEqual([]);

		// Clicking the mention row background opens the channel.
		rows[1].click();
		await flushUi();
		expect(openedChannels).toEqual([['twitch', 'maya']]);

		// Clicking the went-live row opens its channel.
		rows[0].click();
		await flushUi();
		expect(openedChannels).toEqual([
			['twitch', 'maya'],
			['twitch', 'luna']
		]);

		// Type filters narrow the list cleanly.
		host.querySelector<HTMLButtonElement>('[data-notifications-filter="mentions"]')!.click();
		await flushUi();
		expect(host.querySelectorAll('[data-notification-row]').length).toBe(1);
		expect(host.querySelector('[data-notification-row="mention"]')).not.toBeNull();

		host.querySelector<HTMLButtonElement>('[data-notifications-filter="went_live"]')!.click();
		await flushUi();
		expect(host.querySelectorAll('[data-notification-row]').length).toBe(1);
		expect(host.querySelector('[data-notification-row="went_live"]')).not.toBeNull();

		// Read watermark is NOT sent while still open; it flushes once on unmount/close.
		expect(readMarks).toEqual([]);
		await unmount(mounted);
		mounted = undefined;
		expect(readMarks).toEqual([2]);
	});

	it('shows contextual empty states and wires clear and settings actions', async () => {
		const host = document.createElement('div');
		document.body.append(host);
		let settingsOpened = 0;
		let cleared = 0;

		const emptyState: SessionNotificationsState = {
			latest_sequence: 0,
			last_read_sequence: 0,
			seen_sequences: [],
			items: []
		};

		mounted = mount(NotificationsPanel, {
			target: host,
			props: {
				notificationsState: emptyState,
				onopenchannel: () => {},
				onopensettings: () => (settingsOpened += 1),
				onclear: () => (cleared += 1)
			}
		});
		await flushUi();

		const allEmpty = host.querySelector<HTMLElement>('[data-notifications-empty="all"]')!;
		expect(allEmpty).not.toBeNull();
		expect(allEmpty.textContent).toContain('No notifications yet');
		expect(allEmpty.textContent).toContain('Mentions and go-live alerts from this session.');
		expect(host.querySelector('[data-notifications-empty-settings]')).toBeNull();
		const clearBtn = host.querySelector<HTMLButtonElement>('[data-notifications-clear]')!;
		expect(clearBtn.disabled).toBe(true);

		host.querySelector<HTMLButtonElement>('[data-notifications-filter="mentions"]')!.click();
		await flushUi();
		const mentionsEmpty = host.querySelector<HTMLElement>('[data-notifications-empty="mentions"]')!;
		expect(mentionsEmpty).not.toBeNull();
		expect(mentionsEmpty.textContent).toContain('No mentions yet');
		expect(mentionsEmpty.textContent).toContain('Messages with your username in them.');
		expect(host.querySelector('[data-notifications-empty-settings]')).toBeNull();

		host.querySelector<HTMLButtonElement>('[data-notifications-filter="went_live"]')!.click();
		await flushUi();
		const unconfiguredEmpty = host.querySelector<HTMLElement>(
			'[data-notifications-empty="went_live"]'
		)!;
		expect(unconfiguredEmpty).not.toBeNull();
		expect(unconfiguredEmpty.textContent).toContain("Go-live alerts aren't set up");
		expect(unconfiguredEmpty.textContent).toContain(
			'Turn them on and pick which channels to alert on.'
		);
		const emptySettingsBtn = host.querySelector<HTMLButtonElement>(
			'[data-notifications-empty-settings]'
		)!;
		expect(emptySettingsBtn.textContent?.trim()).toBe('Settings');
		emptySettingsBtn.click();
		expect(settingsOpened).toBe(1);

		const configuredSettings = structuredClone(DEFAULT_APP_SETTINGS);
		configuredSettings.notifications.went_live_enabled = true;
		configuredSettings.notifications.went_live_channels = [{ provider: 'twitch', login: 'luna' }];
		native.emitSettings(configuredSettings);
		await flushUi();
		const configuredEmpty = host.querySelector<HTMLElement>(
			'[data-notifications-empty="went_live"]'
		)!;
		expect(configuredEmpty.textContent).toContain('No go-live alerts yet');
		expect(configuredEmpty.textContent).toContain('Updates when a configured channel goes live.');
		expect(host.querySelector('[data-notifications-empty-settings]')).toBeNull();
		expect(cleared).toBe(0);
	});

	it('renders individually seen mentions as read alongside older and newer unread items and flushes read on close', async () => {
		const host = document.createElement('div');
		document.body.append(host);
		const readMarks: number[] = [];
		const { store: users } = createLocalUsersStore();

		const state: SessionNotificationsState = {
			latest_sequence: 4,
			last_read_sequence: 0,
			seen_sequences: [3],
			items: [makeMention(1), makeWentLive(2), makeMention(3), makeMention(4)]
		};

		mounted = mount(NotificationsPanel, {
			target: host,
			props: {
				notificationsState: state,
				users,
				onopenchannel: () => {},
				onopensettings: () => {},
				onmarkread: (seq) => readMarks.push(seq),
				onclear: () => {}
			}
		});
		await flushUi();

		const rows = Array.from(host.querySelectorAll<HTMLElement>('[data-notification-row]')).map(
			(row) => ({
				seq: row.dataset.notificationSequence,
				unread: row.dataset.notificationUnread === 'true'
			})
		);
		expect(rows).toEqual([
			{ seq: '4', unread: true },
			{ seq: '3', unread: false },
			{ seq: '2', unread: true },
			{ seq: '1', unread: true }
		]);

		expect(readMarks).toEqual([]);
		await unmount(mounted);
		mounted = undefined;
		expect(readMarks).toEqual([4]);
	});
});
