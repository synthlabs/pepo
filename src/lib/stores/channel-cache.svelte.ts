import { acquireSyncedState } from 'tauri-svelte-synced-store';
import type { ChannelCache } from '#lib/bindings.ts';
import { appErrors } from '#lib/errors/controller.ts';

export const DEFAULT_CHANNEL_CACHE: ChannelCache = {
	providers: {}
};

export const channelCache = acquireSyncedState<ChannelCache>(
	'channel_cache',
	structuredClone(DEFAULT_CHANNEL_CACHE),
	{ mode: 'delta' }
);

void channelCache.initialized.catch((error) => {
	appErrors.capture(error, {
		source: 'synced-store.channel_cache',
		title: 'Could not sync channel cache'
	});
});
