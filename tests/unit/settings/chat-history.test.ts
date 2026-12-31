import { describe, expect, it } from 'vitest';
import type { ChannelHistoryStats } from '#lib/bindings.ts';
import {
	channelHistoryDisplayName,
	filterChannelHistory,
	formatChannelCount,
	formatMessageCount,
	formatStorageBytes
} from '#lib/settings/chat-history.ts';

function channel(overrides: Partial<ChannelHistoryStats> = {}): ChannelHistoryStats {
	return {
		provider: 'twitch',
		broadcaster_id: '100',
		login: 'maya',
		display_name: 'Maya',
		entry_count: 120,
		...overrides
	};
}

describe('chat history settings helpers', () => {
	it('formats byte counts cleanly across scales', () => {
		expect(formatStorageBytes(0)).toBe('0 B');
		expect(formatStorageBytes(-10)).toBe('0 B');
		expect(formatStorageBytes(Number.NaN)).toBe('0 B');
		expect(formatStorageBytes(512)).toBe('512 B');
		expect(formatStorageBytes(1024)).toBe('1 KB');
		expect(formatStorageBytes(1536)).toBe('1.5 KB');
		expect(formatStorageBytes(14_540)).toBe('14.2 KB');
		expect(formatStorageBytes(250 * 1024)).toBe('250 KB');
		expect(formatStorageBytes(3.25 * 1024 * 1024)).toBe('3.25 MB');
		expect(formatStorageBytes(1.5 * 1024 * 1024 * 1024)).toBe('1.5 GB');
	});

	it('formats singular and plural message and channel counts', () => {
		expect(formatMessageCount(0)).toBe('0 messages');
		expect(formatMessageCount(1)).toBe('1 message');
		expect(formatMessageCount(12450)).toBe('12,450 messages');
		expect(formatChannelCount(0)).toBe('0 channels');
		expect(formatChannelCount(1)).toBe('1 channel');
		expect(formatChannelCount(8)).toBe('8 channels');
	});

	it('resolves primary display name and secondary login only when different', () => {
		expect(channelHistoryDisplayName(channel({ login: 'maya', display_name: 'Maya' }))).toEqual({
			primary: 'Maya',
			login: null
		});
		expect(channelHistoryDisplayName(channel({ login: 'shaka', display_name: '釈迦' }))).toEqual({
			primary: '釈迦',
			login: 'shaka'
		});
		expect(
			channelHistoryDisplayName(channel({ login: 'fallback_login', display_name: '' }))
		).toEqual({
			primary: 'fallback_login',
			login: null
		});
	});

	it('filters channels case-insensitively across display name, login, and provider', () => {
		const list = [
			channel({ broadcaster_id: '1', login: 'maya', display_name: 'Maya' }),
			channel({ broadcaster_id: '2', login: 'shaka', display_name: '釈迦' }),
			channel({ broadcaster_id: '3', provider: 'kick', login: 'alpha', display_name: 'Alpha' })
		];
		expect(filterChannelHistory(list, '')).toHaveLength(3);
		expect(filterChannelHistory(list, '  MAYA ').map((c) => c.broadcaster_id)).toEqual(['1']);
		expect(filterChannelHistory(list, '釈迦').map((c) => c.broadcaster_id)).toEqual(['2']);
		expect(filterChannelHistory(list, 'shaka').map((c) => c.broadcaster_id)).toEqual(['2']);
		expect(filterChannelHistory(list, 'kick alpha').map((c) => c.broadcaster_id)).toEqual(['3']);
		expect(filterChannelHistory(list, 'missing')).toEqual([]);
	});
});
