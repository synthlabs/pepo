import type { ChannelCache, ChannelCacheLoadState, ChannelStatus } from '$lib/bindings';

export type FollowingSectionState = 'channels' | 'no-matches' | 'loading' | 'error' | 'empty';

export function normalizeChannelLogin(login: string | null | undefined): string {
	return (login ?? '').trim().toLowerCase();
}

export function routeChannelLogin(pathname: string): string | null {
	const raw = pathname.match(/^\/app\/chat\/(.+)$/)?.[1];
	if (!raw) return null;
	let decoded = raw;
	try {
		decoded = decodeURIComponent(raw);
	} catch {
		// Fall back to the raw segment if percent-encoding is malformed.
	}
	const normalized = normalizeChannelLogin(decoded);
	return normalized || null;
}

function compareChannels(a: ChannelStatus, b: ChannelStatus): number {
	const aLive = a.is_live ? 1 : 0;
	const bLive = b.is_live ? 1 : 0;
	if (aLive !== bLive) return bLive - aLive;

	const aViewers = a.stream?.viewer_count ?? 0;
	const bViewers = b.stream?.viewer_count ?? 0;
	if (aViewers !== bViewers) return bViewers - aViewers;

	const aName = a.display_name.trim() || a.login;
	const bName = b.display_name.trim() || b.login;
	const nameDiff = aName.localeCompare(bName, undefined, { sensitivity: 'base' });
	if (nameDiff !== 0) return nameDiff;

	return a.login.localeCompare(b.login);
}

export function getFollowedChannels(cache: ChannelCache, search = ''): ChannelStatus[] {
	const query = search.trim().toLowerCase();
	const followed = Object.values(cache.channels).filter((channel) => {
		if (!channel.is_followed) return false;
		if (!query) return true;
		return (
			channel.login.toLowerCase().includes(query) ||
			channel.display_name.toLowerCase().includes(query)
		);
	});
	return followed.toSorted(compareChannels);
}

export function getActiveExtraChannel(
	cache: ChannelCache,
	currentLogin: string | null | undefined
): ChannelStatus | null {
	const login = normalizeChannelLogin(currentLogin);
	if (!login) return null;
	const status = cache.channels[login];
	if (!status || status.is_followed) return null;
	return status;
}

export function getFollowingSectionState({
	ready,
	loadState,
	followedCount,
	filteredCount
}: {
	ready: boolean;
	loadState: ChannelCacheLoadState;
	followedCount: number;
	filteredCount: number;
}): FollowingSectionState {
	if (filteredCount > 0) return 'channels';
	if (followedCount > 0) return 'no-matches';
	if (!ready || loadState === 'idle' || loadState === 'loading') return 'loading';
	if (loadState === 'error') return 'error';
	return 'empty';
}
