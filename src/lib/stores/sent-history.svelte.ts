import { untrack } from 'svelte';
import type { AuthState } from '#lib/bindings.ts';
import { hasUsableAuth } from '#lib/auth.ts';
import { SentMessageHistoryStore } from '#lib/chat/sent-history.ts';
import { authState } from '#lib/stores/auth.svelte.ts';

export interface AuthStateSource {
	readonly ready: boolean;
	readonly obj: AuthState;
}

function activeAuthAccountKey(state: AuthState): string | null {
	if (!hasUsableAuth(state) || !state.token) return null;
	return state.token.user_id || state.token.login || null;
}

export function bindSentHistoryAuthReset(
	store: SentMessageHistoryStore,
	source: AuthStateSource
): () => void {
	let lastAccountKey: string | null = null;
	return $effect.root(() => {
		$effect(() => {
			if (!source.ready) return;
			const nextAccountKey = activeAuthAccountKey(source.obj);
			untrack(() => {
				if (
					nextAccountKey === null ||
					(lastAccountKey !== null && nextAccountKey !== lastAccountKey)
				) {
					store.clear();
				}
				lastAccountKey = nextAccountKey;
			});
		});
	});
}

export const sentMessageHistory = new SentMessageHistoryStore();
const stop = bindSentHistoryAuthReset(sentMessageHistory, authState);

import.meta.hot?.dispose(() => {
	stop();
});
