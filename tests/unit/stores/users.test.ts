import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { ChatTimelineEntry, UserDirectoryState } from '#lib/bindings.ts';
import { activeRoomUsernameLayout, hasUsernameLayoutChange } from '#lib/chat/username-layout.ts';
import { createSyncedStoreMock, MockChannel } from '../../support/unit/synced-store-mock';

const harness = vi.hoisted(() => ({
	mock: null as ReturnType<typeof createSyncedStoreMock> | null,
	capturedErrors: [] as { error: unknown; options?: { source?: string; title?: string } }[]
}));

vi.mock('@tauri-apps/api/core', () => ({
	Channel: MockChannel,
	invoke: async (command: string, args: Record<string, unknown>) => {
		const result = await harness.mock!.invoke(command, args);
		if (result === undefined) throw new Error(`Unexpected command ${command}`);
		return result;
	}
}));

vi.mock('#lib/errors/controller.ts', () => ({
	appErrors: {
		capture(error: unknown, options?: { source?: string; title?: string }) {
			harness.capturedErrors.push({ error, options });
		}
	}
}));

function chatEntry(
	index: number,
	authorId: string,
	authorLogin: string,
	authorName: string,
	mentionLogin?: string
): ChatTimelineEntry {
	return {
		kind: 'chat',
		ts: '2026-12-11T00:00:00Z',
		broadcaster_user_id: 'room1',
		broadcaster_user_login: 'room1',
		broadcaster_user_name: 'Room1',
		chatter_user_id: authorId,
		chatter_user_login: authorLogin,
		chatter_user_name: authorName,
		message_id: `m-${index}`,
		text: mentionLogin ? `@${mentionLogin}` : 'hi',
		fragments: mentionLogin
			? [
					{
						Mention: {
							index: 0,
							text: `@${mentionLogin}`,
							login: mentionLogin,
							user_id: null,
							display_name: null
						}
					}
				]
			: [{ Text: { index: 0, text: 'hi' } }],
		message_type: 'text',
		badges: [],
		color: '#112233',
		translation: null,
		index,
		channel_sequence: index
	};
}

