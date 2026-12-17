import adapter from '@sveltejs/adapter-static';
import { vitePreprocess } from '@sveltejs/vite-plugin-svelte';
import { existsSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { defineConfig, searchForWorkspaceRoot } from 'vite';
import { sveltekit } from '@sveltejs/kit/vite';
import tailwindcss from '@tailwindcss/vite';
import { resolveUtilsFromRoot, SHARED_UTILS_DEDUPE } from './scripts/vite-utils-resolve.mjs';

const rootDir = fileURLToPath(new URL('.', import.meta.url));
const host = process.env.TAURI_DEV_HOST;

const internalEnabled =
	process.env.ENABLE_INTERNAL === '1' && existsSync('./internal/frontend/index.ts');
const internalDirectory = fileURLToPath(
	new URL(internalEnabled ? './internal/frontend' : './src/lib/internal', import.meta.url)
);
const utilsDirectory = fileURLToPath(new URL('./utils/js', import.meta.url));

// https://vitejs.dev/config/
export default defineConfig(async () => ({
	plugins: [
		sveltekit({
			preprocess: vitePreprocess(),
			version: { pollInterval: 0 },
			adapter: adapter({
				pages: 'build',
				assets: 'build',
				fallback: 'index.html',
				precompress: false,
				strict: true
			})
		}),
		tailwindcss(),
		resolveUtilsFromRoot(rootDir)
	],
	resolve: {
		alias: { $utils: utilsDirectory, $internal: internalDirectory },
		dedupe: SHARED_UTILS_DEDUPE
	},

	// Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
	//
	// 1. prevent vite from obscuring rust errors
	clearScreen: false,
	// 2. tauri expects a fixed port, fail if that port is not available
	server: {
		port: 1420,
		strictPort: true,
		host: host || false,
		hmr: host
			? {
					protocol: 'ws',
					host,
					port: 1421
				}
			: undefined,
		watch: {
			// 3. tell vite to ignore watching non-frontend trees (Rust targets, local tooling, caches)
			ignored: [
				'**/src-tauri/**',
				'**/target/**',
				'**/bin/**',
				'**/.pnpm-store/**',
				'**/build/**',
				'**/archive/**',
				'**/internal/rust/**',
				'**/utils/rust/**',
				'**/utils/go/**',
				'**/utils/packaging/**',
				'**/utils/.tmp/**',
				'**/.venv/**'
			]
		},
		fs: {
			allow: [
				// search up for workspace root
				searchForWorkspaceRoot(process.cwd())
			]
		}
	}
}));
