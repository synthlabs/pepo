import assert from 'node:assert/strict';
import { mkdir, readdir, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { test as base, type CDPSession, type Page, type TestInfo } from '@playwright/test';

export async function until<T>(
	check: () => T | Promise<T>,
	message: string,
	timeout = 20000
): Promise<NonNullable<T>> {
	const deadline = Date.now() + timeout;
	let cause: unknown;
	while (Date.now() < deadline) {
		try {
			const value = await check();
			if (value) return value;
		} catch (error) {
			cause = error;
		}
		await delay(10);
	}
	throw new Error(message, { cause });
}

export async function waitForExpression<T = unknown>(
	page: Page,
	expression: string,
	timeout = 15000
): Promise<T> {
	try {
		const handle = await page.waitForFunction(
			(source) => {
				try {
					const value = (0, eval)(source);
					if (!value) return false;
					return value instanceof Node ? true : value;
				} catch {
					return false;
				}
			},
			expression,
			{ timeout, polling: 'raf' }
		);
		try {
			return (await handle.jsonValue()) as T;
		} finally {
			await handle.dispose();
		}
	} catch (cause) {
		throw new Error(`Timed out waiting for: ${expression}`, { cause });
	}
}

export async function waitForSettledAnimations(
	page: Page,
	selector: string,
	timeout = 5000
): Promise<void> {
	await page.waitForFunction(
		(sel) =>
			Array.from(document.querySelectorAll(sel)).every((element) =>
				element
					.getAnimations()
					.every(
						(animation) =>
							animation.playState !== 'running' ||
							animation.effect?.getComputedTiming().iterations === Infinity
					)
			),
		selector,
		{ timeout, polling: 'raf' }
	);
}

export async function attachPageErrorCapture(page: Page): Promise<{
	errors: string[];
	assertNoErrors: () => Promise<void>;
}> {
	const errors: string[] = [];
	page.on('pageerror', (error) => errors.push(error.message));
	await page.exposeFunction('__pepoRecordWindowError', (message: string) => {
		errors.push(message);
	});
	await page.addInitScript(() => {
		window.addEventListener('error', (event) => {
			// Playwright pageerror already records thrown Error objects; capture error-less
			// window error events (such as ResizeObserver loop notifications) to match inbound capture.
			if (!event.message || event.error) return;
			const record = (window as unknown as { __pepoRecordWindowError?: (msg: string) => void })
				.__pepoRecordWindowError;
			record?.(event.message);
		});
	});
	return {
		errors,
		assertNoErrors: async () => {
			if (!page.isClosed()) {
				await page.evaluate(() => undefined).catch(() => {});
			}
			assert.deepEqual(errors, [], 'No uncaught frontend exceptions or window error events');
		}
	};
}

export async function createBrowserApp(page: Page, testInfo: TestInfo, session: CDPSession) {
	const artifacts = testInfo.outputPath('measurements');
	await mkdir(artifacts, { recursive: true });
	const errorCapture = await attachPageErrorCapture(page);

	const evaluate = <T = unknown>(expression: string): Promise<T> =>
		page.evaluate(expression) as Promise<T>;
	const waitFor = async <T = unknown>(expression: string, timeout = 15000): Promise<T> =>
		waitForExpression<T>(page, expression, timeout);
	const waitForAnimations = async (selector: string, timeout = 5000): Promise<void> =>
		waitForSettledAnimations(page, selector, timeout);
	const cdp = session.send.bind(session);
	const viewport = async (width: number, height: number) => page.setViewportSize({ width, height });
	const save = async (name: string, value: unknown) => {
		await writeFile(join(artifacts, `${name}.json`), JSON.stringify(value, null, 2));
	};

	return {
		page,
		cdp,
		evaluate,
		waitFor,
		waitForAnimations,
		viewport,
		save,
		errors: errorCapture.errors,
		assertNoErrors: errorCapture.assertNoErrors,
		artifacts
	};
}

export type BrowserApp = Awaited<ReturnType<typeof createBrowserApp>>;

export function capturedBaseURL(): string {
	const port = process.env.PEPO_BROWSER_PORT;
	assert.match(port ?? '', /^\d+$/, 'Pepo browser server port was not captured');
	return `http://127.0.0.1:${port}`;
}

export const test = base.extend<{ app: BrowserApp }>({
	// eslint-disable-next-line no-empty-pattern
	baseURL: async ({}, use) => {
		await use(capturedBaseURL());
	},
	app: async ({ page }, use, testInfo) => {
		const session = await page.context().newCDPSession(page);
		await session.send('Emulation.setFocusEmulationEnabled', { enabled: true });
		const app = await createBrowserApp(page, testInfo, session);
		try {
			await use(app);
			await app.assertNoErrors();
		} finally {
			if (testInfo.status !== testInfo.expectedStatus && !page.isClosed()) {
				try {
					await app.save('failure-state', {
						url: page.url(),
						errors: app.errors,
						html: await page.content()
					});
				} catch {
					// ignore capture failure on closed page
				}
			}
			for (const file of await readdir(app.artifacts)) {
				if (file.endsWith('.json')) {
					await testInfo.attach(file, {
						path: join(app.artifacts, file),
						contentType: 'application/json'
					});
				}
			}
			await session.detach().catch(() => {});
		}
	}
});
