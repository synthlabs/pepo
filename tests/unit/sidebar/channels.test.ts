import { describe, expect, it } from 'vitest';
import type { ChannelCache, ChannelStatus, ProviderChannelCache, Stream } from '#lib/bindings.ts';
import {
	getActiveExtraChannel,
	getFollowedChannels,
	getFollowingSectionState,
	normalizeChannelLogin,
	routeChannel
} from '#lib/sidebar/channels.ts';

function stream(overrides: Partial<Stream> = {}): Stream {
	return {
		game_id: 'game',
		game_name: 'Game',
		id: 'stream-1',
		language: 'en',
		is_mature: false,
		started_at: '2026-01-01T00:00:00Z',
		tags: [],
		thumbnail_url: '',
		title: 'Stream title',
		user_id: '1',
		user_name: 'Maya',
		user_login: 'maya',
		viewer_count: 100,
		...overrides
	};
}

function channel(overrides: Partial<ChannelStatus> = {}): ChannelStatus {
	return {
		broadcaster_id: '1',
		login: 'maya',
		display_name: 'Maya',
		profile_image_url: '',
		is_live: false,
		is_partner: false,
		is_followed: true,
		is_joined: false,
		is_watched: false,
		stream: null,
		...overrides
	};
}

function cache(
	channels: Record<string, ChannelStatus>,
	overrides: Partial<ProviderChannelCache> = {}
): ChannelCache {
	return {
		providers: {
			twitch: { channels, load_state: 'ready', last_refreshed_at: 1700000000000, ...overrides }
		}
	};
}

describe('normalizeChannelLogin and routeChannel', () => {
	it('normalizes whitespace and case', () => {
		expect(normalizeChannelLogin('  MaYa  ')).toBe('maya');
		expect(normalizeChannelLogin(null)).toBe('');
		expect(normalizeChannelLogin(undefined)).toBe('');
	});

	it('extracts and normalizes chat route logins', () => {
		expect(routeChannel('/app/chat/twitch/Maya')).toEqual({ provider: 'twitch', login: 'maya' });
		expect(routeChannel('/app/chat/fixture/Some%20User')).toEqual({
			provider: 'fixture',
			login: 'some user'
		});
		expect(routeChannel('/app/chat/twitch/%E0%A4%A')).toBeNull();
		expect(routeChannel('/app/chat/maya')).toBeNull();
		expect(routeChannel('/app/settings')).toBeNull();
		expect(routeChannel('/app')).toBeNull();
	});
});

describe('getFollowedChannels', () => {
	it('keeps matching channel logins from separate providers in the directory', () => {
		const data = cache({ maya: channel() });
		data.providers.fixture = cache({ maya: channel() }).providers.twitch!;
		expect(getFollowedChannels(data).map(({ provider, login }) => [provider, login])).toEqual([
			['fixture', 'maya'],
			['twitch', 'maya']
		]);
	});
	it('filters to followed channels only and sorts live by viewers then alphabetically', () => {
		const data = cache({
			zeta: channel({ broadcaster_id: '1', login: 'zeta', display_name: 'Zeta' }),
			alpha: channel({ broadcaster_id: '2', login: 'alpha', display_name: 'alpha' }),
			bravo: channel({
				broadcaster_id: '3',
				login: 'bravo',
				display_name: 'Bravo',
				is_live: true,
				stream: stream({ viewer_count: 250 })
			}),
			charlie: channel({
				broadcaster_id: '4',
				login: 'charlie',
				display_name: 'Charlie',
				is_live: true,
				stream: stream({ viewer_count: 500 })
			}),
			delta: channel({
				broadcaster_id: '5',
				login: 'delta',
				display_name: 'Delta',
				is_live: true,
				stream: stream({ viewer_count: 250 })
			}),
			guest: channel({
				broadcaster_id: '6',
				login: 'guest',
				display_name: 'Guest',
				is_followed: false,
				is_joined: true,
				is_live: true,
				stream: stream({ viewer_count: 9999 })
			})
		});

		expect(getFollowedChannels(data).map((item) => item.login)).toEqual([
			'charlie',
			'bravo',
			'delta',
			'alpha',
			'zeta'
		]);
	});

	it('breaks identical display_name ties deterministically by login', () => {
		const data = cache({
			b_login: channel({ broadcaster_id: '1', login: 'b_login', display_name: 'Same' }),
			a_login: channel({ broadcaster_id: '2', login: 'a_login', display_name: 'same' })
		});

		expect(getFollowedChannels(data).map((item) => item.login)).toEqual(['a_login', 'b_login']);
	});

	it('matches both login and localized display_name case-insensitively', () => {
		const data = cache({
			korean_user: channel({
				broadcaster_id: '1',
				login: 'korean_user',
				display_name: '마야'
			}),
			maya: channel({
				broadcaster_id: '2',
				login: 'maya',
				display_name: 'MayaLive'
			})
		});

		expect(getFollowedChannels(data, 'KOREAN').map((item) => item.login)).toEqual(['korean_user']);
		expect(getFollowedChannels(data, '마야').map((item) => item.login)).toEqual(['korean_user']);
		expect(getFollowedChannels(data, 'mayalive').map((item) => item.login)).toEqual(['maya']);
		expect(getFollowedChannels(data, '  ').map((item) => item.login)).toEqual([
			'maya',
			'korean_user'
		]);
	});
});

describe('getActiveExtraChannel', () => {
	it('returns the active non-followed channel using normalized login', () => {
		const data = cache({
			maya: channel({ login: 'maya', is_followed: true, is_joined: true }),
			summit1g: channel({
				broadcaster_id: '9',
				login: 'summit1g',
				display_name: 'summit1g',
				is_followed: false,
				is_joined: true
			})
		});

		expect(getActiveExtraChannel(data, { provider: 'twitch', login: 'summit1g' })?.login).toBe(
			'summit1g'
		);
		expect(getActiveExtraChannel(data, { provider: 'twitch', login: 'maya' })).toBeNull();
		expect(getActiveExtraChannel(data, { provider: 'twitch', login: 'missing' })).toBeNull();
		expect(getActiveExtraChannel(data, null)).toBeNull();
	});
});

describe('getFollowingSectionState', () => {
	it('prioritizes channels and no-matches over load state so cached lists stay visible', () => {
		expect(
			getFollowingSectionState({
				ready: true,
				loadState: 'error',
				followedCount: 5,
				filteredCount: 2
			})
		).toBe('channels');
		expect(
			getFollowingSectionState({
				ready: true,
				loadState: 'error',
				followedCount: 5,
				filteredCount: 0
			})
		).toBe('no-matches');
	});

	it('reports loading, error, and empty when no followed channels are cached', () => {
		expect(
			getFollowingSectionState({
				ready: false,
				loadState: 'ready',
				followedCount: 0,
				filteredCount: 0
			})
		).toBe('loading');
		expect(
			getFollowingSectionState({
				ready: true,
				loadState: 'idle',
				followedCount: 0,
				filteredCount: 0
			})
		).toBe('loading');
		expect(
			getFollowingSectionState({
				ready: true,
				loadState: 'loading',
				followedCount: 0,
				filteredCount: 0
			})
		).toBe('loading');
		expect(
			getFollowingSectionState({
				ready: true,
				loadState: 'error',
				followedCount: 0,
				filteredCount: 0
			})
		).toBe('error');
		expect(
			getFollowingSectionState({
				ready: true,
				loadState: 'ready',
				followedCount: 0,
				filteredCount: 0
			})
		).toBe('empty');
	});
});
