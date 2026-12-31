import { Channel } from '@tauri-apps/api/core';
import {
	commands,
	type ChatFeedContext,
	type ChatFeedRequest,
	type ChatHistoryPage,
	type ChatRoomInfo,
	type ChatRoomRef,
	type FeedFrame,
	type ChatUserHistoryScope,
	type LoadOlderChannelHistoryRequest,
	type LoadOlderUserHistoryRequest,
	type UserHistoryTarget
} from '#lib/bindings.ts';

interface BaseFeedTransport {
	context(): Promise<ChatFeedContext>;
	acknowledge(request: ChatFeedRequest, cursor: number): Promise<unknown>;
	unsubscribe(request: ChatFeedRequest): Promise<unknown>;
}

export interface RoomFeedTransport extends BaseFeedTransport {
	subscribe(
		room: ChatRoomRef,
		request: ChatFeedRequest,
		receive: (frame: FeedFrame) => void
	): Promise<ChatRoomInfo>;
}

export interface UserHistoryFeedTransport extends BaseFeedTransport {
	subscribe(
		scope: ChatUserHistoryScope,
		target: UserHistoryTarget,
		request: ChatFeedRequest,
		receive: (frame: FeedFrame) => void
	): Promise<void>;
}

const baseNativeTransport: BaseFeedTransport = {
	async context() {
		const result = await commands.getChatFeedContext();
		if (result.status === 'error') throw new Error(result.error);
		return result.data;
	},
	acknowledge: (request, cursor) => commands.acknowledgeChat(request, cursor),
	unsubscribe: (request) => commands.unsubscribeChat(request)
};

const nativeRoomTransport: RoomFeedTransport = {
	...baseNativeTransport,
	async subscribe(room, request, receive) {
		const result = await commands.subscribeChat(room, request, new Channel<FeedFrame>(receive));
		if (result.status === 'error') throw new Error(result.error);
		return result.data;
	}
};

const nativeUserHistoryTransport: UserHistoryFeedTransport = {
	...baseNativeTransport,
	async subscribe(scope, target, request, receive) {
		const result = await commands.subscribeUserHistory(
			scope,
			target,
			request,
			new Channel<FeedFrame>(receive)
		);
		if (result.status === 'error') throw new Error(result.error);
	}
};

let nextRevision = 0;

function openManagedFeed<T>(
	subscribe: (request: ChatFeedRequest, receive: (frame: FeedFrame) => void) => Promise<T>,
	receive: (frame: FeedFrame) => void,
	transport: BaseFeedTransport
) {
	const revision = ++nextRevision;
	let request: ChatFeedRequest | undefined;
	let closed = false;
	let cursor = -1;
	let pendingCount = 0;
	let timer: ReturnType<typeof setTimeout> | undefined;
	const unsubscribe = () => {
		if (request) void transport.unsubscribe(request).catch(() => {});
	};
	const acknowledge = () => {
		if (timer !== undefined) clearTimeout(timer);
		timer = undefined;
		if (closed || !request || cursor < 0 || pendingCount === 0) return;
		pendingCount = 0;
		void transport.acknowledge(request, cursor).catch(() => {});
	};
	const ready = transport.context().then((context) => {
		request = { epoch: context.epoch, revision };
		if (closed) {
			unsubscribe();
			throw new Error('subscription canceled');
		}
		return subscribe(request, (frame) => {
			if (closed || frame.cursor < cursor) return;
			receive(frame);
			cursor = frame.cursor;
			pendingCount += 1;
			if (pendingCount >= 32) acknowledge();
			else if (timer === undefined) timer = setTimeout(acknowledge, 16);
		});
	});
	void ready.catch(() => {});
	function dispose() {
		if (closed) return;
		closed = true;
		if (timer !== undefined) clearTimeout(timer);
		window.removeEventListener('beforeunload', dispose);
		unsubscribe();
	}
	window.addEventListener('beforeunload', dispose);
	return { ready, dispose };
}

export function openRoomFeed(
	room: ChatRoomRef,
	receive: (frame: FeedFrame) => void,
	transport: RoomFeedTransport = nativeRoomTransport
) {
	return openManagedFeed(
		(request, onFrame) => transport.subscribe(room, request, onFrame),
		receive,
		transport
	);
}

export function openUserHistoryFeed(
	scope: ChatUserHistoryScope,
	target: UserHistoryTarget,
	receive: (frame: FeedFrame) => void,
	transport: UserHistoryFeedTransport = nativeUserHistoryTransport
) {
	return openManagedFeed(
		(request, onFrame) => transport.subscribe(scope, target, request, onFrame),
		receive,
		transport
	);
}

export async function loadOlderChannelHistory(
	request: LoadOlderChannelHistoryRequest
): Promise<ChatHistoryPage> {
	const result = await commands.loadOlderChannelHistory(request);
	if (result.status === 'error') throw new Error(result.error);
	return result.data;
}

export async function loadOlderUserHistory(
	request: LoadOlderUserHistoryRequest
): Promise<ChatHistoryPage> {
	const result = await commands.loadOlderUserHistory(request);
	if (result.status === 'error') throw new Error(result.error);
	return result.data;
}
