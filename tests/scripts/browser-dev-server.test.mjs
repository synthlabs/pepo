import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const devServerScript = path.join(root, 'tests/support/browser/dev-server.mjs');

const IMPORT_RE = /(?:^|[\n;{}])\s*(?:import|export)\s+(?:[^'"]*?\s+from\s+)?['"]([^'"]+)['"]/g;

function extractStaticImports(source) {
	const specifiers = [];
	for (const match of source.matchAll(IMPORT_RE)) {
		const spec = match[1];
		if (spec.startsWith('/') || spec.startsWith('./') || spec.startsWith('../')) {
			specifiers.push(spec);
		}
	}
	return specifiers;
}

async function startDevServer(cacheDir) {
	const child = spawn(
		process.execPath,
		[devServerScript, '--host', '127.0.0.1', '--port', '0', '--cache-dir', cacheDir],
		{
			cwd: root,
			stdio: ['ignore', 'pipe', 'pipe'],
			env: { ...process.env, ENABLE_INTERNAL: '0' }
		}
	);
	let stderr = '';
	child.stderr.setEncoding('utf8');
	child.stderr.on('data', (chunk) => {
		stderr += chunk;
	});

	const port = await new Promise((resolve, reject) => {
		let stdout = '';
		const timeout = setTimeout(() => {
			reject(new Error(`Timed out waiting for browser dev server.\n${stdout}\n${stderr}`));
		}, 30000);
		child.stdout.setEncoding('utf8');
		child.stdout.on('data', (chunk) => {
			stdout += chunk;
			const match = stdout.match(/Pepo browser port (\d+)/);
			if (match) {
				clearTimeout(timeout);
				resolve(Number(match[1]));
			}
		});
		child.once('error', (error) => {
			clearTimeout(timeout);
			reject(error);
		});
		child.once('exit', (code, signal) => {
			clearTimeout(timeout);
			reject(
				new Error(
					`Browser dev server exited early (code=${code}, signal=${signal}).\n${stdout}\n${stderr}`
				)
			);
		});
	});

	const stop = async () => {
		if (child.exitCode !== null || child.signalCode !== null) return;
		const exited = new Promise((resolve) => child.once('exit', resolve));
		child.kill();
		await Promise.race([exited, new Promise((resolve) => setTimeout(resolve, 5000))]);
	};

	return { baseUrl: `http://127.0.0.1:${port}`, stop, getStderr: () => stderr };
}

async function fetchModuleGraph(baseUrl, entryPath) {
	const visited = new Set();
	const queue = [entryPath];
	const depHashes = new Set();
	const failures = [];

	while (queue.length > 0) {
		const batch = [];
		while (queue.length > 0 && batch.length < 16) {
			const next = queue.shift();
			if (!next || visited.has(next)) continue;
			visited.add(next);
			batch.push(next);
		}
		await Promise.all(
			batch.map(async (pathname) => {
				const url = new URL(pathname, baseUrl);
				const response = await fetch(url);
				if (response.status !== 200) {
					failures.push(`${response.status} ${response.statusText} ${pathname}`);
					return;
				}
				const version = url.searchParams.get('v');
				if (version && url.pathname.includes('/deps/')) {
					depHashes.add(version);
				}
				const contentType = response.headers.get('content-type') ?? '';
				if (!contentType.includes('javascript')) return;
				const body = await response.text();
				for (const spec of extractStaticImports(body)) {
					const resolved = new URL(spec, url);
					const nextPath = `${resolved.pathname}${resolved.search}`;
					if (!visited.has(nextPath)) {
						queue.push(nextPath);
					}
				}
			})
		);
	}

	return { visitedCount: visited.size, depHashes, failures };
}

test(
	'browser dev server settles Vite dep optimization on cold and stale caches without 504 responses',
	{ timeout: 120000 },
	async (t) => {
		const cacheDir = mkdtempSync(path.join(tmpdir(), 'pepo-vite-cache-test-'));
		t.after(() => {
			assert.equal(path.dirname(path.resolve(cacheDir)), path.resolve(tmpdir()));
			rmSync(cacheDir, { recursive: true, force: true });
		});

		const metadataPath = path.join(cacheDir, 'settings/deps/_metadata.json');

		// 1. Cold cache under concurrent harness requests.
		const coldServer = await startDevServer(cacheDir);
		try {
			const htmlResponses = await Promise.all(
				Array.from({ length: 4 }, (_, i) =>
					fetch(`${coldServer.baseUrl}/app?harness=settings&theme=dark&worker=${i}`)
				)
			);
			for (const res of htmlResponses) {
				assert.equal(res.status, 200);
			}
			const coldGraph = await fetchModuleGraph(coldServer.baseUrl, '/__harness/settings/main.ts');
			assert.deepEqual(coldGraph.failures, [], `Cold cache requests failed: ${coldGraph.failures}`);
			assert.ok(coldGraph.visitedCount > 50, 'Expected settings module graph to load');

			const coldMeta = JSON.parse(readFileSync(metadataPath, 'utf8'));
			assert.ok(
				coldMeta.optimized['@lucide/svelte/icons/info'],
				'Expected @lucide/svelte/icons/info in cold-cache metadata'
			);
			for (const [depName, depInfo] of Object.entries(coldMeta.optimized)) {
				const normalizedSrc = String(depInfo.src ?? '').replaceAll('\\', '/');
				assert.ok(
					!normalizedSrc.includes('utils/node_modules/'),
					`Expected ${depName} to resolve from root node_modules, got ${depInfo.src}`
				);
			}
			assert.ok(coldGraph.depHashes.size > 0, 'Expected optimized deps to be served on cold cache');
		} finally {
			await coldServer.stop();
		}

		// 2. Stale warm cache: remove a dependency from cached metadata while keeping lockfile/config hashes valid.
		const staleMeta = JSON.parse(readFileSync(metadataPath, 'utf8'));
		const removedDep = staleMeta.optimized['@lucide/svelte/icons/info'];
		assert.ok(removedDep, 'Expected @lucide/svelte/icons/info in cached metadata');
		delete staleMeta.optimized['@lucide/svelte/icons/info'];
		writeFileSync(metadataPath, JSON.stringify(staleMeta, null, 2));
		rmSync(path.join(cacheDir, 'settings/deps', removedDep.file), { force: true });

		const staleServer = await startDevServer(cacheDir);
		try {
			const htmlResponses = await Promise.all(
				Array.from({ length: 4 }, (_, i) =>
					fetch(`${staleServer.baseUrl}/app?harness=settings&theme=dark&worker=${i}`)
				)
			);
			for (const res of htmlResponses) {
				assert.equal(res.status, 200);
			}
			const staleGraphs = await Promise.all(
				Array.from({ length: 4 }, () =>
					fetchModuleGraph(staleServer.baseUrl, '/__harness/settings/main.ts')
				)
			);
			const refreshedMeta = JSON.parse(readFileSync(metadataPath, 'utf8'));
			assert.ok(
				refreshedMeta.optimized['@lucide/svelte/icons/info'],
				'Expected @lucide/svelte/icons/info to be re-optimized before serving'
			);
			for (const graph of staleGraphs) {
				assert.deepEqual(graph.failures, [], `Stale warm cache requests failed: ${graph.failures}`);
				assert.deepEqual([...graph.depHashes], [refreshedMeta.browserHash]);
			}
		} finally {
			await staleServer.stop();
		}
	}
);
