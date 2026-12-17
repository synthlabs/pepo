import type { ChatSendError, ChatSendErrorKind } from '#lib/bindings.ts';
import { errorDetails } from '$utils/inbound';
import { appErrors } from '#lib/errors/controller.ts';

const KINDS: ReadonlySet<string> = new Set<ChatSendErrorKind>([
	'authentication',
	'permission_denied',
	'duplicate',
	'slow_mode',
	'rate_limited',
	'rejected',
	'connection',
	'timeout',
	'unexpected'
]);
const SOFT_COOLDOWN_KINDS: ReadonlySet<string> = new Set<ChatSendErrorKind>([
	'duplicate',
	'slow_mode',
	'rate_limited'
]);
const UNEXPECTED_MESSAGE = 'Could not send this message.';

export type ChatSendFeedbackTone = 'error' | 'cooldown';

export interface ChatSendFeedback {
	kind: ChatSendErrorKind;
	tone: ChatSendFeedbackTone;
	message: string;
	retryAfterMs: number | null;
	restoreDraft: boolean;
}

export function isSoftCooldownKind(kind: unknown): kind is ChatSendErrorKind {
	return typeof kind === 'string' && SOFT_COOLDOWN_KINDS.has(kind);
}

export function formatCooldownMessage(
	kind: ChatSendErrorKind,
	remainingMs: number,
	fallback: string
): string {
	const seconds = Math.max(1, Math.ceil(remainingMs / 1000));
	if (kind === 'duplicate') {
		return `Wait ${seconds}s before sending the same message again.`;
	}
	if (kind === 'slow_mode') {
		return `Slow mode is active — wait ${seconds}s before sending again.`;
	}
	return fallback;
}

// Invoke-level failures reject with a plain string even though the binding types them.
export function isChatSendError(value: unknown): value is ChatSendError {
	if (!value || typeof value !== 'object') return false;
	const { kind, message, details, attempt_id, retry_after_ms } = value as Record<string, unknown>;
	return (
		typeof kind === 'string' &&
		KINDS.has(kind) &&
		typeof message === 'string' &&
		typeof details === 'string' &&
		(attempt_id == null || typeof attempt_id === 'string') &&
		(retry_after_ms == null || typeof retry_after_ms === 'number')
	);
}

export function captureChatSendError(
	channel: string,
	error: unknown,
	attemptId: string | null = null
): ChatSendFeedback | null {
	const sendError: ChatSendError = isChatSendError(error)
		? { ...error, retry_after_ms: error.retry_after_ms ?? null }
		: {
				kind: 'unexpected',
				message: UNEXPECTED_MESSAGE,
				details: errorDetails(error),
				attempt_id: null,
				retry_after_ms: null
			};
	const retryAfterMs =
		typeof sendError.retry_after_ms === 'number' &&
		Number.isFinite(sendError.retry_after_ms) &&
		sendError.retry_after_ms > 0
			? sendError.retry_after_ms
			: null;
	if (isSoftCooldownKind(sendError.kind)) {
		return {
			kind: sendError.kind,
			tone: 'cooldown',
			message: sendError.message,
			retryAfterMs,
			restoreDraft: true
		};
	}
	const technical = sendError.kind === 'unexpected';
	appErrors.capture(
		{ channel, ...sendError, attempt_id: attemptId ?? sendError.attempt_id ?? null },
		{
			source: 'chat.send',
			title: channel ? `Could not send a message to #${channel}` : 'Could not send a message'
		},
		technical
	);
	return technical
		? null
		: {
				kind: sendError.kind,
				tone: 'error',
				message: sendError.message,
				retryAfterMs: null,
				restoreDraft: false
			};
}
