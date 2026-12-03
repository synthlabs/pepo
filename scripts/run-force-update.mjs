import { execFileSync, spawn } from 'node:child_process';
import { existsSync, readdirSync, statSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

export const FORCE_UPDATE_FLAG = '--force-update';

const ROOT = fileURLToPath(new URL('..', import.meta.url));

export function resolveBuildCommand(platform = process.platform, pnpmCommand = 'pnpm') {
	switch (platform) {
		case 'darwin':
			return { command: pnpmCommand, args: ['tauri', 'build', '--bundles', 'app'] };
		case 'win32':
			return { command: pnpmCommand, args: ['tauri', 'build', '--no-bundle'] };
		case 'linux':
			return { command: pnpmCommand, args: ['tauri', 'build', '--bundles', 'appimage'] };
		default:
			throw new Error(`Unsupported platform for run-force-update: ${platform}`);
	}
}

export function resolveLaunchBinary(
	platform,
	targetDir,
	fsApi = { existsSync, readdirSync, statSync }
) {
	const join = platform === 'win32' ? path.win32.join : path.posix.join;

	switch (platform) {
		case 'darwin':
			return join(targetDir, 'release', 'bundle', 'macos', 'Pepo.app', 'Contents', 'MacOS', 'pepo');
		case 'win32':
			return join(targetDir, 'release', 'pepo.exe');
		case 'linux': {
			const appImageDir = join(targetDir, 'release', 'bundle', 'appimage');
			if (fsApi.existsSync(appImageDir)) {
				const candidates = fsApi
					.readdirSync(appImageDir)
					.filter((entry) => entry.endsWith('.AppImage'))
					.map((entry) => {
						const fullPath = join(appImageDir, entry);
						return { fullPath, mtimeMs: fsApi.statSync(fullPath).mtimeMs };
					})
					.sort((a, b) => b.mtimeMs - a.mtimeMs);
				if (candidates.length > 0) {
					return candidates[0].fullPath;
				}
			}
			return join(targetDir, 'release', 'pepo');
		}
		default:
			throw new Error(`Unsupported platform for run-force-update: ${platform}`);
	}
}

export function parseCliArgs(argv) {
	let pnpmCommand = 'pnpm';
	let skipBuild = false;
	const extraArgs = [];

	for (let i = 0; i < argv.length; i++) {
		const arg = argv[i];
		if (arg === '--') {
			extraArgs.push(...argv.slice(i + 1));
			break;
		}
		if (arg === '--pnpm') {
			const next = argv[++i];
			if (!next) throw new Error('--pnpm requires a value');
			pnpmCommand = next;
			continue;
		}
		if (arg === '--no-build') {
			skipBuild = true;
			continue;
		}
		extraArgs.push(arg);
	}

	return { pnpmCommand, skipBuild, extraArgs };
}

function resolveCargoTargetDirectory(projectRoot) {
	const raw = execFileSync(
		'cargo',
		[
			'metadata',
			'--manifest-path',
			path.join(projectRoot, 'src-tauri', 'Cargo.toml'),
			'--format-version',
			'1',
			'--no-deps'
		],
		{ cwd: projectRoot, encoding: 'utf8' }
	);
	const parsed = JSON.parse(raw);
	if (typeof parsed.target_directory !== 'string' || parsed.target_directory.length === 0) {
		throw new Error('Could not resolve cargo target_directory');
	}
	return parsed.target_directory;
}

function spawnInherited(command, args, options = {}) {
	return new Promise((resolve, reject) => {
		const child = spawn(command, args, {
			stdio: 'inherit',
			...options
		});

		const forwardSignal = (signal) => {
			if (!child.killed) {
				child.kill(signal);
			}
		};
		process.on('SIGINT', forwardSignal);
		process.on('SIGTERM', forwardSignal);

		const cleanup = () => {
			process.off('SIGINT', forwardSignal);
			process.off('SIGTERM', forwardSignal);
		};

		child.on('error', (error) => {
			cleanup();
			reject(error);
		});
		child.on('exit', (code, signal) => {
			cleanup();
			if (signal) {
				resolve(128);
			} else {
				resolve(code ?? 0);
			}
		});
	});
}

async function main() {
	const { pnpmCommand, skipBuild, extraArgs } = parseCliArgs(process.argv.slice(2));
	const platform = process.platform;

	if (!skipBuild) {
		const build = resolveBuildCommand(platform, pnpmCommand);
		const buildExit = await spawnInherited(build.command, build.args, {
			cwd: ROOT,
			shell: platform === 'win32'
		});
		if (buildExit !== 0) {
			process.exit(buildExit);
		}
	}

	const targetDir = resolveCargoTargetDirectory(ROOT);
	const binaryPath = resolveLaunchBinary(platform, targetDir);
	if (!existsSync(binaryPath)) {
		throw new Error(`Built Pepo binary not found at ${binaryPath}`);
	}

	const launchArgs = [FORCE_UPDATE_FLAG, ...extraArgs];
	console.error(`[run-force-update] Launching ${binaryPath} ${launchArgs.join(' ')}`);
	const runExit = await spawnInherited(binaryPath, launchArgs, { cwd: ROOT });
	process.exit(runExit);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
	main().catch((error) => {
		console.error(error instanceof Error ? error.message : String(error));
		process.exit(1);
	});
}
