import type {
	ChannelCache,
	ChannelCacheLoadState,
	ChannelStatus,
	ChatRoomRef
} from '#lib/bindings.ts';

export type FollowingSectionState = 'channels' | 'no-matches' | 'loading' | 'error' | 'empty';

export function normalizeChannelLogin(login: string | null | undefined): string {
	return (login ?? '').trim().toLowerCase();
}

export const DEFAULT_CHAT_PROVIDER = 'twitch';

export type QualifiedChannel = ChannelStatus & Pick<ChatRoomRef, 'provider'>;

export function chatRoomPathname({ provider, login }: ChatRoomRef): `app/chat/${string}/${string}` {
	return `app/chat/${encodeURIComponent(provider)}/${encodeURIComponent(login)}`;
}

export function chatRoomPath(room: ChatRoomRef): `/app/chat/${string}/${string}` {
	return `/${chatRoomPathname(room)}`;
}

export function routeChannel(pathname: string): ChatRoomRef | null {
	const match = pathname.match(/^\/app\/chat\/([^/]+)\/([^/]+)$/);
	if (!match) return null;
	const [, providerSegment, loginSegment] = match;
	try {
		const provider = decodeURIComponent(providerSegment);
		const login = normalizeChannelLogin(decodeURIComponent(loginSegment));
		return login ? { provider, login } : null;
	} catch {
		return null;
	}
}

export function channelStatus(cache: ChannelCache, room: ChatRoomRef | null): ChannelStatus | null {
	if (!room || !Object.hasOwn(cache.providers, room.provider)) return null;
	const channels = cache.providers[room.provider].channels;
	return Object.hasOwn(channels, room.login) ? channels[room.login] : null;
}

export function directoryLoadState(cache: ChannelCache): ChannelCacheLoadState {
	const states = Object.values(cache.providers).map((snapshot) => snapshot.load_state);
	if (states.length === 0 || states.includes('idle') || states.includes('loading'))
		return 'loading';
	return states.includes('error') ? 'error' : 'ready';
}

function compareChannels(a: QualifiedChannel, b: QualifiedChannel): number {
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

	return a.login.localeCompare(b.login) || a.provider.localeCompare(b.provider);
}

export function getFollowedChannels(cache: ChannelCache, search = ''): QualifiedChannel[] {
	const query = search.trim().toLowerCase();
	const followed = Object.entries(cache.providers)
		.flatMap(([provider, snapshot]) =>
			Object.values(snapshot.channels).map((status) => ({ ...status, provider }))
		)
		.filter((channel) => {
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
	room: ChatRoomRef | null
): QualifiedChannel | null {
	const status = channelStatus(cache, room);
	return room && status && !status.is_followed ? { ...status, provider: room.provider } : null;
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
