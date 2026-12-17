import { existsSync, readFileSync, realpathSync } from 'node:fs';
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
	if (source.startsWith('$') || source.startsWith('#')) return false;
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
 * @param {unknown} entry
 * @returns {string | null}
 */
function extractTypesTarget(entry) {
	if (typeof entry === 'string') {
		return /\.(?:d\.[cm]?ts|[cm]?ts)$/.test(entry) ? entry : null;
	}
	if (!entry || typeof entry !== 'object') return null;
	const record = /** @type {Record<string, unknown>} */ (entry);
	if ('types' in record) {
		const target = extractTypesTarget(record.types);
		if (target) return target;
	}
	if ('default' in record) {
		const target = extractTypesTarget(record.default);
		if (target) return target;
	}
	return null;
}

/**
 * Build TypeScript `compilerOptions.paths` entries anchored to Pepo's root `node_modules`
 * so `tsc` and `svelte-check` never resolve duplicate type declarations from a local
 * `utils/node_modules` directory when checking `$utils/*` imports.
 *
 * @param {string} rootDir
 * @param {readonly string[]} [packages]
 * @param {string} [relativePrefix]
 * @returns {Record<string, string[]>}
 */
export function buildUtilsTypeScriptPaths(
	rootDir,
	packages = SHARED_UTILS_DEDUPE,
	relativePrefix = './node_modules'
) {
	const prefix = relativePrefix.replace(/\/+$/, '');
	/** @type {Record<string, string[]>} */
	const paths = {};

	for (const pkg of packages) {
		const pkgJsonPath = path.join(rootDir, 'node_modules', pkg, 'package.json');
		if (!existsSync(pkgJsonPath)) continue;

		const pkgJson = JSON.parse(readFileSync(pkgJsonPath, 'utf8'));
		const pkgPrefix = `${prefix}/${pkg}`;
		const toPath = (/** @type {string} */ target) => `${pkgPrefix}/${target.replace(/^\.\//, '')}`;

		if (pkgJson.exports && typeof pkgJson.exports === 'object' && !Array.isArray(pkgJson.exports)) {
			for (const [subpath, target] of Object.entries(pkgJson.exports)) {
				if (subpath === './package.json') continue;
				const typesTarget = extractTypesTarget(target);
				if (!typesTarget) continue;
				if (subpath === '.') {
					paths[pkg] = [toPath(typesTarget)];
				} else if (subpath.startsWith('./')) {
					paths[`${pkg}/${subpath.slice(2)}`] = [toPath(typesTarget)];
				}
			}
		} else {
			const rootExportTarget = extractTypesTarget(pkgJson.exports);
			if (rootExportTarget) {
				paths[pkg] = [toPath(rootExportTarget)];
			}
		}

		if (!paths[pkg]) {
			const fallback =
				typeof pkgJson.types === 'string'
					? pkgJson.types
					: typeof pkgJson.typings === 'string'
						? pkgJson.typings
						: null;
			if (fallback) {
				paths[pkg] = [toPath(fallback)];
			}
		}
	}

	return paths;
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
	const roots = new Map([[utilsJsDir, path.resolve(rootDir)]]);
	const realRoot = existsSync(rootDir) ? realpathSync.native(rootDir) : null;
	if (realRoot && existsSync(utilsJsDir)) roots.set(realpathSync.native(utilsJsDir), realRoot);

	return {
		name: 'pepo-resolve-utils-from-root',
		enforce: 'pre',
		config({ root }) {
			// Keep the importer's path spelling, including Windows short paths, for the package lookup.
			if (root && realRoot && existsSync(root) && realpathSync.native(root) === realRoot) {
				roots.set(path.resolve(root, 'utils', 'js'), path.resolve(root));
			}
		},
		async resolveId(source, importer, options) {
			if (!importer || !isBarePackageSpecifier(source)) return null;
			for (const [dir, root] of roots) {
				if (isInsideUtilsJs(importer, dir)) {
					return this.resolve(source, path.join(root, 'package.json'), {
						...options,
						skipSelf: true
					});
				}
			}
			return null;
		}
	};
}
