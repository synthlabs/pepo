import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { pathToFileURL } from 'node:url';
import ts from 'typescript';
import { build as viteBuild } from 'vite';
import {
	buildUtilsTypeScriptPaths,
	isBarePackageSpecifier,
	isInsideUtilsJs,
	resolveUtilsFromRoot,
	SHARED_UTILS_DEDUPE
} from '../../scripts/vite-utils-resolve.mjs';
import svelteConfig from '../../svelte.config.js';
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

test('buildUtilsTypeScriptPaths keeps TypeScript on root node_modules when utils/node_modules has a duplicate ambient package', (t) => {
	const tmpRoot = mkdtempSync(path.join(tmpdir(), 'pepo-ts-utils-dedupe-'));
	t.after(() => {
		assert.equal(path.dirname(path.resolve(tmpRoot)), path.resolve(tmpdir()));
		rmSync(tmpRoot, { recursive: true, force: true });
	});

	const writeFile = (relPath, content) => {
		const fullPath = path.join(tmpRoot, relPath);
		mkdirSync(path.dirname(fullPath), { recursive: true });
		writeFileSync(fullPath, content, 'utf8');
	};

	const pkgJson = (version) =>
		JSON.stringify({
			name: 'fake-svelte',
			version,
			types: './types/index.d.ts',
			exports: {
				'.': { types: './types/index.d.ts' },
				'./reactivity': { types: './types/index.d.ts' }
			}
		});
	const ambientTypes = `
declare module 'fake-svelte' {
	const SnippetReturn: unique symbol;
	export interface Snippet<P extends unknown[] = []> {
		(this: void, ...args: P): { brand: 'snippet' } & typeof SnippetReturn;
	}
}
declare module 'fake-svelte/reactivity' {
	export class ReactiveBox {
		value: number;
	}
}
`;

	writeFile('package.json', JSON.stringify({ name: 'fixture-root', type: 'module' }));
	writeFile('node_modules/fake-svelte/package.json', pkgJson('5.59.2'));
	writeFile('node_modules/fake-svelte/types/index.d.ts', ambientTypes);
	writeFile('utils/package.json', JSON.stringify({ name: 'fixture-utils', type: 'module' }));
	writeFile('utils/node_modules/fake-svelte/package.json', pkgJson('5.59.1'));
	writeFile('utils/node_modules/fake-svelte/types/index.d.ts', ambientTypes);
	writeFile(
		'utils/js/helper.ts',
		`/// <reference types="fake-svelte" />\nimport type { Snippet } from 'fake-svelte';\nimport { ReactiveBox } from 'fake-svelte/reactivity';\nexport type HelperSnippet = Snippet<[string]>;\nexport const box = new ReactiveBox();\n`
	);
	writeFile(
		'src/consumer.ts',
		`import type { Snippet } from 'fake-svelte';\nimport { box } from '../utils/js/helper.ts';\nexport const count = box.value;\ndeclare const localSnippet: (arg: string) => ReturnType<import('fake-svelte').Snippet>;\nexport const bound: { render: Snippet<[string]> } = { render: localSnippet };\n`
	);

	const runTypecheck = (paths, typeRoots) => {
		const options = {
			strict: true,
			noEmit: true,
			skipLibCheck: true,
			target: ts.ScriptTarget.ESNext,
			module: ts.ModuleKind.ESNext,
			moduleResolution: ts.ModuleResolutionKind.Bundler,
			allowImportingTsExtensions: true,
			pathsBasePath: tmpRoot,
			paths,
			...(typeRoots ? { typeRoots } : {})
		};
		const entry = path.join(tmpRoot, 'src/consumer.ts');
		const program = ts.createProgram([entry], options);
		const diagnostics = ts.getPreEmitDiagnostics(program);
		const sourceFiles = program.getSourceFiles().map((sf) => sf.fileName.replaceAll('\\', '/'));
		return { diagnostics, sourceFiles };
	};

	// Without root-anchored paths/typeRoots, utils/js resolves fake-svelte from utils/node_modules and splits SnippetReturn.
	const unguarded = runTypecheck({}, undefined);
	assert.ok(
		unguarded.sourceFiles.some((file) => file.includes('/utils/node_modules/fake-svelte/')),
		'Expected unguarded TypeScript run to load utils/node_modules/fake-svelte'
	);
	assert.ok(
		unguarded.diagnostics.length > 0,
		'Expected duplicate ambient SnippetReturn unique symbol to fail typechecking'
	);

	// With buildUtilsTypeScriptPaths + root typeRoots, TypeScript resolves only root node_modules/fake-svelte with zero diagnostics.
	const guardedPaths = buildUtilsTypeScriptPaths(tmpRoot, ['fake-svelte'], './node_modules');
	const guarded = runTypecheck(guardedPaths, [
		path.join(tmpRoot, 'node_modules/@types'),
		path.join(tmpRoot, 'node_modules')
	]);
	assert.equal(
		guarded.sourceFiles.some((file) => file.includes('/utils/node_modules/')),
		false,
		`Expected no files from utils/node_modules, got: ${guarded.sourceFiles.join(', ')}`
	);
	assert.deepEqual(
		guarded.diagnostics.map((d) => ts.flattenDiagnosticMessageText(d.messageText, '\n')),
		[]
	);
});

test('svelte.config.js wires kit.typescript.config to anchor shared utils packages to root node_modules', () => {
	const configure = svelteConfig.kit?.typescript?.config;
	assert.equal(typeof configure, 'function');

	const tsconfig = configure({
		compilerOptions: {
			paths: {
				$lib: ['../src/lib'],
				'$lib/*': ['../src/lib/*']
			}
		}
	});
	const paths = tsconfig.compilerOptions.paths;
	assert.deepEqual(tsconfig.compilerOptions.typeRoots, [
		'../node_modules/@types',
		'../node_modules'
	]);
	assert.deepEqual(paths.$lib, ['../src/lib']);
	assert.deepEqual(paths['$lib/*'], ['../src/lib/*']);
	assert.ok(paths.svelte?.[0]?.startsWith('../node_modules/svelte/'));
	assert.ok(paths['svelte/reactivity']?.[0]?.startsWith('../node_modules/svelte/'));
	assert.ok(paths['svelte/elements']?.[0]?.startsWith('../node_modules/svelte/'));
	assert.ok(paths['svelte-sonner']?.[0]?.startsWith('../node_modules/svelte-sonner/'));
	assert.ok(paths['@lucide/svelte/icons/*']?.[0]?.startsWith('../node_modules/@lucide/svelte/'));
	assert.ok(paths['@tauri-apps/api/*']?.[0]?.startsWith('../node_modules/@tauri-apps/api/'));
	for (const pkg of SHARED_UTILS_DEDUPE) {
		assert.ok(
			paths[pkg]?.[0]?.startsWith(`../node_modules/${pkg}/`),
			`Expected tsconfig paths to anchor ${pkg} to ../node_modules/${pkg}/`
		);
	}
});
