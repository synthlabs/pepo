import { test, expect } from '@playwright/test';
import { fileURLToPath } from 'node:url';
import type { ViteDevServer } from 'vite';
import { attachPageErrorCapture } from '../support/browser/fixtures';

let server: ViteDevServer;
let origin: string;

test.beforeAll(async () => {
	const { createServer } = await import('vite');
	const { sveltekit } = await import('@sveltejs/kit/vite');
	const root = fileURLToPath(new URL('../support/browser/kit-router/', import.meta.url));
	server = await createServer({
		configFile: false,
		root,
		plugins: [sveltekit({ outDir: 'node_modules/.svelte-kit' })],
		server: { host: '127.0.0.1', port: 0, hmr: false },
		logLevel: 'error'
	});
	await server.listen();
	const address = server.httpServer?.address();
	if (!address || typeof address === 'string') throw new Error('Expected a local Kit server');
	origin = 'http://127.0.0.1:' + address.port;
});

test.afterAll(async () => {
	await server?.close();
});

test('Kit keeps one shallow entry across nested overlays and channel navigation', async ({
	page
}) => {
	const { assertNoErrors } = await attachPageErrorCapture(page);
	const click = (name: string) => page.getByRole('button', { name, exact: true }).click();
	const panel = page.getByTestId('panel');
	const room = page.getByTestId('room');
	const marker = page.getByTestId('marker');
	const length = () => page.evaluate(() => history.length);
	const back = () => page.evaluate(() => history.back());
	await page.goto(origin + '/app/chat/twitch/maya?view=chat#latest');
	await expect(room).toHaveText('maya');
	await click('Settings');
	await expect(marker).not.toHaveText('none');
	await expect(page).toHaveURL(origin + '/app/chat/twitch/maya?view=chat#latest');
	await back();
	await expect(panel).toHaveText('closed');
	await click('Luna');
	await expect(room).toHaveText('luna');
	const baseline = await length();

	await click('Settings');
	await expect(marker).not.toHaveText('none');
	await click('Notifications');
	await expect(panel).toHaveText('notifications');
	expect(await length()).toBe(baseline + 1);
	await back();
	await expect(panel).toHaveText('settings');
	await expect(marker).not.toHaveText('none');
	expect(await length()).toBe(baseline + 1);
	await click('Notifications');
	await click('Rapid Back');
	await expect(panel).toHaveText('closed');
	await expect(marker).toHaveText('none');
	await expect(room).toHaveText('luna');

	await click('Settings');
	await expect(marker).not.toHaveText('none');
	await click('Dismiss');
	await expect(marker).toHaveText('none');
	await page.evaluate(
		() =>
			new Promise<void>((resolve) => {
				let pops = 0;
				function visit() {
					if (++pops === 2) {
						window.removeEventListener('popstate', visit);
						resolve();
					}
				}
				window.addEventListener('popstate', visit);
				history.forward();
			})
	);
	await expect(panel).toHaveText('closed');
	await expect(marker).toHaveText('none');

	await click('Settings');
	await click('Luna');
	await expect(marker).toHaveText('none');
	await expect(panel).toHaveText('closed');
	await expect(room).toHaveText('luna');
	expect(await length()).toBe(baseline + 1);

	await click('Settings');
	await click('Maya');
	await expect(room).toHaveText('maya');
	await expect(panel).toHaveText('closed');
	await back();
	await expect(room).toHaveText('luna');
	await expect(marker).toHaveText('none');
	await back();
	await expect(room).toHaveText('maya');

	await click('Settings');
	await expect(marker).not.toHaveText('none');
	await page.reload();
	await expect(room).toHaveText('maya');
	await expect(marker).toHaveText('none');
	await expect(panel).toHaveText('closed');
	await click('Settings');
	await expect(marker).not.toHaveText('none');
	await click('Luna');
	await expect(room).toHaveText('luna');
	await back();
	await expect(room).toHaveText('maya');
	await expect(marker).toHaveText('none');
	await expect(panel).toHaveText('closed');
	await assertNoErrors();
});
