import type { ChatTimelineEntry } from '#lib/bindings.ts';
import type { UsersStore } from '#lib/stores/users.svelte.ts';
import { formatUsername } from './username';

export interface UsernameLayoutOptions {
	showAuthor: boolean;
	showLogin: boolean;
	useDisplayNamesInMentions: boolean;
	boldMentions: boolean;
}

export interface UsernameLayoutSnapshot {
	settingsKey: string;
	labels: Map<string, string>;
}

export function activeRoomUsernameLayout(
	provider: string,
	messages: readonly ChatTimelineEntry[],
	users: UsersStore,
	options: UsernameLayoutOptions
): UsernameLayoutSnapshot {
	const settingsKey = `${options.showAuthor}:${options.showLogin}:${options.useDisplayNamesInMentions}:${options.boldMentions}`;
	const labels = new Map<string, string>();
	for (const entry of messages) {
		if (entry.kind === 'chat') {
			if (options.showAuthor) {
				const login = entry.chatter_user_login ?? '';
				const key = `author:${entry.chatter_user_id || login.toLowerCase()}`;
				if (!labels.has(key)) {
					const ref = users.ref(provider, {
						userId: entry.chatter_user_id,
						login,
						displayName: entry.chatter_user_name,
						color: entry.color
					});
					labels.set(key, formatUsername(ref.displayName, ref.login, options.showLogin));
				}
			}
			if (options.useDisplayNamesInMentions) {
				for (const fragment of entry.fragments) {
					if (!('Mention' in fragment) || !fragment.Mention) continue;
					const mention = fragment.Mention;
					const key = `mention:${mention.user_id || mention.login.toLowerCase()}`;
					if (!labels.has(key)) {
						const ref = users.ref(provider, {
							userId: mention.user_id,
							login: mention.login,
							displayName: mention.display_name
						});
						labels.set(key, formatUsername(ref.displayName, ref.login, options.showLogin));
					}
				}
			}
		} else {
			for (const segment of entry.segments) {
				if (segment.type !== 'user') continue;
				const key = `system:${segment.user_id || segment.login.toLowerCase()}`;
				if (!labels.has(key)) {
					const ref = users.ref(provider, {
						userId: segment.user_id,
						login: segment.login,
						displayName: segment.display_name
					});
					labels.set(key, formatUsername(ref.displayName, ref.login, options.showLogin));
				}
			}
		}
	}
	return { settingsKey, labels };
}

export function hasUsernameLayoutChange(
	previous: UsernameLayoutSnapshot,
	current: UsernameLayoutSnapshot
): boolean {
	if (previous.settingsKey !== current.settingsKey) return true;
	for (const [key, label] of previous.labels) {
		const next = current.labels.get(key);
		if (next !== undefined && next !== label) return true;
	}
	return false;
}
