import type { ChannelHistoryStats } from '#lib/bindings.ts';

const BYTE_UNITS = ['B', 'KB', 'MB', 'GB', 'TB'] as const;
const INTEGER_FORMAT = new Intl.NumberFormat('en-US');

export function formatStorageBytes(bytes: number): string {
	if (!Number.isFinite(bytes) || bytes <= 0) return '0 B';
	let value = bytes;
	let unitIndex = 0;
	while (value >= 1024 && unitIndex < BYTE_UNITS.length - 1) {
		value /= 1024;
		unitIndex += 1;
	}
	if (unitIndex === 0) {
		return `${Math.round(value)} B`;
	}
	const decimals = value >= 100 ? 0 : value >= 10 ? 1 : 2;
	const rounded = Number(value.toFixed(decimals));
	return `${rounded} ${BYTE_UNITS[unitIndex]}`;
}

export function formatMessageCount(count: number): string {
	const safe = Number.isFinite(count) && count > 0 ? Math.trunc(count) : 0;
	return `${INTEGER_FORMAT.format(safe)} ${safe === 1 ? 'message' : 'messages'}`;
}

export function formatChannelCount(count: number): string {
	const safe = Number.isFinite(count) && count > 0 ? Math.trunc(count) : 0;
	return `${INTEGER_FORMAT.format(safe)} ${safe === 1 ? 'channel' : 'channels'}`;
}

export function channelHistoryDisplayName(channel: ChannelHistoryStats): {
	primary: string;
	login: string | null;
} {
	const displayName = channel.display_name.trim();
	const login = channel.login.trim();
	if (!displayName) {
		return { primary: login || channel.broadcaster_id, login: null };
	}
	const showLogin = login.length > 0 && displayName.toLowerCase() !== login.toLowerCase();
	return { primary: displayName, login: showLogin ? login : null };
}

export function filterChannelHistory(
	channels: readonly ChannelHistoryStats[],
	query: string
): ChannelHistoryStats[] {
	const trimmed = query.trim().toLowerCase();
	if (!trimmed) return [...channels];
	const terms = trimmed.split(/\s+/);
	return channels.filter((channel) => {
		const haystack = `${channel.display_name} ${channel.login} ${channel.provider}`.toLowerCase();
		return terms.every((term) => haystack.includes(term));
	});
}
