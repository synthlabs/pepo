import type {
	DeliveryMode,
	JsonPatchOp,
	MapDeliveryMode,
	MapMessage,
	StateSnapshot,
	StateUpdatePayload,
	SyncMessage,
	UpdateOutcome
} from 'tauri-svelte-synced-store';

export interface MockChannelSink<T = SyncMessage> {
	onmessage: (message: T) => void;
}

export interface RecordedUpdate {
	name: string;
	baseRevision: number;
	payload: StateUpdatePayload['payload'];
	value: unknown;
	subscriberId?: string;
}

export type MockUpdateHandler = (
	update: RecordedUpdate,
	helpers: {
		currentRevision: number;
		currentValue: unknown;
		commit: (nextValue?: unknown, canonical?: unknown) => UpdateOutcome;
		unchanged: () => UpdateOutcome;
		stale: (snapshotValue?: unknown) => UpdateOutcome;
	}
) => UpdateOutcome | Promise<UpdateOutcome>;

function decodePointerSegment(segment: string): string {
	return segment.replace(/~1/g, '/').replace(/~0/g, '~');
}

export function applyJsonPatch(base: unknown, patch: JsonPatchOp[]): unknown {
	let root = structuredClone(base);
	for (const op of patch) {
		if (op.path === '' || op.path === '/') {
			if (op.op === 'add' || op.op === 'replace') {
				root = structuredClone(op.value);
			}
			continue;
		}
		const segments = op.path
			.split('/')
			.slice(1)
			.map((segment) => decodePointerSegment(segment));
		const key = segments.pop()!;
		let cursor = root as Record<string, unknown>;
		for (const segment of segments) {
			if (cursor[segment] === undefined || cursor[segment] === null) {
				cursor[segment] = {};
			}
			cursor = cursor[segment] as Record<string, unknown>;
		}
		if (op.op === 'remove') {
			delete cursor[key];
		} else {
			cursor[key] = structuredClone(op.value);
		}
	}
	return root;
}

