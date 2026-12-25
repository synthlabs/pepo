import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';
import { ESLint } from 'eslint';
import { parse } from 'yaml';
import { collectArtifacts } from '../../scripts/ci-artifacts.mjs';

const root = fileURLToPath(new URL('../../', import.meta.url));
const workflow = (name) => parse(readFileSync(path.join(root, '.github/workflows', name), 'utf8'));
const validation = workflow('validation.yml');

function evaluate(expression, context) {
	const source = expression
		.trim()
		.replace(/^\$\{\{\s*|\s*\}\}$/g, '')
		.replace(/\.([a-zA-Z_][\w-]*)/g, (_, key) => `[${JSON.stringify(key)}]`);
	return vm.runInNewContext(source, context, { timeout: 100 });
}

function fixture(t) {
	const directory = mkdtempSync(path.join(tmpdir(), 'pepo-ci-test-'));
	t.after(() => {
		assert.equal(path.dirname(path.resolve(directory)), path.resolve(tmpdir()));
		rmSync(directory, { recursive: true, force: true });
	});
	return directory;
}

const makeVersion = spawnSync('make', ['--version'], { encoding: 'utf8' });
const makeOptions = {
	skip: /GNU Make/.test(makeVersion.stdout ?? '') ? false : 'GNU Make is not available'
};
const ciSteps = [
	['-v', 'ci-pnpm', 'install', '--frozen-lockfile'],
	['-v', 'ci-pnpm', 'verify'],
	['-v', 'ci-pnpm', 'tauri', 'build', '--no-bundle', '--', '--locked']
];
const formatSteps = [
	['-v', 'ci-pnpm', 'run', 'format'],
	['-v', 'ci-cargo', 'fmt', '--all']
];

function runLocalMakeTarget(t, target, args = [], failStep = 0) {
	const directory = path.join(fixture(t), 'project (ci)');
	mkdirSync(path.join(directory, 'utils/packaging/tauri'), { recursive: true });
	writeFileSync(path.join(directory, 'Makefile'), readFileSync(path.join(root, 'Makefile')));
	writeFileSync(path.join(directory, 'utils/packaging/tauri/tauri.mk'), '');
	writeFileSync(
		path.join(directory, 'record.mjs'),
		`
import { appendFileSync, readFileSync } from 'node:fs';
appendFileSync('steps.jsonl', JSON.stringify(process.argv.slice(2)) + '\\n');
const count = readFileSync('steps.jsonl', 'utf8').trim().split('\\n').length;
process.exitCode = count === Number(process.env.CI_FAIL_STEP) ? 23 : 0;
`
	);
	const result = spawnSync(
		'make',
		[
			'--no-print-directory',
			...args,
			target,
			`TOKE="${process.execPath.replaceAll('\\', '/')}" record.mjs`,
			'PNPM=ci-pnpm',
			'CARGO=ci-cargo'
		],
		{
			cwd: directory,
			encoding: 'utf8',
			timeout: 30000,
			env: { ...process.env, MAKEFLAGS: '', MFLAGS: '', CI_FAIL_STEP: String(failStep) }
		}
	);
	const logPath = path.join(directory, 'steps.jsonl');
	const steps = existsSync(logPath)
		? readFileSync(logPath, 'utf8')
				.trim()
				.split('\n')
				.map((line) => JSON.parse(line))
		: [];
	assert.ifError(result.error);
	return { result, steps };
}

for (const args of [[], ['-j4']]) {
	test(`make ci runs the README sequence with args ${JSON.stringify(args)}`, makeOptions, (t) => {
		const { result, steps } = runLocalMakeTarget(t, 'ci', args);
		assert.equal(result.status, 0, result.stdout + result.stderr);
		assert.deepEqual(steps, ciSteps);
	});
}

for (let index = 0; index < ciSteps.length; index++) {
	test(`make ci stops when step ${index + 1} fails`, makeOptions, (t) => {
		const { result, steps } = runLocalMakeTarget(t, 'ci', ['-j4'], index + 1);
		assert.notEqual(result.status, 0, result.stdout + result.stderr);
		assert.deepEqual(steps, ciSteps.slice(0, index + 1));
	});
}

test('make format runs frontend formatting and cargo fmt --all', makeOptions, (t) => {
	const { result, steps } = runLocalMakeTarget(t, 'format');
	assert.equal(result.status, 0, result.stdout + result.stderr);
	assert.deepEqual(steps, formatSteps);
});

const eslint = new ESLint({ cwd: root, overrideConfigFile: path.join(root, 'eslint.config.js') });

