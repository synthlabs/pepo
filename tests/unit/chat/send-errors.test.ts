import { beforeEach, describe, expect, it, vi } from 'vitest';
const capture = vi.hoisted(() => vi.fn());
vi.mock('#lib/errors/controller.ts', () => ({ appErrors: { capture } }));
vi.mock('$utils/inbound', () => ({ errorDetails: (error: unknown) => String(error) }));
import { captureChatSendError, formatCooldownMessage } from '#lib/chat/send-errors.ts';

describe('correlated chat send feedback', () => {
	beforeEach(() => {
		capture.mockClear();
	});

	it('keeps rejection guidance and technical capture policy while attaching the attempt ID', () => {
		const rejection = {
			kind: 'rejected',
			message: 'Try later',
			details: 'MsgRejected',
			attempt_id: 'native',
			retry_after_ms: null
		};
		expect(captureChatSendError('maya', rejection, 'frontend')).toEqual({
			kind: 'rejected',
			tone: 'error',
			message: 'Try later',
			retryAfterMs: null,
			restoreDraft: false
		});
		expect(capture).toHaveBeenLastCalledWith(
			{ ...rejection, channel: 'maya', attempt_id: 'frontend' },
			expect.objectContaining({ source: 'chat.send' }),
			false
		);
		expect(captureChatSendError('maya', new Error('invoke failed'), 'invoke-id')).toBeNull();
		expect(capture).toHaveBeenLastCalledWith(
			expect.objectContaining({ kind: 'unexpected', attempt_id: 'invoke-id' }),
			expect.anything(),
			true
		);
	});

	it('treats soft cooldowns as non-error cooldown notices with draft restoration', () => {
		const duplicate = {
			kind: 'duplicate',
			message: 'Wait 18s before sending the same message again.',
			details: 'MsgDuplicate',
			attempt_id: 'dup-1',
			retry_after_ms: 17_400
		};
		expect(captureChatSendError('maya', duplicate, 'dup-1')).toEqual({
			kind: 'duplicate',
			tone: 'cooldown',
			message: 'Wait 18s before sending the same message again.',
			retryAfterMs: 17_400,
			restoreDraft: true
		});

		const slowMode = {
			kind: 'slow_mode',
			message: 'You will be able to talk again in 12 seconds.',
			details: 'MsgSlowmode',
			attempt_id: 'slow-1',
			retry_after_ms: 12_000
		};
		expect(captureChatSendError('maya', slowMode, 'slow-1')).toEqual({
			kind: 'slow_mode',
			tone: 'cooldown',
			message: 'You will be able to talk again in 12 seconds.',
			retryAfterMs: 12_000,
			restoreDraft: true
		});

		const rateLimited = {
			kind: 'rate_limited',
			message: 'Too fast',
			details: 'MsgRatelimit',
			attempt_id: 'rate-1',
			retry_after_ms: 0
		};
		expect(captureChatSendError('maya', rateLimited, 'rate-1')).toEqual({
			kind: 'rate_limited',
			tone: 'cooldown',
			message: 'Too fast',
			retryAfterMs: null,
			restoreDraft: true
		});

		expect(capture).not.toHaveBeenCalled();
	});

	it('formats live countdown copy with ceiling seconds and minimum 1s', () => {
		expect(formatCooldownMessage('duplicate', 18_100, 'fallback')).toBe(
			'Wait 19s before sending the same message again.'
		);
		expect(formatCooldownMessage('duplicate', 200, 'fallback')).toBe(
			'Wait 1s before sending the same message again.'
		);
		expect(formatCooldownMessage('slow_mode', 11_001, 'fallback')).toBe(
			'Slow mode is active — wait 12s before sending again.'
		);
		expect(formatCooldownMessage('rate_limited', 5_000, 'Too fast')).toBe('Too fast');
	});
});
