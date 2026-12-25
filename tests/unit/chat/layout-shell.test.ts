import { readFileSync } from 'node:fs';
import path from 'node:path';
import { describe, expect, test } from 'vitest';

const appLayout = readFileSync(path.resolve('src/routes/app/+layout.svelte'), 'utf8');
const chatPage = readFileSync(
	path.resolve('src/routes/app/chat/[provider]/[id]/+page.svelte'),
	'utf8'
);
const chatComposer = readFileSync(
	path.resolve('src/lib/components/chat/chat-composer.svelte'),
	'utf8'
);

describe('chat layout containment', () => {
	test('provides a definite, non-growing app-shell height chain', () => {
		expect(appLayout).toContain('class="h-dvh min-h-0 overflow-hidden"');
		expect(appLayout).toContain(
			'class="flex h-full min-h-0 w-full max-w-full min-w-0 flex-col flex-nowrap overflow-hidden outline-hidden"'
		);
		expect(appLayout).toContain('class="relative flex min-h-0 w-full grow overflow-hidden"');
	});

	test('keeps the feed shrinkable and the composer surfaces fixed', () => {
		expect(chatPage).toContain(
			'class="flex h-full min-h-0 w-full flex-col flex-nowrap overflow-hidden"'
		);
		expect(chatPage).toContain('class="relative min-h-0 grow"');
		expect(chatPage).not.toContain('data-chat-input-error');
		expect(chatPage).toContain('<ChatComposer');
		expect(chatComposer).toContain('data-chat-composer');
		expect(chatComposer).toContain('relative shrink-0 border-t');
		expect(chatComposer).toContain('data-chat-input');
		expect(chatComposer).toContain('[scrollbar-width:none]');
		expect(chatComposer).toContain('[&::-webkit-scrollbar]:hidden');
	});
});