test('ESLint includes app source, shared frontend utilities, scripts, and root configs', async () => {
	for (const file of [
		'src/lib/ci-scope.ts',
		'src/lib/ci-scope.js',
		'src/lib/ci-scope.svelte',
		'src/lib/ci-scope.svelte.ts',
		'src/lib/ci-scope.svelte.js',
		'utils/js/ci-scope.ts',
		'tests/unit/ci-scope.ts',
		'scripts/ci-scope.mjs',
		'eslint.config.js',
		'vite.config.js',
		'vitest.config.ts'
	]) {
		assert.equal(await eslint.isPathIgnored(file), false, file);
	}
});

test('ESLint excludes skill directories, dependencies, generated output, and other files', async () => {
	for (const file of [
		'.github/skills/ci-scope.mjs',
		'.claude/skills/ci-scope.js',
		'.agents/skills/ci-scope.ts',
		'.codex/skills/ci-scope.js',
		'.impeccable/ci-scope.js',
		'src/.agents/skills/ci-scope.ts',
		'scripts/.claude/skills/ci-scope.js',
		'utils/.github/skills/ci-scope.js',
		'utils/js/.claude/skills/ci-scope.js',
		'utils/js/node_modules/ci-scope/index.js',
		'utils/js/translate/node_modules/ci-scope/index.js',
		'utils/scripts/ci-scope.mjs',
		'src/lib/config/config.ts',
		'src-tauri/target/ci-scope.js',
		'src-tauri/gen/schemas/ci-scope.js',
		'target/ci-scope.js',
		'build/ci-scope.js',
		'docs/ci-scope.js',
		'ci-scope.js'
	]) {
		assert.equal(await eslint.isPathIgnored(file), true, file);
	}
});

test('ESLint still reports app and tooling errors and parses Svelte TypeScript', async () => {
	for (const file of [
		'src/lib/ci-scope.ts',
		'utils/js/ci-scope.ts',
		'scripts/ci-scope.mjs',
		'vite.config.js'
	]) {
		const [result] = await eslint.lintText('const unused = 1;', { filePath: file });
		assert.ok(
			result.messages.some((message) => message.ruleId === '@typescript-eslint/no-unused-vars'),
			file
		);
	}
	const filePath = 'src/lib/ci-scope.svelte';
	const config = await eslint.calculateConfigForFile(filePath);
	assert.match(config.languageOptions.parser.meta.name, /svelte/);
	assert.deepEqual(config.rules['svelte/valid-compile'], [2, { ignoreWarnings: true }]);
	const [result] = await eslint.lintText(
		'<script lang="ts">const value: number = 1;</script><p>{value}</p>',
		{ filePath }
	);
	assert.equal(result.errorCount, 0, JSON.stringify(result.messages));
});

test('pull requests share validation without packaging or secrets', () => {
	const pullRequest = workflow('test.yml');
	const caller = pullRequest.jobs['pr-validation'];
	assert.deepEqual(Object.keys(pullRequest.on), ['pull_request']);
	assert.equal(pullRequest.permissions.contents, 'read');
	assert.equal(caller.uses, './.github/workflows/validation.yml');
	assert.equal(caller.secrets, undefined);
	assert.equal(caller.with, undefined);
	for (const input of ['packages', 'publish', 'aur-access', 'apple-sign']) {
		assert.equal(validation.on.workflow_call.inputs[input].default, false);
	}
});

test('branch builds validate packages without requesting publication', () => {
	const branch = workflow('test-on-push.yml');
	assert.deepEqual(branch.on.push['branches-ignore'], ['main']);
	assert.equal(branch.permissions.contents, 'read');
	assert.equal(branch.jobs.validation.uses, './.github/workflows/validation.yml');
	assert.deepEqual(branch.jobs.validation.with, { packages: true });
	assert.equal(
		branch.jobs.validation.secrets.TAURI_PEPO_SIGNING_KEY,
		'${{ secrets.TAURI_PEPO_SIGNING_KEY }}'
	);
	const main = workflow('publish-release.yml');
	assert.deepEqual(main.on.push.branches, ['main']);
	assert.equal(main.jobs.validation.uses, './.github/workflows/validation.yml');
	assert.equal(main.jobs.validation.with.publish, true);
});

test('live AUR access and publication remain disabled until credentials are configured', () => {
	for (const name of ['test-on-push.yml', 'publish-release.yml']) {
		const caller = workflow(name).jobs.validation;
		const aurAccess =
			caller.with['aur-access'] ?? validation.on.workflow_call.inputs['aur-access'].default;
		assert.equal(aurAccess, false);
		assert.equal(caller.secrets.AUR_SSH_PRIVATE_KEY, undefined);
		assert.equal(
			evaluate(validation.jobs.aur.if, {
				inputs: { ...caller.with, 'aur-access': aurAccess },
				github: { event_name: 'push' }
			}),
			false
		);
	}
});

