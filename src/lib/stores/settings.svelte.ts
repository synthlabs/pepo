import { acquireSyncedState } from 'tauri-svelte-synced-store';
import { untrack } from 'svelte';
import type { AppSettings } from '#lib/bindings.ts';
import { appErrors } from '#lib/errors/controller.ts';
import { DEFAULT_APP_SETTINGS, normalizeAppSettings } from '#lib/settings.ts';
import {
	SettingsAutosave,
	type SettingsUpdate,
	type SettingsUpdateOptions,
	type SettingsSnapshot
} from '#lib/settings/autosave.ts';

export const appSettings = acquireSyncedState<AppSettings>(
	'app_settings',
	structuredClone(DEFAULT_APP_SETTINGS),
	{ mode: 'delta' }
);
void appSettings.initialized.catch((error) => {
	appErrors.capture(error, {
		source: 'synced-store.app_settings',
		title: 'Could not sync app settings'
	});
});
export const settingsState = $state<SettingsSnapshot>({
	value: structuredClone(DEFAULT_APP_SETTINGS),
	ready: false,
	saving: false,
	result: 'idle',
	saveKind: 'edit',
	saveSequence: 0
});
let lastHandledRevision: number | undefined;
let syncing = false;

function receiveLatest() {
	if (syncing) return;
	const revision = appSettings.revision;
	if (!appSettings.ready || revision === undefined || revision === lastHandledRevision) return;
	lastHandledRevision = revision;
	autosave.receive(normalizeAppSettings($state.snapshot(appSettings.obj)), revision);
}

function isPlainObject(value: unknown): value is Record<string, unknown> {
	return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function revertFailedLocalFields<T>(current: T, previous: T, submitted: T): T {
	if (isPlainObject(current) && isPlainObject(previous) && isPlainObject(submitted)) {
		const next: Record<string, unknown> = { ...current };
		for (const key of Object.keys(submitted)) {
			if (key in previous && key in current) {
				next[key] = revertFailedLocalFields(current[key], previous[key], submitted[key]);
			}
		}
		return next as T;
	}
	if (
		JSON.stringify(submitted) !== JSON.stringify(previous) &&
		JSON.stringify(current) === JSON.stringify(submitted)
	) {
		return structuredClone(previous);
	}
	return current;
}

const autosave = new SettingsAutosave(
	async (settings) => {
		const beforeRevision = appSettings.revision;
		const previous = structuredClone($state.snapshot(appSettings.obj));
		syncing = true;
		appSettings.obj = settings;
		try {
			let result = await appSettings.sync();
			if (result.status === 'stale') {
				// Non-overlapping remote edits were 3-way merged into appSettings.obj; retry once.
				result = await appSettings.sync();
			}
			if (result.status === 'synced' || result.status === 'unchanged') {
				const confirmed = normalizeAppSettings($state.snapshot(appSettings.obj));
				lastHandledRevision = result.revision;
				return { saved: true, revision: result.revision, confirmed };
			}
			if (result.status === 'stale') {
				appSettings.obj = previous;
			}
			const confirmed = normalizeAppSettings($state.snapshot(appSettings.obj));
			lastHandledRevision = result.revision;
			return { saved: false, revision: result.revision, confirmed };
		} catch (error) {
			if (appSettings.revision === beforeRevision) {
				appSettings.obj = previous;
			} else {
				appSettings.obj = revertFailedLocalFields(
					structuredClone($state.snapshot(appSettings.obj)),
					previous,
					settings
				);
			}
			throw error;
		} finally {
			syncing = false;
			if (appSettings.revision !== undefined && appSettings.revision !== lastHandledRevision) {
				queueMicrotask(receiveLatest);
			}
		}
	},
	(snapshot) => Object.assign(settingsState, snapshot)
);

const stop = $effect.root(() => {
	$effect(() => {
		const ready = appSettings.ready;
		const revision = appSettings.revision;
		if (!ready || revision === undefined) return;
		untrack(receiveLatest);
	});
});

import.meta.hot?.dispose(() => {
	stop();
});

export function updateAppSettings(
	update: SettingsUpdate,
	options?: SettingsUpdateOptions
): Promise<boolean> {
	return autosave.update(typeof update === 'function' ? update : $state.snapshot(update), options);
}

export function getNormalizedAppSettings(): AppSettings {
	return settingsState.value;
}