export function createSyncedStoreMock() {
	let nextSubscriberId = 1;
	const entries = new Map<string, { revision: number; value: unknown }>();
	const channels = new Map<string, Map<string, MockChannelSink>>();
	const subscribeCalls: {
		name: string;
		subscriberId: string;
		mode?: DeliveryMode;
		channel: MockChannelSink;
	}[] = [];
	const unsubscribeCalls: { name: string; subscriberId: string }[] = [];
	const snapshotCalls: { name: string; subscriberId?: string }[] = [];
	const updateCalls: RecordedUpdate[] = [];
	const mapChannels = new Map<string, Map<string, MockChannelSink<MapMessage>>>();
	const mapRevisions = new Map<string, number>();
	const mapWatchCalls: {
		name: string;
		subscriberId: string;
		keys: string[];
		aliases: string[];
	}[] = [];
	const mapUnwatchCalls: {
		name: string;
		subscriberId: string;
		keys: string[];
		aliases: string[];
	}[] = [];
	let subscribeError: unknown = null;
	let updateHandler: MockUpdateHandler | null = null;

	function broadcastMap(name: string, message: MapMessage) {
		for (const channel of mapChannels.get(name)?.values() ?? []) {
			channel.onmessage(structuredClone(message));
		}
	}

	function emitMapDelta(
		name: string,
		delta: {
			upserts?: Record<string, unknown>;
			removed?: string[];
			aliases?: Record<string, string>;
			removedAliases?: string[];
		}
	): number {
		const nextRevision = (mapRevisions.get(name) ?? 0) + 1;
		mapRevisions.set(name, nextRevision);
		broadcastMap(name, {
			kind: 'delta',
			revision: nextRevision,
			...delta
		});
		return nextRevision;
	}

	function emitMapReset(
		name: string,
		payload: { upserts?: Record<string, unknown>; aliases?: Record<string, string> } = {}
	): number {
		const nextRevision = (mapRevisions.get(name) ?? 0) + 1;
		mapRevisions.set(name, nextRevision);
		broadcastMap(name, {
			kind: 'reset',
			revision: nextRevision,
			...payload
		});
		return nextRevision;
	}

	function ensureEntry(name: string) {
		let entry = entries.get(name);
		if (!entry) {
			entry = { revision: 0, value: undefined };
			entries.set(name, entry);
		}
		return entry;
	}

	function broadcast(name: string, message: SyncMessage, excludeSubscriberId?: string) {
		for (const [id, channel] of channels.get(name) ?? []) {
			if (excludeSubscriberId && id === excludeSubscriberId) continue;
			channel.onmessage(structuredClone(message));
		}
	}

	function emitSnapshot(name: string, value: unknown, excludeSubscriberId?: string): number {
		const entry = ensureEntry(name);
		entry.revision += 1;
		entry.value = structuredClone(value);
		broadcast(
			name,
			{ kind: 'snapshot', revision: entry.revision, value: structuredClone(entry.value) },
			excludeSubscriberId
		);
		return entry.revision;
	}

	function emitDelta(name: string, patch: JsonPatchOp[], excludeSubscriberId?: string): number {
		const entry = ensureEntry(name);
		const baseRevision = entry.revision;
		entry.value = applyJsonPatch(entry.value, patch);
		entry.revision += 1;
		broadcast(
			name,
			{
				kind: 'delta',
				baseRevision,
				revision: entry.revision,
				patch: structuredClone(patch)
			},
			excludeSubscriberId
		);
		return entry.revision;
	}

	function setSeedValue(name: string, value: unknown, revision = 1) {
		entries.set(name, { revision, value: structuredClone(value) });
	}

	function getEntry(name: string) {
		return entries.get(name);
	}

	async function invoke(
		command: string,
		args: {
			name?: string;
			subscriberId?: string;
			mode?: DeliveryMode | MapDeliveryMode;
			channel?: MockChannelSink<SyncMessage> | MockChannelSink<MapMessage>;
			keys?: string[];
			aliases?: string[];
			state?: StateUpdatePayload;
		} = {}
	): Promise<unknown> {
		if (command === 'subscribe_map' && args.name && args.channel) {
			if (subscribeError) throw subscribeError;
			const subscriberId = `map-sub-${nextSubscriberId++}`;
			const map = mapChannels.get(args.name) ?? new Map<string, MockChannelSink<MapMessage>>();
			map.set(subscriberId, args.channel as MockChannelSink<MapMessage>);
			mapChannels.set(args.name, map);
			const revision = mapRevisions.get(args.name) ?? 0;
			(args.channel as MockChannelSink<MapMessage>).onmessage({ kind: 'ready', revision });
			return subscriberId;
		}
		if (command === 'unsubscribe_map' && args.name && args.subscriberId) {
			return mapChannels.get(args.name)?.delete(args.subscriberId) ?? false;
		}
		if (command === 'watch_map_keys' && args.name && args.subscriberId) {
			mapWatchCalls.push({
				name: args.name,
				subscriberId: args.subscriberId,
				keys: [...(args.keys ?? [])],
				aliases: [...(args.aliases ?? [])]
			});
			return true;
		}
		if (command === 'unwatch_map_keys' && args.name && args.subscriberId) {
			mapUnwatchCalls.push({
				name: args.name,
				subscriberId: args.subscriberId,
				keys: [...(args.keys ?? [])],
				aliases: [...(args.aliases ?? [])]
			});
			return true;
		}
		if (command === 'subscribe_state' && args.name && args.channel) {
			if (subscribeError) throw subscribeError;
			const subscriberId = `sub-${nextSubscriberId++}`;
			const stateChannel = args.channel as MockChannelSink<SyncMessage>;
			const map = channels.get(args.name) ?? new Map<string, MockChannelSink>();
			map.set(subscriberId, stateChannel);
			channels.set(args.name, map);
			subscribeCalls.push({
				name: args.name,
				subscriberId,
				mode: args.mode as DeliveryMode | undefined,
				channel: stateChannel
			});
			return subscriberId;
		}
		if (command === 'unsubscribe_state' && args.name && args.subscriberId) {
			unsubscribeCalls.push({ name: args.name, subscriberId: args.subscriberId });
			return channels.get(args.name)?.delete(args.subscriberId) ?? false;
		}
		if (command === 'snapshot_state' && args.name) {
			snapshotCalls.push({ name: args.name, subscriberId: args.subscriberId });
			const entry = ensureEntry(args.name);
			return {
				revision: entry.revision,
				value: structuredClone(entry.value)
			} satisfies StateSnapshot;
		}
		if (command === 'update_state' && args.state) {
			const { name, baseRevision, payload, subscriberId } = args.state;
			const entry = ensureEntry(name);
			const nextValue =
				payload.kind === 'full'
					? structuredClone(payload.value)
					: applyJsonPatch(entry.value, payload.patch);
			const recorded: RecordedUpdate = {
				name,
				baseRevision,
				payload: structuredClone(payload),
				value: structuredClone(nextValue),
				subscriberId
			};
			updateCalls.push(recorded);

			const helpers = {
				get currentRevision() {
					return entry.revision;
				},
				get currentValue() {
					return structuredClone(entry.value);
				},
				commit(overrideValue?: unknown, canonical?: unknown): UpdateOutcome {
					const committed = overrideValue !== undefined ? overrideValue : nextValue;
					entry.revision += 1;
					entry.value = structuredClone(committed);
					broadcast(
						name,
						{ kind: 'snapshot', revision: entry.revision, value: structuredClone(entry.value) },
						subscriberId
					);
					return canonical !== undefined
						? { status: 'synced', revision: entry.revision, canonical: structuredClone(canonical) }
						: { status: 'synced', revision: entry.revision };
				},
				unchanged(): UpdateOutcome {
					return { status: 'unchanged', revision: entry.revision };
				},
				stale(snapshotValue?: unknown): UpdateOutcome {
					if (snapshotValue !== undefined) {
						entry.revision += 1;
						entry.value = structuredClone(snapshotValue);
					}
					return {
						status: 'stale',
						snapshot: {
							revision: entry.revision,
							value: structuredClone(entry.value)
						}
					};
				}
			};

			if (updateHandler) {
				return updateHandler(recorded, helpers);
			}
			if (baseRevision !== entry.revision) {
				return helpers.stale();
			}
			if (JSON.stringify(nextValue) === JSON.stringify(entry.value)) {
				return helpers.unchanged();
			}
			return helpers.commit();
		}
		return undefined;
	}

	function reset() {
		nextSubscriberId = 1;
		entries.clear();
		channels.clear();
		mapChannels.clear();
		mapRevisions.clear();
		subscribeCalls.length = 0;
		unsubscribeCalls.length = 0;
		snapshotCalls.length = 0;
		updateCalls.length = 0;
		mapWatchCalls.length = 0;
		mapUnwatchCalls.length = 0;
		subscribeError = null;
		updateHandler = null;
	}

	return {
		channels,
		mapChannels,
		subscribeCalls,
		unsubscribeCalls,
		snapshotCalls,
		updateCalls,
		mapWatchCalls,
		mapUnwatchCalls,
		get subscribeError() {
			return subscribeError;
		},
		set subscribeError(value: unknown) {
			subscribeError = value;
		},
		get updateHandler() {
			return updateHandler;
		},
		set updateHandler(value: MockUpdateHandler | null) {
			updateHandler = value;
		},
		emitSnapshot,
		emitDelta,
		emitMapDelta,
		emitMapReset,
		setSeedValue,
		getEntry,
		invoke,
		reset
	};
}

export class MockChannel<T = SyncMessage> {
	onmessage: (message: T) => void;
	constructor(onmessage?: (message: T) => void) {
		this.onmessage = onmessage ?? (() => {});
	}
}
