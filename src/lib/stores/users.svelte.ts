import { acquireSyncedMap, type SyncedMapHandle } from 'tauri-svelte-synced-store';
import type { BadgeRef, SyncedUserState, UserState } from '#lib/bindings.ts';
import { appErrors } from '#lib/errors/controller.ts';

export interface LocalProviderUserDirectoryState {
	users: Record<string, UserState>;
	logins: Record<string, string>;
}

export interface LocalUserDirectoryState {
	providers: Record<string, LocalProviderUserDirectoryState>;
}

export const DEFAULT_USER_DIRECTORY: LocalUserDirectoryState = { providers: {} };

export interface UserRefFallback {
	userId?: string | null;
	login: string;
	displayName?: string | null;
	color?: string | null;
	profileUrl?: string | null;
}

export interface UserRef {
	readonly userId: string | null;
	readonly login: string;
	readonly displayName: string;
	readonly color: string | null;
	readonly profileImageUrl: string | null;
	readonly profileUrl: string | null;
	badges(channelId: string): BadgeRef[] | null;
}

type ResolvedUserRecord = SyncedUserState & {
	profile_image_url?: string | null;
	profile_url?: string | null;
	badges?: Record<string, BadgeRef[]>;
};

export interface UserDirectorySource {
	readonly ready: boolean;
	readonly initialized: Promise<void>;
	lookup(
		provider: string,
		userId: string | null | undefined,
		login: string
	): ResolvedUserRecord | undefined;
}

export class UsersStore {
	constructor(private readonly source: UserDirectorySource) {}

	get ready(): boolean {
		return this.source.ready;
	}

	get initialized(): Promise<void> {
		return this.source.initialized;
	}

	ref(provider: string, fallback: UserRefFallback): UserRef {
		const lookup = () => this.source.lookup(provider, fallback.userId, fallback.login);
		return {
			get userId() {
				return lookup()?.user_id ?? fallback.userId ?? null;
			},
			get login() {
				return lookup()?.login || fallback.login;
			},
			get displayName() {
				return lookup()?.display_name || fallback.displayName || fallback.login;
			},
			get color() {
				// Explicit "" clears fallback color; null/absent preserves fallback.
				return lookup()?.color ?? fallback.color ?? null;
			},
			get profileImageUrl() {
				return lookup()?.profile_image_url ?? null;
			},
			get profileUrl() {
				return lookup()?.profile_url ?? fallback.profileUrl ?? null;
			},
			badges(channelId: string) {
				return lookup()?.badges?.[channelId] ?? null;
			}
		};
	}
}

export function createLocalUsersStore(initial: LocalUserDirectoryState = DEFAULT_USER_DIRECTORY) {
	const state = $state({ obj: structuredClone(initial) });
	const store = new UsersStore({
		ready: true,
		initialized: Promise.resolve(),
		lookup(provider, userId, login) {
			const directory = state.obj.providers[provider];
			if (!directory) return undefined;
			const id = userId || directory.logins[login.toLowerCase()];
			return id ? directory.users[id] : undefined;
		}
	});
	return { store, state };
}

let handle: SyncedMapHandle<SyncedUserState> | undefined;

export function getUserDirectoryHandle(): SyncedMapHandle<SyncedUserState> {
	if (!handle) {
		handle = acquireSyncedMap<SyncedUserState>('user_directory', {
			mode: 'onDemand',
			maxCachedKeys: 512
		});
		void handle.initialized.catch((error) => {
			appErrors.capture(error, {
				source: 'synced-store.user_directory',
				title: 'Could not sync user directory'
			});
		});
	}
	return handle;
}

export const usersStore = new UsersStore({
	get ready() {
		return getUserDirectoryHandle().ready;
	},
	get initialized() {
		return getUserDirectoryHandle().initialized;
	},
	lookup(provider, userId, login) {
		const map = getUserDirectoryHandle();
		if (userId) {
			return map.get(`${provider}:${userId}`);
		}
		if (!login) {
			return undefined;
		}
		return map.getByAlias(`${provider}:${login.toLowerCase()}`);
	}
});
