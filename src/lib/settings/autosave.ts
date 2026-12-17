import type { AppSettings } from '#lib/bindings.ts';
import { normalizeAppSettings } from '#lib/settings.ts';

export type EditableSettingsSection =
	| 'appearance'
	| 'diagnostics'
	| 'chat'
	| 'notifications'
	| 'emotes'
	| 'translation'
	| 'network'
	| 'providers';
export type SettingsPatch = {
	[Section in EditableSettingsSection]?: Partial<AppSettings[Section]>;
};
export type SettingsUpdate = SettingsPatch | ((settings: AppSettings) => SettingsPatch);
export type SettingsSaveResult = 'idle' | 'saved' | 'error';
export type SettingsSaveKind = 'edit' | 'reset';
export interface SettingsUpdateOptions {
	kind?: SettingsSaveKind;
}
export interface SettingsSnapshot {
	value: AppSettings;
	ready: boolean;
	saving: boolean;
	result: SettingsSaveResult;
	saveKind: SettingsSaveKind;
	saveSequence: number;
}

export function applySettingsPatch(settings: AppSettings, patch: SettingsPatch): AppSettings {
	return {
		...settings,
		appearance: { ...settings.appearance, ...patch.appearance },
		diagnostics: { ...settings.diagnostics, ...patch.diagnostics },
		chat: { ...settings.chat, ...patch.chat },
		notifications: { ...settings.notifications, ...patch.notifications },
		translation: { ...settings.translation, ...patch.translation },
		network: { ...settings.network, ...patch.network },
		providers: { ...settings.providers, ...patch.providers },
		emotes: { ...settings.emotes, ...patch.emotes }
	};
}

export function applySettingsUpdate(settings: AppSettings, update: SettingsUpdate): AppSettings {
	return applySettingsPatch(settings, typeof update === 'function' ? update(settings) : update);
}

export interface SettingsSyncOutcome {
	saved: boolean;
	revision?: number;
	confirmed?: AppSettings;
}

export type SettingsSyncResult = boolean | SettingsSyncOutcome;

interface PendingSave {
	update: SettingsUpdate;
	kind: SettingsSaveKind;
	resolve: (saved: boolean) => void;
}

export class SettingsAutosave {
	private confirmed: AppSettings | undefined;
	private revision: number | undefined;
	private pending: PendingSave[] = [];
	private processing = false;
	private result: SettingsSaveResult = 'idle';
	private saveKind: SettingsSaveKind = 'edit';
	private saveSequence = 0;

	constructor(
		private sync: (settings: AppSettings) => Promise<SettingsSyncResult>,
		private publish: (snapshot: SettingsSnapshot) => void
	) {}

	receive(settings: AppSettings, revision?: number): void {
		if (revision !== undefined && this.revision !== undefined && revision <= this.revision) return;
		if (revision !== undefined) this.revision = revision;
		this.confirmed = structuredClone(normalizeAppSettings(settings));
		this.emit();
	}

	update(update: SettingsUpdate, options?: SettingsUpdateOptions): Promise<boolean> {
		if (!this.confirmed) return Promise.resolve(false);
		const kind = options?.kind ?? 'edit';
		const completion = new Promise<boolean>((resolve) => {
			this.pending.push({
				update: typeof update === 'function' ? update : structuredClone(update),
				kind,
				resolve
			});
		});
		this.emit();
		void this.drain();
		return completion;
	}

	private emit(): void {
		if (!this.confirmed) return;
		const value = this.pending.reduce(
			(settings, save) => applySettingsUpdate(settings, save.update),
			this.confirmed
		);
		this.publish({
			value: structuredClone(value),
			ready: true,
			saving: this.pending.length > 0,
			result: this.result,
			saveKind: this.saveKind,
			saveSequence: this.saveSequence
		});
	}

	private async drain(): Promise<void> {
		if (this.processing || !this.confirmed) return;
		this.processing = true;
		while (this.pending.length > 0) {
			const save = this.pending[0];
			const outgoing = applySettingsUpdate(this.confirmed, save.update);
			let outcome: SettingsSyncOutcome;
			try {
				const raw = await this.sync(structuredClone(outgoing));
				outcome = typeof raw === 'boolean' ? { saved: raw } : raw;
			} catch {
				outcome = { saved: false };
			}
			const saved = outcome.saved === true;
			if (outcome.revision !== undefined) {
				this.revision = Math.max(this.revision ?? -1, outcome.revision);
			}
			if (outcome.confirmed) {
				this.confirmed = structuredClone(normalizeAppSettings(outcome.confirmed));
			} else if (saved) {
				this.confirmed = applySettingsUpdate(this.confirmed, save.update);
			}
			this.result = saved ? 'saved' : 'error';
			this.saveKind = save.kind;
			this.saveSequence += 1;
			this.pending.shift();
			this.emit();
			save.resolve(saved);
		}
		this.processing = false;
	}
}
