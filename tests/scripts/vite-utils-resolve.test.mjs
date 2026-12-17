import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { pathToFileURL } from 'node:url';
import { build as viteBuild } from 'vite';
import {
	isBarePackageSpecifier,
	isInsideUtilsJs,
	resolveUtilsFromRoot,
	SHARED_UTILS_DEDUPE
} from '../../scripts/vite-utils-resolve.mjs';
import viteConfigExport from '../../vite.config.js';

test('isBarePackageSpecifier distinguishes npm packages from relative, virtual, and alias ids', () => {
	assert.equal(isBarePackageSpecifier('svelte-sonner'), true);
	assert.equal(isBarePackageSpecifier('@lucide/svelte/icons/info'), true);
	assert.equal(isBarePackageSpecifier('@tauri-apps/plugin-opener'), true);

	assert.equal(isBarePackageSpecifier(''), false);
	assert.equal(isBarePackageSpecifier('./UpdateToast.svelte'), false);
	assert.equal(isBarePackageSpecifier('../log'), false);
	assert.equal(isBarePackageSpecifier('/src/app.css'), false);
	assert.equal(isBarePackageSpecifier('$lib/bindings'), false);
	assert.equal(isBarePackageSpecifier('$utils/updater'), false);
	assert.equal(isBarePackageSpecifier('node:path'), false);
	assert.equal(isBarePackageSpecifier('virtual:test'), false);
	assert.equal(isBarePackageSpecifier('\0svelte'), false);
});

test('isInsideUtilsJs matches only files under utils/js and strips query suffixes', () => {
	const rootDir = path.resolve('/workspace/pepo');
	const utilsJsDir = path.join(rootDir, 'utils', 'js');

	assert.equal(
		isInsideUtilsJs(path.join(utilsJsDir, 'updater', 'controller.svelte.ts'), utilsJsDir),
		true
	);
	assert.equal(
		isInsideUtilsJs(
			`${path.join(utilsJsDir, 'updater', 'UpdateToast.svelte')}?svelte&type=script`,
			utilsJsDir
		),
		true
	);
	assert.equal(
		isInsideUtilsJs(path.join(rootDir, 'src', 'routes', '+layout.svelte'), utilsJsDir),
		false
	);
	assert.equal(
		isInsideUtilsJs(
			path.join(rootDir, 'utils', 'node_modules', 'svelte-sonner', 'dist', 'index.js'),
			utilsJsDir
		),
		false
	);
});

test('resolveUtilsFromRoot re-roots bare imports from utils/js to root package.json', async () => {
	const rootDir = path.resolve('/workspace/pepo');
	const plugin = resolveUtilsFromRoot(rootDir);
	const resolveId =
		typeof plugin.resolveId === 'function' ? plugin.resolveId : plugin.resolveId?.handler;
	assert.equal(typeof resolveId, 'function');

	const calls = [];
	const ctx = {
		async resolve(source, importer, options) {
			calls.push({ source, importer, options });
			return { id: `/resolved/${source}` };
		}
	};

	const utilsImporter = path.join(rootDir, 'utils', 'js', 'updater', 'controller.svelte.ts');
	const redirected = await resolveId.call(ctx, 'svelte-sonner', utilsImporter, { custom: true });
	assert.deepEqual(redirected, { id: '/resolved/svelte-sonner' });
	assert.deepEqual(calls, [
		{
			source: 'svelte-sonner',
			importer: path.join(rootDir, 'package.json'),
			options: { custom: true, skipSelf: true }
		}
	]);

	// Relative imports and files outside utils/js are ignored.
	assert.equal(await resolveId.call(ctx, './UpdateToast.svelte', utilsImporter, {}), null);
	assert.equal(
		await resolveId.call(
			ctx,
			'svelte-sonner',
			path.join(rootDir, 'src', 'lib', 'components', 'ui', 'sonner', 'sonner.svelte'),
			{}
		),
		null
	);
	assert.equal(calls.length, 1);
});

test('vite build shares one singleton across src and utils/js when utils/node_modules has a duplicate package', async (t) => {
	const tmpRoot = mkdtempSync(path.join(tmpdir(), 'pepo-utils-dedupe-'));
	t.after(() => {
		assert.equal(path.dirname(path.resolve(tmpRoot)), path.resolve(tmpdir()));
		rmSync(tmpRoot, { recursive: true, force: true });
	});

	const writeFile = (relPath, content) => {
		const fullPath = path.join(tmpRoot, relPath);
		mkdirSync(path.dirname(fullPath), { recursive: true });
		writeFileSync(fullPath, content, 'utf8');
	};

	const fakeToastPkg = JSON.stringify({ name: 'fake-toast', type: 'module', main: 'index.js' });
	const fakeToastSource = `
export const state = { items: [] };
export function push(value) {
	state.items.push(value);
}
`;

	writeFile('package.json', JSON.stringify({ name: 'fixture-root', type: 'module' }));
	writeFile('node_modules/fake-toast/package.json', fakeToastPkg);
	writeFile('node_modules/fake-toast/index.js', fakeToastSource);
	writeFile('utils/package.json', JSON.stringify({ name: 'fixture-utils', type: 'module' }));
	writeFile('utils/node_modules/fake-toast/package.json', fakeToastPkg);
	writeFile('utils/node_modules/fake-toast/index.js', fakeToastSource);
	writeFile(
		'utils/js/updater.js',
		`import { push } from 'fake-toast';\nexport function notify() { push('0.2.38'); }\n`
	);
	writeFile(
		'src/entry.js',
		`import { state } from 'fake-toast';\nimport { notify } from '../utils/js/updater.js';\nnotify();\nexport const items = state.items;\n`
	);

	const runBundle = async (outName, plugins) => {
		const outDir = path.join(tmpRoot, 'dist', outName);
		await viteBuild({
			configFile: false,
			root: tmpRoot,
			logLevel: 'silent',
			plugins,
			build: {
				outDir,
				emptyOutDir: true,
				minify: false,
				lib: {
					entry: path.join(tmpRoot, 'src/entry.js'),
					formats: ['es'],
					fileName: 'bundle'
				}
			}
		});
		const mod = await import(`${pathToFileURL(path.join(outDir, 'bundle.js')).href}?t=${outName}`);
		return mod.items;
	};

	// Without the plugin, utils/js resolves fake-toast from utils/node_modules and writes to a separate state.
	const splitItems = await runBundle('without-plugin', []);
	assert.deepEqual(splitItems, []);

	// With resolveUtilsFromRoot, both src and utils/js share the root node_modules singleton.
	const sharedItems = await runBundle('with-plugin', [resolveUtilsFromRoot(tmpRoot)]);
	assert.deepEqual(sharedItems, ['0.2.38']);
});

test('vite.config.js wires resolveUtilsFromRoot and svelte-sonner deduplication', async () => {
	const resolved =
		typeof viteConfigExport === 'function'
			? await viteConfigExport({ command: 'build', mode: 'production' })
			: viteConfigExport;

	const plugins = (resolved.plugins ?? []).flat();
	assert.ok(
		plugins.some(
			(plugin) =>
				plugin && typeof plugin === 'object' && plugin.name === 'pepo-resolve-utils-from-root'
		),
		'Expected vite.config.js to register pepo-resolve-utils-from-root plugin'
	);
	for (const pkg of SHARED_UTILS_DEDUPE) {
		assert.ok(
			resolved.resolve?.dedupe?.includes(pkg),
			`Expected vite.config.js resolve.dedupe to include ${pkg}`
		);
	}
});
