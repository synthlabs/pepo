import { commands, type ChatTimestampFormat, type TimestampStyle } from '#lib/bindings.ts';
import { SvelteMap, SvelteSet } from 'svelte/reactivity';

type TimestampPreference = Pick<ChatTimestampFormat, 'locale' | 'style'>;
type StampedMessage = { ts: string; formatted_time?: string };

function samePreference(first: TimestampPreference, second: TimestampPreference): boolean {
	return first.locale === second.locale && first.style === second.style;
}

export class TimelineTimestamps {
	private labels = $state.raw(new SvelteMap<string, string>());
	private preference: TimestampPreference | undefined;
	private nativeFormat: ChatTimestampFormat | undefined;
	private timeZoneRevision = 0;
	private visible = false;
	private pending = new SvelteSet<string>();
	private refresh = false;
	private probe = false;
	private scheduled = false;
	private inFlight = false;
	private revision = 0;
	private disposed = false;

	constructor(
		private readonly retainedTimestamps: () => Iterable<string>,
		private readonly replaceLabels: (apply: () => void) => void
	) {}

	label(message: StampedMessage): string {
		return this.labels.get(message.ts) ?? message.formatted_time ?? '';
	}

	configure(locale: string, style: TimestampStyle, visible: boolean): void {
		const preference = { locale, style };
		const changed = !this.preference || !samePreference(preference, this.preference);
		if (!changed && visible === this.visible) return;
		if (changed) {
			this.refresh ||=
				!!this.preference ||
				(!!this.nativeFormat && !samePreference(preference, this.nativeFormat));
			this.revision += 1;
			this.preference = preference;
		}
		this.visible = visible;
		this.schedule();
	}

	receive(
		format: ChatTimestampFormat | null | undefined,
		messages: ReadonlyArray<{ ts: string }>
	): void {
		if (!format) return;
		if (format.time_zone_revision > this.timeZoneRevision) {
			this.refresh ||= !!this.nativeFormat;
			this.timeZoneRevision = format.time_zone_revision;
		}
		this.nativeFormat = format;
		if (
			this.preference &&
			(!samePreference(format, this.preference) ||
				format.time_zone_revision !== this.timeZoneRevision)
		) {
			for (const message of messages) this.pending.add(message.ts);
		}
		this.schedule();
	}

	checkTimeZone = (): void => {
		this.probe = true;
		this.schedule();
	};

	reset(): void {
		this.revision += 1;
		this.nativeFormat = undefined;
		this.labels = new SvelteMap();
		this.pending.clear();
		this.refresh = false;
		this.probe = false;
	}

	dispose(): void {
		this.disposed = true;
		this.reset();
	}

	private schedule(): void {
		if (
			this.disposed ||
			!this.visible ||
			this.scheduled ||
			this.inFlight ||
			!this.preference ||
			!(this.refresh || this.probe || this.pending.size > 0)
		)
			return;
		this.scheduled = true;
		queueMicrotask(() => {
			this.scheduled = false;
			void this.flush();
		});
	}

	private async flush(): Promise<void> {
		const preference = this.preference;
		if (this.disposed || !this.visible || !preference) return;

		const revision = this.revision;
		const refresh = this.refresh;
		const probe = this.probe;
		const timestamps = new SvelteSet(this.pending);
		if (refresh) {
			for (const timestamp of this.retainedTimestamps()) timestamps.add(timestamp);
		}
		this.refresh = false;
		this.probe = false;
		this.pending.clear();
		if (!timestamps.size && !probe) return;
		const raw = [...timestamps];

		this.inFlight = true;
		try {
			const result = await commands.formatChatTimestamps(preference.locale, preference.style, raw);
			if (
				result.status !== 'ok' ||
				revision !== this.revision ||
				!samePreference(preference, result.data.format) ||
				result.data.labels.length !== raw.length
			)
				return;
			const { format, labels } = result.data;
			if (format.time_zone_revision < this.timeZoneRevision) return;
			if (format.time_zone_revision > this.timeZoneRevision) {
				this.timeZoneRevision = format.time_zone_revision;
				this.refresh ||= !refresh;
			}
			if (raw.length === 0) return;
			const next = new SvelteMap(refresh ? [] : this.labels);
			for (const [index, timestamp] of raw.entries()) next.set(timestamp, labels[index]);
			this.replaceLabels(() => (this.labels = next));
		} catch {
			// Keep the last received labels if the native session closes during a refresh.
		} finally {
			this.inFlight = false;
			this.schedule();
		}
	}
}