test('publication requires the input, push event, and main ref together', () => {
	const buildAction = validation.jobs.build.steps.find((step) =>
		step.uses?.startsWith('tauri-apps/')
	);
	const publicationSteps = [
		validation.jobs.arch.steps.find((step) => step.name === 'Upload Arch package to release'),
		validation.jobs.aur.steps.find((step) => step.name === 'Publish pepo-bin')
	];
	for (const publish of [false, true]) {
		for (const eventName of ['push', 'pull_request', 'workflow_dispatch']) {
			for (const ref of ['refs/heads/main', 'refs/heads/fix/ci', 'refs/pull/42/merge']) {
				const permitted = publish && eventName === 'push' && ref === 'refs/heads/main';
				const enabled = evaluate(validation.env.PUBLISH_RELEASE, {
					inputs: { publish },
					github: { event_name: eventName, ref }
				});
				assert.equal(enabled, permitted);
				const context = {
					env: { PUBLISH_RELEASE: String(enabled) },
					steps: { metadata: { outputs: { 'release-tag': 'app-1.0.0-test' } } }
				};
				assert.equal(
					evaluate(buildAction.with.tagName, context),
					permitted ? 'app-1.0.0-test' : ''
				);
				assert.equal(buildAction.with.includeUpdaterJson, undefined);
				assert.equal(evaluate(buildAction.with.uploadUpdaterJson, context), permitted);
				for (const step of publicationSteps) assert.equal(evaluate(step.if, context), permitted);
			}
		}
	}
});

test('macOS Apple signing and notarization are gated to push releases with keychain cleanup', () => {
	const appleSecrets = [
		'APPLE_CERTIFICATE',
		'APPLE_CERTIFICATE_PASSWORD',
		'APPLE_SIGNING_IDENTITY',
		'APPLE_ID',
		'APPLE_PASSWORD',
		'APPLE_TEAM_ID'
	];
	const pullRequest = workflow('test.yml').jobs['pr-validation'];
	const branch = workflow('test-on-push.yml').jobs.validation;
	const main = workflow('publish-release.yml').jobs.validation;

	assert.equal(pullRequest.with?.['apple-sign'], undefined);
	assert.equal(branch.with?.['apple-sign'], undefined);
	assert.equal(main.with['apple-sign'], true);
	for (const secret of appleSecrets) {
		assert.equal(pullRequest.secrets?.[secret], undefined);
		assert.equal(branch.secrets?.[secret], undefined);
		assert.equal(main.secrets[secret], `\${{ secrets.${secret} }}`);
		assert.equal(validation.on.workflow_call.secrets[secret].required, false);
	}

	for (const appleSign of [false, true]) {
		for (const eventName of ['push', 'pull_request', 'workflow_dispatch']) {
			assert.equal(
				evaluate(validation.env.APPLE_SIGN_ENABLED, {
					inputs: { 'apple-sign': appleSign },
					github: { event_name: eventName }
				}),
				appleSign && eventName === 'push'
			);
		}
	}

	const steps = validation.jobs.build.steps;
	const setupStep = steps.find((step) => step.name === 'Configure macOS signing keychain');
	const buildStep = steps.find((step) => step.uses?.startsWith('tauri-apps/'));
	const cleanupStep = steps.find((step) => step.name === 'Clean up macOS signing keychain');
	assert.ok(setupStep);
	assert.ok(buildStep);
	assert.ok(cleanupStep);
	assert.match(setupStep.if, /runner\.os == 'macOS'/);
	assert.match(setupStep.if, /env\.APPLE_SIGN_ENABLED == 'true'/);
	assert.match(setupStep.run, /utils\/packaging\/tauri\/macos\/setup-keychain\.sh/);
	assert.match(buildStep.with.tauriScript, /utils\/packaging\/tauri\/macos\/tauri-build\.sh/);
	assert.match(buildStep.env.TAURI_MACOS_NOTARIZE_DMG, /APPLE_SIGN_ENABLED/);
	assert.match(cleanupStep.if, /always\(\)/);
	assert.match(cleanupStep.run, /utils\/packaging\/tauri\/macos\/cleanup-keychain\.sh/);

	const tauriConfig = JSON.parse(
		readFileSync(path.join(root, 'src-tauri/tauri.conf.json'), 'utf8')
	);
	assert.equal(tauriConfig.bundle.macOS.hardenedRuntime, true);
	assert.equal(tauriConfig.bundle.macOS.signingIdentity, undefined);
});

test('native tests and packages cover all platforms without fail-fast', () => {
	assert.deepEqual(
		new Set(validation.jobs.verify.strategy.matrix.platform),
		new Set(['ubuntu-24.04', 'windows-latest', 'macos-latest'])
	);
	assert.equal(validation.jobs.verify.strategy['fail-fast'], false);
	assert.equal(validation.jobs.build.strategy['fail-fast'], false);
	assert.ok(validation.jobs.verify.steps.some((step) => step.run === 'pnpm test:unit'));
	assert.ok(validation.jobs.verify.steps.some((step) => step.run === 'pnpm test:rust'));
	const builds = validation.jobs.build.strategy.matrix.include;
	assert.equal(builds.length, 3);
	assert.ok(builds.every((build) => build.args.endsWith('-- --locked')));
	assert.match(
		builds.find((build) => build.platform === 'macos-latest').args,
		/--target universal-apple-darwin/
	);
});