describe('shared reactive usersStore', () => {
	beforeEach(async () => {
		if (harness.mock) {
			const { closeAllSyncedStates } = await import('tauri-svelte-synced-store');
			await closeAllSyncedStates();
		}
		vi.resetModules();
		harness.mock = createSyncedStoreMock();
		harness.capturedErrors = [];
	});

	it('isolates providers, handles explicit color removal vs null fallback, and isolates fine-grained $effect readers on deltas', async () => {
		const { flushSync } = await import('svelte');
		const { observeValues } = await import('../../support/unit/effect-observer.svelte');
		const { usersStore, getUserDirectoryHandle } = await import('#lib/stores/users.svelte.ts');
		const handle = getUserDirectoryHandle();

		const initial: UserDirectoryState = {
			providers: {
				twitch: {
					users: {
						'1': {
							user_id: '1',
							login: 'maya',
							display_name: '마야',
							color: '#123456',
							profile_image_url: 'https://example.com/maya.png',
							profile_url: 'https://www.twitch.tv/maya',
							badges: {
								room1: [
									{
										set_id: 'moderator',
										id: '1',
										info: '',
										badge: {
											set_id: 'moderator',
											id: '1',
											image_url_1x: '',
											image_url_2x: '',
											image_url_4x: '',
											title: 'Moderator',
											description: ''
										}
									}
								]
							}
						},
						'2': {
							user_id: '2',
							login: 'bob',
							display_name: 'Bob',
							color: null,
							profile_image_url: null,
							profile_url: 'https://www.twitch.tv/bob',
							badges: {}
						}
					},
					logins: { maya: '1', bob: '2' }
				},
				other: {
					users: {
						'1': {
							user_id: '1',
							login: 'maya',
							display_name: 'OtherMaya',
							color: '#ff0000',
							profile_image_url: null,
							profile_url: null,
							badges: {}
						}
					},
					logins: { maya: '1' }
				}
			}
		};

		harness.mock!.emitSnapshot('user_directory', initial);
		await usersStore.initialized;

		const maya = usersStore.ref('twitch', {
			userId: null,
			login: 'MAYA',
			displayName: 'Fallback',
			color: '#aaaaaa'
		});
		const otherMaya = usersStore.ref('other', { userId: '1', login: 'maya' });
		const bob = usersStore.ref('twitch', {
			userId: '2',
			login: 'bob',
			displayName: 'BobFallback',
			color: '#abcdef'
		});

		expect(maya.userId).toBe('1');
		expect(maya.displayName).toBe('마야');
		expect(maya.color).toBe('#123456');
		expect(maya.profileImageUrl).toBe('https://example.com/maya.png');
		expect(maya.profileUrl).toBe('https://www.twitch.tv/maya');
		expect(maya.badges('room1')).toHaveLength(1);
		expect(maya.badges('room2')).toBeNull();

		// Separate provider with colliding ID/login stays isolated.
		expect(otherMaya.displayName).toBe('OtherMaya');
		expect(otherMaya.color).toBe('#ff0000');
		expect(otherMaya.profileUrl).toBeNull();

		// Null color preserves fallback color.
		expect(bob.color).toBe('#abcdef');

		// Fine-grained $effect isolation on RFC 6902 deltas:
		const mayaColor = observeValues(() => maya.color);
		const mayaName = observeValues(() => maya.displayName);
		const bobColor = observeValues(() => bob.color);

		flushSync();
		expect(mayaColor.values).toEqual(['#123456']);
		expect(mayaName.values).toEqual(['마야']);
		expect(bobColor.values).toEqual(['#abcdef']);

		// Delta changing ONLY maya.color -> only mayaColor effect re-runs.
		harness.mock!.emitDelta('user_directory', [
			{ op: 'replace', path: '/providers/twitch/users/1/color', value: '' }
		]);
		flushSync();
		// Explicit "" clears fallback color.
		expect(mayaColor.values).toEqual(['#123456', '']);
		expect(mayaName.values).toEqual(['마야']);
		expect(bobColor.values).toEqual(['#abcdef']);

		// Evicting maya restores initial fallback fields.
		harness.mock!.emitDelta('user_directory', [
			{ op: 'remove', path: '/providers/twitch/users/1' },
			{ op: 'remove', path: '/providers/twitch/logins/maya' }
		]);
		flushSync();
		expect(maya.userId).toBeNull();
		expect(maya.displayName).toBe('Fallback');
		expect(maya.color).toBe('#aaaaaa');

		mayaColor.stop();
		mayaName.stop();
		bobColor.stop();
		await handle.release();
	});

	it('gates username layout changes strictly to active-room text and settings', async () => {
		const { tick } = await import('svelte');
		const { createLocalUsersStore } = await import('#lib/stores/users.svelte.ts');
		const { store, state } = createLocalUsersStore({
			providers: {
				twitch: {
					users: {
						'1': {
							user_id: '1',
							login: 'maya',
							display_name: 'Maya',
							color: '#123456',
							profile_image_url: null,
							profile_url: null,
							badges: {}
						},
						'99': {
							user_id: '99',
							login: 'otherroom',
							display_name: 'OtherRoom',
							color: '#654321',
							profile_image_url: null,
							profile_url: null,
							badges: {}
						}
					},
					logins: { maya: '1', otherroom: '99' }
				}
			}
		});

		const msgs = [chatEntry(1, '1', 'maya', 'Maya', 'bob')];
		const opts = {
			showAuthor: true,
			showLogin: true,
			useDisplayNamesInMentions: false,
			boldMentions: true
		};

		const initial = activeRoomUsernameLayout('twitch', msgs, store, opts);

		// Color-only and background-room display name changes do NOT trigger layout changes.
		state.obj.providers.twitch.users['1'].color = '#ff00ff';
		state.obj.providers.twitch.users['99'].display_name = 'RenamedInOtherRoom';
		const afterNoise = activeRoomUsernameLayout('twitch', msgs, store, opts);
		expect(hasUsernameLayoutChange(initial, afterNoise)).toBe(false);

		// Appending a new message or trimming does NOT trigger username layout change.
		const afterAppend = activeRoomUsernameLayout(
			'twitch',
			[...msgs, chatEntry(2, '2', 'bob', 'Bob')],
			store,
			opts
		);
		expect(hasUsernameLayoutChange(afterNoise, afterAppend)).toBe(false);

		// Active-room author display_name change DOES trigger layout change.
		state.obj.providers.twitch.users['1'].display_name = '마야';
		const afterRename = activeRoomUsernameLayout('twitch', msgs, store, opts);
		expect(hasUsernameLayoutChange(afterNoise, afterRename)).toBe(true);

		// Username setting toggle DOES trigger layout change.
		const afterSetting = activeRoomUsernameLayout('twitch', msgs, store, {
			...opts,
			showLogin: false
		});
		expect(hasUsernameLayoutChange(afterRename, afterSetting)).toBe(true);
		await tick();
	});
});
