import { acquireSyncedState, type SyncedStateHandle } from 'tauri-svelte-synced-store';
import type { BadgeRef, UserDirectoryState, UserState } from '#lib/bindings.ts';
import { appErrors } from '#lib/errors/controller.ts';

export const DEFAULT_USER_DIRECTORY: UserDirectoryState = { providers: {} };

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

export interface UserDirectorySource {
	readonly obj: UserDirectoryState;
	readonly ready: boolean;
	readonly initialized: Promise<void>;
}

export class UsersStore {
	constructor(private readonly source: UserDirectorySource) {}

	get ready(): boolean {
		return this.source.ready;
	}

	get initialized(): Promise<void> {
		return this.source.initialized;
	}

	private lookup(
		provider: string,
		userId: string | null | undefined,
		login: string
	): UserState | undefined {
		const directory = this.source.obj.providers[provider];
		if (!directory) return undefined;
		const id = userId || directory.logins[login.toLowerCase()];
		return id ? directory.users[id] : undefined;
	}

	ref(provider: string, fallback: UserRefFallback): UserRef {
		const lookup = () => this.lookup(provider, fallback.userId, fallback.login);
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
				return lookup()?.badges[channelId] ?? null;
			}
		};
	}
}

export function createLocalUsersStore(initial: UserDirectoryState = DEFAULT_USER_DIRECTORY) {
	const state = $state({ obj: structuredClone(initial) });
	const store = new UsersStore({
		get obj() {
			return state.obj;
		},
		ready: true,
		initialized: Promise.resolve()
	});
	return { store, state };
}

let handle: SyncedStateHandle<UserDirectoryState> | undefined;

export function getUserDirectoryHandle(): SyncedStateHandle<UserDirectoryState> {
	if (!handle) {
		handle = acquireSyncedState<UserDirectoryState>(
			'user_directory',
			structuredClone(DEFAULT_USER_DIRECTORY),
			{ mode: 'delta' }
		);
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
	get obj() {
		return getUserDirectoryHandle().obj;
	},
	get ready() {
		return getUserDirectoryHandle().ready;
	},
	get initialized() {
		return getUserDirectoryHandle().initialized;
	}
});
