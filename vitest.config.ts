import { svelte, vitePreprocess } from '@sveltejs/vite-plugin-svelte';
import { fileURLToPath } from 'node:url';
import { defineConfig } from 'vitest/config';
import { resolveUtilsFromRoot, SHARED_UTILS_DEDUPE } from './scripts/vite-utils-resolve.mjs';

const rootDir = fileURLToPath(new URL('.', import.meta.url));

export default defineConfig({
	plugins: [
		svelte({ configFile: false, preprocess: vitePreprocess() }),
		resolveUtilsFromRoot(rootDir),
		{
			name: 'mock-sveltekit-navigation',
			resolveId(id) {
				if (id === '$app/state' || id === '$app/paths' || id === '$app/navigation') return id;
			}
		}
	],
	resolve: {
		alias: {
			$utils: fileURLToPath(new URL('./utils/js', import.meta.url)),
			'$app/env/public': fileURLToPath(
				new URL('./utils/configs/env-static-public-stub.ts', import.meta.url)
			)
		},
		dedupe: SHARED_UTILS_DEDUPE,
		conditions: ['browser']
	},
	test: {
		environment: 'jsdom',
		globals: false,
		setupFiles: ['./tests/support/unit/setup.ts'],
		include: ['tests/unit/**/*.test.ts'],
		exclude: [
			'**/node_modules/**',
			'**/dist/**',
			'**/build/**',
			'**/.svelte-kit/**',
			'**/target/**'
		],
		retry: 0,
		clearMocks: true,
		restoreMocks: true,
		unstubGlobals: true,
		unstubEnvs: true,
		reporters: ['default', 'json'],
		outputFile: { json: 'target/test-results/vitest.json' }
	}
});
