import { flushSync, mount, unmount } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import type { UserCardState, UserState } from '#lib/bindings.ts';
import UserCard from '#lib/components/chat/user-card.svelte';
import { createLocalUsersStore } from '#lib/stores/users.svelte.ts';

export function cardState(patch: Partial<UserCardState> = {}): UserCardState {
	return {
		provider: 'twitch',
		user_id: '1',
		login: 'maya',
		display_name: '마야',
		color: null,
		profile_image_url: null,
		profile_url: 'https://www.twitch.tv/maya',
		badges: null,
		channel_id: 'room',
		channel_login: 'room',
		profile_status: 'loading',
		error: null,
		pinned: false,
		chrome: 'compact',
		native_frame: false,
		revision: 1,
		...patch
	};
}

function makeUsers(userPatch: Partial<UserState> = {}) {
	const { store, state } = createLocalUsersStore({
		providers: {
			twitch: {
				users: {
					'1': {
						user_id: '1',
						login: 'maya',
						display_name: '마야',
						color: '#123456',
						profile_image_url: null,
						profile_url: 'https://www.twitch.tv/maya',
						badges: {},
						...userPatch
					}
				},
				logins: { maya: '1' }
			}
		}
	});
	const user = store.ref('twitch', {
		userId: '1',
		login: 'maya',
		displayName: '마야',
		profileUrl: 'https://www.twitch.tv/maya'
	});
	return { store, state, user };
}

describe('user card', () => {
	it('keeps identity and actions available during loading, colors @login while keeping h1 uncolored, and lets a pin override blur', async () => {
		const target = document.createElement('div');
		document.body.append(target);
		const onpin = vi.fn();
		const onclose = vi.fn();
		const onprofile = vi.fn();
		const { store, state, user } = makeUsers();
		const component = mount(UserCard, {
			target,
			props: {
				state: cardState(),
				user,
				users: store,
				closeOnUnfocus: true,
				onpin,
				onclose,
				onprofile,
				onretry: vi.fn()
			}
		});
		try {
			flushSync();
			const heading = target.querySelector('h1')!;
			const login = target.querySelector<HTMLElement>('[data-user-card-login]')!;
			expect(heading.textContent?.trim()).toBe('마야');
			expect(heading.style.color).toBe('');
			expect(login.textContent?.trim()).toBe('@maya');
			expect(login.style.color).toBe('rgb(18, 52, 86)');
			expect(target.textContent).toContain('Loading profile');
			expect(target.querySelector('[aria-label="Channel badges"]')).toBeNull();
			expect(target.textContent).not.toContain('Badges not observed');
			expect(target.querySelector('[data-user-card-channel]')?.textContent?.trim()).toBe('#room');

			// Live user state update updates display name, @login color, and channel badges reactively.
			flushSync(() => {
				state.obj.providers.twitch.users['1'].display_name = 'MayaUpdated';
				state.obj.providers.twitch.users['1'].color = '';
				state.obj.providers.twitch.users['1'].badges.room = [
					{
						set_id: 'moderator',
						id: '1',
						info: '',
						badge: {
							set_id: 'moderator',
							id: '1',
							image_url_1x: 'https://example.com/mod.png',
							image_url_2x: 'https://example.com/mod.png',
							image_url_4x: 'https://example.com/mod.png',
							title: 'Moderator',
							description: 'Moderator'
						}
					}
				];
			});
			expect(heading.textContent?.trim()).toBe('MayaUpdated');
			expect(login.style.color).toBe('');
			expect(target.querySelector('[aria-label="Channel badges"]')).not.toBeNull();

			(target.querySelector('[aria-label="Pin user card"]') as HTMLButtonElement).click();
			expect(onpin).toHaveBeenCalledWith(true);
			(target.querySelector('[aria-label="Close user card"]') as HTMLButtonElement).click();
			expect(onclose).toHaveBeenCalledOnce();
			(target.querySelector('[aria-label="Open profile"]') as HTMLButtonElement).click();
			expect(onprofile).toHaveBeenCalledOnce();
		} finally {
			await unmount(component);
			target.remove();
		}
	});

	it.each([
		{ chrome: 'compact', closeOnUnfocus: true },
		{ chrome: 'compact', closeOnUnfocus: false },
		{ chrome: 'native', closeOnUnfocus: true },
		{ chrome: 'native', closeOnUnfocus: false }
	] as const)(
		'keeps header actions ordered in $chrome mode with blur policy $closeOnUnfocus',
		async ({ chrome, closeOnUnfocus }) => {
			const target = document.createElement('div');
			const onprofile = vi.fn();
			const { store, user } = makeUsers();
			const component = mount(UserCard, {
				target,
				props: {
					state: cardState({ chrome, profile_status: 'ready' }),
					user,
					users: store,
					closeOnUnfocus,
					onprofile,
					onpin: vi.fn(),
					onclose: vi.fn(),
					onretry: vi.fn()
				}
			});
			try {
				flushSync();
				const controls = target.querySelector('[aria-label="Window controls"]')!;
				const channel = controls.querySelector('[data-user-card-channel]')!;
				expect(channel.textContent?.trim()).toBe('#room');
				expect(channel.getAttribute('title')).toBe('#room');
				expect(
					[...controls.querySelectorAll('button')].map((button) =>
						button.getAttribute('aria-label')
					)
				).toEqual([
					'Open profile',
					...(closeOnUnfocus ? ['Pin user card'] : []),
					...(chrome === 'compact' ? ['Close user card'] : [])
				]);
				const profile = controls.querySelector('[aria-label="Open profile"]') as HTMLButtonElement;
				expect(profile.textContent).toBe('');
				expect(profile.getAttribute('data-tauri-drag-region')).toBe('false');
				expect(target.querySelector('[data-user-card-details] button')).toBeNull();
				profile.click();
				expect(onprofile).toHaveBeenCalledOnce();
			} finally {
				await unmount(component);
			}
		}
	);

	it.each(['error', 'unavailable'] as const)(
		'shows a retry without discarding identity for %s',
		async (status) => {
			const target = document.createElement('div');
			const onretry = vi.fn();
			const { store, user } = makeUsers({ badges: { room: [] } });
			const component = mount(UserCard, {
				target,
				props: {
					state: cardState({
						profile_status: status,
						chrome: 'native',
						error: status === 'error' ? 'Try again shortly.' : null
					}),
					user,
					users: store,
					closeOnUnfocus: false,
					onretry,
					onpin: vi.fn(),
					onclose: vi.fn(),
					onprofile: vi.fn()
				}
			});
			try {
				flushSync();
				expect(target.textContent).toContain('@maya');
				expect(target.querySelector('[aria-label="Open profile"]')).not.toBeNull();
				expect(target.querySelector('[aria-label="Pin user card"]')).toBeNull();
				expect(target.querySelector('[aria-label="Channel badges"]')).toBeNull();
				expect(target.textContent).not.toContain('No badges observed');
				[...target.querySelectorAll('button')]
					.find((button) => button.textContent === 'Retry')!
					.click();
				expect(onretry).toHaveBeenCalledOnce();
			} finally {
				await unmount(component);
			}
		}
	);
});
