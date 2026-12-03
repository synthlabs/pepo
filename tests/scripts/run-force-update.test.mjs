import assert from 'node:assert/strict';
import test from 'node:test';
import {
	FORCE_UPDATE_FLAG,
	parseCliArgs,
	resolveBuildCommand,
	resolveLaunchBinary
} from '../../scripts/run-force-update.mjs';

test('resolveBuildCommand selects the expected release build args per platform', () => {
	assert.deepEqual(resolveBuildCommand('darwin', 'pnpm'), {
		command: 'pnpm',
		args: ['tauri', 'build', '--bundles', 'app']
	});
	assert.deepEqual(resolveBuildCommand('win32', 'pnpm'), {
		command: 'pnpm',
		args: ['tauri', 'build', '--no-bundle']
	});
	assert.deepEqual(resolveBuildCommand('linux', 'pnpm'), {
		command: 'pnpm',
		args: ['tauri', 'build', '--bundles', 'appimage']
	});
	assert.throws(() => resolveBuildCommand('freebsd', 'pnpm'), /Unsupported platform/);
});

test('resolveLaunchBinary locates built binaries across darwin, win32, and linux', () => {
	assert.equal(
		resolveLaunchBinary('darwin', '/repo/target'),
		'/repo/target/release/bundle/macos/Pepo.app/Contents/MacOS/pepo'
	);
	assert.equal(
		resolveLaunchBinary('win32', 'C:\\repo\\target'),
		'C:\\repo\\target\\release\\pepo.exe'
	);

	const linuxAppImage = resolveLaunchBinary('linux', '/repo/target', {
		existsSync: (p) => p === '/repo/target/release/bundle/appimage',
		readdirSync: () => ['pepo_0.2.33_amd64.AppImage', 'pepo_0.2.34_amd64.AppImage', 'notes.txt'],
		statSync: (p) => ({
			mtimeMs: p.includes('0.2.34') ? 200 : 100
		})
	});
	assert.equal(linuxAppImage, '/repo/target/release/bundle/appimage/pepo_0.2.34_amd64.AppImage');

	const linuxFallback = resolveLaunchBinary('linux', '/repo/target', {
		existsSync: () => false,
		readdirSync: () => [],
		statSync: () => ({ mtimeMs: 0 })
	});
	assert.equal(linuxFallback, '/repo/target/release/pepo');
});

test('parseCliArgs handles --pnpm, --no-build, and forwarded args', () => {
	assert.deepEqual(parseCliArgs([]), {
		pnpmCommand: 'pnpm',
		skipBuild: false,
		extraArgs: []
	});
	assert.deepEqual(parseCliArgs(['--pnpm', '/custom/pnpm', '--no-build', '--', '--verbose']), {
		pnpmCommand: '/custom/pnpm',
		skipBuild: true,
		extraArgs: ['--verbose']
	});
	assert.equal(FORCE_UPDATE_FLAG, '--force-update');
});
