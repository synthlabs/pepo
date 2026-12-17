import path from 'node:path';

export const SHARED_UTILS_DEDUPE = [
	'svelte',
	'svelte-sonner',
	'clsx',
	'tailwind-merge',
	'@lucide/svelte',
	'@tauri-apps/api',
	'@tauri-apps/plugin-log',
	'@tauri-apps/plugin-opener',
	'@tauri-apps/plugin-process',
	'@tauri-apps/plugin-updater'
];

/**
 * @param {string} value
 */
function normalizeForCompare(value) {
	const resolved = path.resolve(value);
	return process.platform === 'win32' ? resolved.toLowerCase() : resolved;
}

/**
 * @param {string} source
 */
export function isBarePackageSpecifier(source) {
	if (!source) return false;
	if (source.startsWith('.') || source.startsWith('/') || source.startsWith('\0')) return false;
	if (source.startsWith('$')) return false;
	if (path.isAbsolute(source)) return false;
	if (source.includes(':')) return false;
	return true;
}

/**
 * @param {string} importer
 * @param {string} utilsJsDir
 */
export function isInsideUtilsJs(importer, utilsJsDir) {
	const cleanImporter = importer.split(/[?#]/, 1)[0];
	if (!cleanImporter || cleanImporter.startsWith('\0')) return false;
	const rel = path.relative(normalizeForCompare(utilsJsDir), normalizeForCompare(cleanImporter));
	return rel !== '' && !rel.startsWith('..') && !path.isAbsolute(rel);
}

/**
 * Redirect bare npm imports from `utils/js/**` to resolve from Pepo's root `node_modules`
 * instead of a nested `utils/node_modules`, preventing duplicate stateful singletons
 * (such as `svelte-sonner`'s `toastState`) in local builds.
 *
 * @param {string} rootDir
 * @returns {import('vite').Plugin}
 */
export function resolveUtilsFromRoot(rootDir) {
	const utilsJsDir = path.resolve(rootDir, 'utils', 'js');
	const rootAnchor = path.join(path.resolve(rootDir), 'package.json');

	return {
		name: 'pepo-resolve-utils-from-root',
		enforce: 'pre',
		async resolveId(source, importer, options) {
			if (!importer || !isBarePackageSpecifier(source)) return null;
			if (!isInsideUtilsJs(importer, utilsJsDir)) return null;
			return this.resolve(source, rootAnchor, { ...options, skipSelf: true });
		}
	};
}