test('release version matches package metadata and the committed Cargo lock', () => {
	const appVersion = JSON.parse(readFileSync(path.join(root, 'package.json'), 'utf8')).version;
	const configVersion = JSON.parse(
		readFileSync(path.join(root, 'src-tauri/tauri.conf.json'), 'utf8')
	).version;
	const manifest = readFileSync(path.join(root, 'src-tauri/Cargo.toml'), 'utf8')
		.split('[package]')[1]
		.split(/\r?\n\[/)[0];
	const manifestVersion = manifest.match(/^version = "([^"]+)"/m)?.[1];
	const lockVersion = readFileSync(path.join(root, 'Cargo.lock'), 'utf8').match(
		/\[\[package\]\]\s+name = "pepo"\s+version = "([^"]+)"/
	)?.[1];
	assert.equal(configVersion, appVersion);
	assert.equal(manifestVersion, appVersion);
	assert.equal(lockVersion, appVersion);
});

test('release metadata keeps the asset tag, filename, and body link consistent', (t) => {
	const directory = fixture(t);
	const repo = path.join(directory, 'repo');
	mkdirSync(path.join(repo, 'src-tauri'), { recursive: true });
	writeFileSync(
		path.join(repo, 'src-tauri/tauri.conf.json'),
		readFileSync(path.join(root, 'src-tauri/tauri.conf.json'))
	);
	writeFileSync(path.join(repo, 'SUMRY.md'), readFileSync(path.join(root, 'SUMRY.md')));

	const gitEnv = {
		...process.env,
		GIT_CONFIG_GLOBAL: path.join(directory, 'gitconfig'),
		GIT_CONFIG_NOSYSTEM: '1'
	};
	const runGit = (args) => {
		const res = spawnSync('git', args, { cwd: repo, encoding: 'utf8', env: gitEnv });
		assert.equal(res.status, 0, res.stderr);
		return res.stdout.trim();
	};
	runGit(['init']);
	runGit(['add', 'src-tauri/tauri.conf.json', 'SUMRY.md']);
	runGit([
		'-c',
		'user.name=Test',
		'-c',
		'user.email=test@example.com',
		'commit',
		'--no-gpg-sign',
		'-m',
		'init'
	]);
	const expectedSha = runGit(['rev-parse', '--short', 'HEAD']);

	const output = path.join(directory, 'outputs');
	const result = spawnSync(process.execPath, [path.join(root, 'scripts/ci-metadata.mjs')], {
		cwd: repo,
		encoding: 'utf8',
		env: { ...gitEnv, GITHUB_OUTPUT: output, GITHUB_RUN_NUMBER: '123' }
	});
	assert.equal(result.status, 0, result.stderr);
	const metadata = readFileSync(output, 'utf8');
	const version = JSON.parse(readFileSync(path.join(root, 'package.json'), 'utf8')).version;
	const tag = metadata.match(/^release-tag=(.+)$/m)?.[1];
	assert.equal(tag, `app-${version}-${expectedSha}`);
	assert.ok(metadata.includes(`filename=pepo-${version}-123-x86_64.pkg.tar.zst\n`));
	assert.ok(metadata.includes(`https://github.com/synthlabs/pepo/releases/tag/${tag}\n`));
});

for (const [platform, names] of Object.entries({
	Linux: ['sample.deb', 'sample.rpm', 'sample.AppImage', 'sample.AppImage.sig'],
	Windows: ['sample setup.exe', 'sample setup.exe.sig'],
	macOS: ['sample.dmg', 'sample.app.tar.gz', 'sample.app.tar.gz.sig']
})) {
	test(`${platform} artifacts require packages and a matching updater signature`, (t) => {
		const directory = fixture(t);
		for (const name of names.slice(0, -1)) writeFileSync(path.join(directory, name), 'package');
		assert.throws(() => collectArtifacts(directory, platform), /Missing paired updater/);
		writeFileSync(path.join(directory, names.at(-1)), 'signature');
		assert.equal(collectArtifacts(directory, platform).length, names.length);
	});
}

test('partial Linux bundles and unrelated signatures fail validation', (t) => {
	const directory = fixture(t);
	writeFileSync(path.join(directory, 'sample.deb'), 'package');
	writeFileSync(path.join(directory, 'other.sig'), 'signature');
	assert.throws(() => collectArtifacts(directory, 'Linux'), /Missing .rpm package/);
});
