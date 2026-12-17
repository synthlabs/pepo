import { flushSync, mount, unmount } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import Username from '#lib/components/chat/username.svelte';
import UsernameFixture from '../../../support/unit/fixtures/username.svelte';
import { createLocalUsersStore } from '#lib/stores/users.svelte.ts';

describe('username rendering', () => {
	it('updates an unknown mention from observed metadata without changing typed text', async () => {
		const { store, state } = createLocalUsersStore({
			providers: { twitch: { users: {}, logins: {} } }
		});
		const onactivate = vi.fn();
		const target = document.createElement('div');
		const component = mount(UsernameFixture, {
			target,
			props: {
				user: store.ref('twitch', { userId: null, login: 'maya' }),
				kind: 'mention',
				originalText: '@MaYa',
				channelId: 'room',
				channelLogin: 'room',
				onactivate
			}
		});
		try {
			const button = target.querySelector('button')!;
			expect(button.textContent).toBe('@MaYa');
			expect(button.classList.contains('font-bold')).toBe(true);
			flushSync(() => {
				state.obj.providers.twitch.users['1'] = {
					user_id: '1',
					login: 'maya',
					display_name: '마야',
					color: '#123456',
					profile_image_url: null,
					profile_url: 'https://www.twitch.tv/maya',
					badges: {}
				};
				state.obj.providers.twitch.logins.maya = '1';
			});
			expect(button.textContent).toBe('@MaYa');
			expect(button.style.color).toBe('rgb(18, 52, 86)');
			button.click();
			expect(onactivate).toHaveBeenCalledWith(
				expect.objectContaining({
					userId: '1',
					login: 'maya',
					displayName: '마야',
					channelId: 'room',
					anchor: button
				})
			);
			flushSync(() =>
				component.updateSettings({ use_display_names_in_mentions: true, bold_mentions: false })
			);
			expect(button.textContent).toBe('@마야 (maya)');
			expect(button.classList.contains('font-bold')).toBe(false);
			flushSync(() => component.updateSettings({ show_login_for_different_display_name: false }));
			expect(button.textContent).toBe('@마야');
			flushSync(() => {
				delete state.obj.providers.twitch.users['1'];
				delete state.obj.providers.twitch.logins.maya;
			});
			expect(button.textContent).toBe('@maya');
			expect(button.style.color).toBe('');
		} finally {
			await unmount(component);
		}
	});

	it('updates author metadata reactively from shared UserState and makes activation a no-op by default', async () => {
		const { store, state } = createLocalUsersStore({
			providers: {
				twitch: {
					users: {
						'1': {
							user_id: '1',
							login: 'maya',
							display_name: 'Changed',
							color: '#654321',
							profile_image_url: null,
							profile_url: 'https://www.twitch.tv/maya',
							badges: {}
						}
					},
					logins: { maya: '1' }
				}
			}
		});
		const target = document.createElement('div');
		const component = mount(Username, {
			target,
			props: {
				user: store.ref('twitch', {
					userId: '1',
					login: 'maya',
					displayName: '마야',
					color: '#123456'
				}),
				kind: 'author',
				channelId: 'room',
				channelLogin: 'room'
			}
		});
		try {
			const button = target.querySelector('button')!;
			expect(button.textContent).toBe('Changed (maya)');
			expect(button.style.color).toBe('rgb(101, 67, 33)');
			expect(button.type).toBe('button');
			expect(button.classList.contains('select-text')).toBe(true);

			flushSync(() => {
				state.obj.providers.twitch.users['1'].display_name = '마야';
				state.obj.providers.twitch.users['1'].color = '#123456';
			});
			expect(button.textContent).toBe('마야 (maya)');
			expect(button.style.color).toBe('rgb(18, 52, 86)');

			button.click();
			expect(target.querySelectorAll('button')).toHaveLength(1);
			expect(target.querySelector('[role="dialog"]')).toBeNull();
		} finally {
			await unmount(component);
		}
	});
});
