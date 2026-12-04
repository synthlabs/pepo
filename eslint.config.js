import prettier from 'eslint-config-prettier';
import js from '@eslint/js';
import { includeIgnoreFile } from '@eslint/compat';
import svelte from 'eslint-plugin-svelte';
import globals from 'globals';
import { fileURLToPath } from 'node:url';
import ts from 'typescript-eslint';
const gitignorePath = fileURLToPath(new URL('./.gitignore', import.meta.url));

export default ts.config(
	{
		ignores: [
			'**/*',
			'!src/',
			'!src/**',
			'!tests/',
			'!tests/**',
			'!scripts/',
			'!scripts/**',
			'!utils/',
			'!utils/js/',
			'!utils/js/**',
			'!*.config.{js,mjs,cjs,ts,mts,cts}',
			'**/.*/',
			'**/node_modules/'
		]
	},
	includeIgnoreFile(gitignorePath),
	{ ignores: ['src-tauri/target/**', 'src-tauri/gen/schemas/**'] },
	js.configs.recommended,
	...ts.configs.recommended,
	...svelte.configs['flat/recommended'],
	prettier,
	...svelte.configs['flat/prettier'],
	{
		languageOptions: {
			parserOptions: { tsconfigRootDir: import.meta.dirname },
			globals: {
				...globals.browser,
				...globals.node
			}
		}
	},
	{
		files: ['**/*.svelte', '**/*.svelte.ts', '**/*.svelte.js'],

		languageOptions: {
			parserOptions: {
				parser: ts.parser
			}
		},
		rules: {
			'svelte/valid-compile': ['error', { ignoreWarnings: true }]
		}
	}
);
