<script lang="ts">
	import { onMount } from 'svelte';
	import { Check, Copy, ExternalLink, LoaderCircle } from '@lucide/svelte';
	import { openUrl } from '@tauri-apps/plugin-opener';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { commands, type AuthState } from '$lib/bindings';
	import {
		copyTextToClipboard,
		getActivationUrl,
		hasUsableAuth,
		isDeviceCodePhase,
		isLoginPending
	} from '$lib/auth';
	import { setLoginHandoff } from '$lib/auth-transition';
	import { Button } from '$lib/components/ui/button';
	import * as Tooltip from '$lib/components/ui/tooltip';
	import NetworkStatus from '$lib/components/network-status.svelte';
	import Twitch from '$lib/resources/twitch.svelte';
	import { authState } from '$lib/stores/auth.svelte';
	import Logger from '$utils/log';

	type DisplayStage = 'unauthorized' | 'waitingForDeviceCode' | 'deviceCode' | 'authorized';
	type PostAuthStep = 'infinity' | 'check';
	type CopyTarget = 'code' | 'url';

	const COPIED_RESET_MS = 1800;
	const INFINITY_BEAT_MS = 850;
	const CHECK_BEAT_MS = 700;

	let postAuthActive = $state(false);
	let postAuthStep = $state<PostAuthStep>('infinity');
	let logoEl = $state<HTMLImageElement | null>(null);
	let checkIconEl = $state<SVGSVGElement | null>(null);
	let loginError = $state('');
	let openBrowserError = $state('');
	let cancelling = $state(false);

	let logoHovered = $state(false);
	let loginTooltipOpen = $state(false);

	let copiedTarget = $state<CopyTarget | null>(null);
	let copyAnnouncement = $state('');
	let codeTooltipOpen = $state(false);
	let urlTooltipOpen = $state(false);

	let activeAttemptId = 0;
	let authorizedEnteredAt = 0;
	let mounted = true;
	let stepTimer: ReturnType<typeof setTimeout> | undefined;
	let copiedTimer: ReturnType<typeof setTimeout> | undefined;

	let usableAuth = $derived(hasUsableAuth(authState.obj));
	let pending = $derived(isLoginPending(authState.obj.phase));
	let displayStage: DisplayStage = $derived(
		usableAuth || postAuthActive
			? 'authorized'
			: authState.obj.phase === 'waitingForDeviceCode'
				? 'waitingForDeviceCode'
				: isDeviceCodePhase(authState.obj.phase)
					? 'deviceCode'
					: 'unauthorized'
	);
	let openingBrowser = $derived(authState.obj.phase === 'showingDeviceCode');
	let deviceCodeVisible = $derived(displayStage === 'deviceCode');
	let cancelVisible = $derived(
		displayStage === 'waitingForDeviceCode' || displayStage === 'deviceCode'
	);
	let activationHref = $derived(getActivationUrl(authState.obj));
	let logoHighlighted = $derived(displayStage === 'unauthorized' && logoHovered);
	let primaryActionDisabled = $derived(
		displayStage === 'waitingForDeviceCode' ||
			(displayStage === 'deviceCode' && (!activationHref || openingBrowser))
	);
	let primaryActionDimmed = $derived(
		displayStage === 'deviceCode' && (!activationHref || openingBrowser)
	);

	function clearHoverAndFocus() {
		logoHovered = false;
		loginTooltipOpen = false;
	}

	function clearCopyFeedback() {
		clearTimeout(copiedTimer);
		copiedTimer = undefined;
		copiedTarget = null;
		copyAnnouncement = '';
		codeTooltipOpen = false;
		urlTooltipOpen = false;
	}

	function waitStep(ms: number): Promise<void> {
		clearTimeout(stepTimer);
		return new Promise((resolveStep) => {
			stepTimer = setTimeout(() => {
				stepTimer = undefined;
				resolveStep();
			}, ms);
		});
	}

	async function completeAuthorizedFlow(attemptId: number): Promise<void> {
		postAuthActive = true;
		if (authorizedEnteredAt === 0) {
			authorizedEnteredAt = performance.now();
			postAuthStep = 'infinity';
		}

		const remainingInfinity = Math.max(
			0,
			INFINITY_BEAT_MS - (performance.now() - authorizedEnteredAt)
		);
		if (remainingInfinity > 0) {
			await waitStep(remainingInfinity);
		}
		if (!mounted || attemptId !== activeAttemptId) return;

		postAuthStep = 'check';
		await waitStep(CHECK_BEAT_MS);
		if (!mounted || attemptId !== activeAttemptId) return;

		if (logoEl) {
			setLoginHandoff({
				logo: logoEl.getBoundingClientRect(),
				check: checkIconEl?.getBoundingClientRect() ?? null
			});
		}
		await goto(resolve('/app'));
	}

	$effect(() => {
		if (displayStage === 'authorized') {
			if (authorizedEnteredAt === 0) {
				authorizedEnteredAt = performance.now();
				postAuthStep = 'infinity';
			}
		} else {
			authorizedEnteredAt = 0;
			postAuthStep = 'infinity';
			clearTimeout(stepTimer);
			stepTimer = undefined;
		}
	});

	$effect(() => {
		if (displayStage !== 'unauthorized') {
			clearHoverAndFocus();
		}
		if (displayStage !== 'deviceCode') {
			clearCopyFeedback();
			openBrowserError = '';
		}
	});

	onMount(() => {
		const keydown = (event: KeyboardEvent) => {
			if (event.key === 'Escape' && copiedTarget !== null) {
				clearCopyFeedback();
			}
		};

		document.addEventListener('keydown', keydown, true);

		const startAttempt = activeAttemptId;
		void (async () => {
			try {
				const result = await commands.login(true);
				if (
					activeAttemptId === startAttempt &&
					result.status === 'ok' &&
					result.data.kind === 'authorized'
				) {
					await completeAuthorizedFlow(startAttempt);
				}
			} catch {
				// Quick login only resumes an existing saved session.
			}
		})();

		return () => {
			mounted = false;
			document.removeEventListener('keydown', keydown, true);
			clearTimeout(stepTimer);
			clearTimeout(copiedTimer);
		};
	});

	async function syncAuthState(next: AuthState) {
		authState.obj.phase = next.phase;
		authState.obj.device_code = next.device_code;
		authState.obj.verification_uri = next.verification_uri;
		authState.obj.token = next.token;
		try {
			await authState.sync();
		} catch (error) {
			Logger.error('failed to sync auth_state:', error);
		}
	}

	async function login() {
		if (pending || cancelling || usableAuth) return;
		const attemptId = ++activeAttemptId;
		loginError = '';
		openBrowserError = '';
		Logger.debug('login hook');
		await syncAuthState({
			phase: 'waitingForDeviceCode',
			device_code: '',
			verification_uri: '',
			token: null
		});

		try {
			const result = await commands.login(false);
			if (attemptId !== activeAttemptId) return;
			if (result.status === 'ok') {
				if (result.data.kind === 'authorized') {
					await completeAuthorizedFlow(attemptId);
				}
				return;
			}
			postAuthActive = false;
			loginError = result.error;
			await syncAuthState({
				phase: 'unauthorized',
				device_code: '',
				verification_uri: '',
				token: null
			});
		} catch {
			if (attemptId !== activeAttemptId) return;
			loginError = 'Could not start sign-in. Try again.';
			await syncAuthState({
				phase: 'unauthorized',
				device_code: '',
				verification_uri: '',
				token: null
			});
		}
	}

	async function cancelLogin() {
		if (cancelling) return;
		cancelling = true;
		activeAttemptId += 1;
		postAuthActive = false;
		loginError = '';
		openBrowserError = '';
		clearCopyFeedback();
		try {
			const result = await commands.cancelLogin();
			if (result.status === 'error') {
				Logger.error('failed to cancel login:', result.error);
			}
		} catch (error) {
			Logger.error('failed to cancel login:', error);
		} finally {
			if (isLoginPending(authState.obj.phase)) {
				await syncAuthState({
					phase: 'unauthorized',
					device_code: '',
					verification_uri: '',
					token: null
				});
			}
			cancelling = false;
		}
	}

	async function openActivationInBrowser() {
		if (!activationHref || openingBrowser) return;
		openBrowserError = '';
		try {
			await openUrl(activationHref);
		} catch (error) {
			Logger.warn('failed to open Twitch activation URL:', error);
			openBrowserError = 'Could not open browser. Copy the link below instead.';
		}
	}

	function handlePrimaryAction() {
		if (displayStage === 'unauthorized') {
			void login();
		} else if (displayStage === 'deviceCode') {
			void openActivationInBrowser();
		}
	}

	async function copyValue(target: CopyTarget, value: string, announcement: string) {
		if (!value) return;
		const copied = await copyTextToClipboard(value);
		if (!copied) {
			Logger.warn(`failed to copy ${target} to clipboard`);
			return;
		}
		clearTimeout(copiedTimer);
		copiedTarget = target;
		copyAnnouncement = announcement;
		copiedTimer = setTimeout(() => {
			copiedTarget = null;
			copyAnnouncement = '';
		}, COPIED_RESET_MS);
	}
</script>

<svelte:window onblur={clearHoverAndFocus} />

<main
	class="bg-sidebar flex h-screen w-full flex-col items-center justify-center overflow-hidden px-6"
	data-login-screen
>
	<Tooltip.Provider delayDuration={150}>
		<div class="flex w-full max-w-sm flex-col items-center">
			<div
				class="login-logo-stage relative flex h-44 w-full flex-col items-center"
				data-login-phase={displayStage}
				data-auth-phase={usableAuth ? 'authorized' : authState.obj.phase}
			>
				<div class="relative flex size-40 items-center justify-center">
					<img
						bind:this={logoEl}
						class="login-logo size-40 select-none"
						data-login-logo
						data-highlighted={logoHighlighted ? 'true' : 'false'}
						alt="Pepo"
						src="/pepo.png"
						draggable="false"
					/>
					{#if displayStage === 'unauthorized'}
						<button
							type="button"
							tabindex="-1"
							aria-label="Sign in with Twitch"
							class="absolute inset-0 -translate-x-1 cursor-pointer rounded-full focus:outline-hidden"
							data-login-logo-trigger
							onclick={login}
							onpointerenter={(event) => {
								if (event.pointerType !== 'touch') logoHovered = true;
							}}
							onpointerleave={() => {
								logoHovered = false;
							}}
						></button>
					{/if}
				</div>

				<div
					class="login-code-pocket absolute inset-x-0 top-[112px] flex justify-center overflow-hidden p-1"
					data-open={deviceCodeVisible ? 'true' : 'false'}
					aria-hidden={!deviceCodeVisible}
				>
					<div class="login-code-slide">
						<Tooltip.Root
							bind:open={
								() => deviceCodeVisible && (codeTooltipOpen || copiedTarget === 'code'),
								(open) => {
									codeTooltipOpen = deviceCodeVisible ? open : false;
								}
							}
							disableCloseOnTriggerClick={true}
						>
							<Tooltip.Trigger
								type="button"
								class="bg-background border-border hover:bg-accent hover:border-primary/40 focus-visible:ring-ring ring-offset-sidebar flex cursor-pointer items-center justify-center gap-3 rounded-md border px-5 py-2.5 transition-colors duration-150 focus-visible:ring-2 focus-visible:ring-offset-2 focus-visible:outline-hidden"
								data-device-code-button={deviceCodeVisible ? '' : undefined}
								tabindex={deviceCodeVisible ? 0 : -1}
								disabled={!deviceCodeVisible}
								aria-label={deviceCodeVisible
									? `Copy Twitch device code ${authState.obj.device_code}`
									: undefined}
								onclick={() => copyValue('code', authState.obj.device_code, 'Device code copied')}
							>
								<span
									class="text-foreground font-mono text-2xl font-semibold tracking-[0.22em] select-none"
									data-device-code={deviceCodeVisible ? '' : undefined}
								>
									{authState.obj.device_code}
								</span>
								{#if copiedTarget === 'code'}
									<Check class="text-primary size-4 shrink-0" aria-hidden="true" />
								{:else}
									<Copy class="text-muted-foreground size-4 shrink-0" aria-hidden="true" />
								{/if}
							</Tooltip.Trigger>
							{#if deviceCodeVisible}
								<Tooltip.Content data-device-code-tooltip>
									{copiedTarget === 'code'
										? 'Copied!'
										: 'Enter this code on Twitch to confirm your login.'}
								</Tooltip.Content>
							{/if}
						</Tooltip.Root>
					</div>
				</div>
			</div>

			<div class="mt-3 flex min-h-9 w-full items-center justify-center">
				{#if displayStage === 'authorized'}
					<div
						class="login-post-auth relative flex size-9 items-center justify-center"
						role="status"
						data-login-status
						data-post-auth-step={postAuthStep}
						aria-label={postAuthStep === 'infinity' ? 'Signing in…' : 'Signed in'}
					>
						<span
							class="login-post-auth-layer absolute inset-0 inline-flex items-center justify-center"
							data-active={postAuthStep === 'infinity' ? 'true' : 'false'}
						>
							<svg
								viewBox="0 0 24 24"
								fill="none"
								stroke="currentColor"
								stroke-width="2"
								stroke-linecap="round"
								stroke-linejoin="round"
								class="text-primary size-6"
								data-post-auth-icon="infinity"
								aria-hidden="true"
							>
								<path
									d="M6 16c5 0 7-8 12-8a4 4 0 0 1 0 8c-5 0-7-8-12-8a4 4 0 1 0 0 8"
									class="opacity-20"
								/>
								<path
									d="M6 16c5 0 7-8 12-8a4 4 0 0 1 0 8c-5 0-7-8-12-8a4 4 0 1 0 0 8"
									pathLength="100"
									class="login-infinity-trace"
								/>
							</svg>
						</span>
						<span
							class="login-post-auth-layer absolute inset-0 inline-flex items-center justify-center"
							data-active={postAuthStep === 'check' ? 'true' : 'false'}
						>
							<svg
								bind:this={checkIconEl}
								viewBox="0 0 24 24"
								fill="none"
								stroke="currentColor"
								stroke-width="2.25"
								stroke-linecap="round"
								stroke-linejoin="round"
								class="text-primary size-6"
								data-post-auth-icon="check"
								aria-hidden="true"
							>
								<path d="M20 6 9 17l-5-5" pathLength="100" class="login-check-trace" />
							</svg>
						</span>
					</div>
				{:else}
					<div class="flex items-center justify-center">
						<Tooltip.Root
							bind:open={
								() => displayStage === 'unauthorized' && loginTooltipOpen,
								(open) => {
									loginTooltipOpen = displayStage === 'unauthorized' ? open : false;
								}
							}
						>
							<Tooltip.Trigger
								type="button"
								class={[
									'login-primary-action text-foreground/90 hover:bg-accent hover:text-foreground focus-visible:ring-ring ring-offset-sidebar relative inline-flex h-9 cursor-pointer items-center justify-center rounded-md border-0 bg-transparent px-2.5 text-xs font-medium transition-[background-color,color,opacity] duration-200 select-none focus-visible:ring-2 focus-visible:ring-offset-2 focus-visible:outline-hidden disabled:pointer-events-none motion-reduce:transition-none',
									primaryActionDimmed && 'opacity-50'
								]}
								data-login-button={displayStage === 'unauthorized' ? '' : undefined}
								data-open-browser-button={displayStage === 'deviceCode' ? '' : undefined}
								data-login-status={displayStage === 'waitingForDeviceCode' ? '' : undefined}
								data-expanded={deviceCodeVisible ? 'true' : 'false'}
								data-stage={displayStage}
								aria-label={displayStage === 'unauthorized'
									? 'Sign in with Twitch'
									: displayStage === 'waitingForDeviceCode'
										? 'Starting sign-in…'
										: undefined}
								aria-busy={displayStage === 'waitingForDeviceCode' ? 'true' : undefined}
								disabled={primaryActionDisabled}
								onclick={handlePrimaryAction}
							>
								<span class="relative inline-grid size-4 shrink-0 place-items-center">
									<span
										class="login-icon-layer col-start-1 row-start-1 inline-flex items-center justify-center"
										data-active={displayStage === 'unauthorized' ? 'true' : 'false'}
									>
										<Twitch color="currentColor" size={18} title="" class="text-primary" />
									</span>
									<span
										class="login-icon-layer col-start-1 row-start-1 inline-flex items-center justify-center"
										data-active={displayStage === 'waitingForDeviceCode' ? 'true' : 'false'}
									>
										<LoaderCircle
											class="text-primary size-4 animate-spin motion-reduce:animate-none"
											data-login-spinner={displayStage === 'waitingForDeviceCode' ? '' : undefined}
											aria-hidden="true"
										/>
									</span>
									<span
										class="login-icon-layer login-icon-external col-start-1 row-start-1 inline-flex items-center justify-center"
										data-active={displayStage === 'deviceCode' ? 'true' : 'false'}
									>
										<ExternalLink class="text-primary size-3.5" aria-hidden="true" />
									</span>
								</span>

								<span class="login-action-label-wrap" aria-hidden={!deviceCodeVisible}>
									<span class="overflow-hidden whitespace-nowrap">
										{#if deviceCodeVisible}
											Open in browser
										{/if}
									</span>
								</span>
							</Tooltip.Trigger>
							{#if displayStage === 'unauthorized'}
								<Tooltip.Content side="bottom" data-login-tooltip>
									Sign in with Twitch
								</Tooltip.Content>
							{/if}
						</Tooltip.Root>

						<div
							class="login-cancel-slot"
							data-open={cancelVisible ? 'true' : 'false'}
							aria-hidden={!cancelVisible}
						>
							<div class="overflow-hidden p-1">
								<Button
									variant="ghost"
									size="sm"
									class="text-muted-foreground hover:text-foreground h-8 px-3 text-xs select-none"
									data-login-cancel={cancelVisible ? '' : undefined}
									tabindex={cancelVisible ? 0 : -1}
									onclick={cancelLogin}
									disabled={cancelling || !cancelVisible}
								>
									Cancel
								</Button>
							</div>
						</div>
					</div>
				{/if}
			</div>

			<div class="mt-2 flex min-h-14 w-full flex-col items-center gap-2">
				{#if displayStage === 'unauthorized' && loginError}
					<p
						class="max-w-xs text-center text-sm text-red-700 dark:text-red-400"
						role="alert"
						data-login-error
					>
						{loginError}
					</p>
				{/if}

				{#if deviceCodeVisible && openBrowserError}
					<p
						class="max-w-xs text-center text-xs text-red-700 dark:text-red-400"
						role="alert"
						data-open-browser-error
					>
						{openBrowserError}
					</p>
				{/if}

				<div
					class="login-url-reveal flex w-full justify-center"
					data-open={deviceCodeVisible && Boolean(activationHref) ? 'true' : 'false'}
					aria-hidden={!(deviceCodeVisible && activationHref)}
				>
					<Tooltip.Root
						bind:open={
							() => deviceCodeVisible && (urlTooltipOpen || copiedTarget === 'url'),
							(open) => {
								urlTooltipOpen = deviceCodeVisible ? open : false;
							}
						}
						disableCloseOnTriggerClick={true}
					>
						<Tooltip.Trigger
							type="button"
							class="text-muted-foreground/80 hover:text-foreground focus-visible:ring-ring ring-offset-sidebar inline-flex max-w-full cursor-pointer items-center justify-center gap-1.5 rounded-sm px-2 py-1 text-center text-xs transition-colors duration-150 focus-visible:ring-2 focus-visible:ring-offset-2 focus-visible:outline-hidden"
							data-activation-url-button={deviceCodeVisible && activationHref ? '' : undefined}
							tabindex={deviceCodeVisible && activationHref ? 0 : -1}
							disabled={!(deviceCodeVisible && activationHref)}
							aria-label={deviceCodeVisible && activationHref
								? 'Copy Twitch activation URL'
								: undefined}
							onclick={() => copyValue('url', activationHref, 'Activation link copied')}
						>
							<span class="break-all">{activationHref}</span>
							{#if copiedTarget === 'url'}
								<Check class="text-primary size-3 shrink-0" aria-hidden="true" />
							{:else}
								<Copy class="size-3 shrink-0 opacity-75" aria-hidden="true" />
							{/if}
						</Tooltip.Trigger>
						{#if deviceCodeVisible && activationHref}
							<Tooltip.Content side="bottom" data-activation-url-tooltip>
								{copiedTarget === 'url' ? 'Copied!' : 'Copy activation link'}
							</Tooltip.Content>
						{/if}
					</Tooltip.Root>
				</div>
			</div>

			<span class="sr-only" role="status" aria-live="polite" data-login-announcement>
				{displayStage === 'waitingForDeviceCode'
					? 'Starting sign-in…'
					: displayStage === 'authorized'
						? postAuthStep === 'infinity'
							? 'Signing in…'
							: 'Signed in'
						: copyAnnouncement}
			</span>
		</div>
	</Tooltip.Provider>

	<div class="pointer-events-none fixed inset-x-0 bottom-4 flex justify-center px-4">
		<div class="pointer-events-auto flex max-w-full items-center justify-center">
			<NetworkStatus />
		</div>
	</div>
</main>

<style>
	.login-logo {
		transform: scale(1) translateX(-2.5%);
		transform-origin: center top;
		transition: transform 260ms cubic-bezier(0.16, 1, 0.3, 1);
		will-change: transform;
	}

	.login-logo[data-highlighted='true'] {
		transform: translateY(-4px) scale(1.06) translateX(-2.5%);
		transition: transform 220ms cubic-bezier(0.16, 1, 0.3, 1);
	}

	.login-logo-stage[data-login-phase='deviceCode'] .login-logo {
		transform: scale(0.65) translateX(-2.5%);
		transition: transform 520ms cubic-bezier(0.16, 1, 0.3, 1);
	}

	.login-logo-stage[data-login-phase='authorized'] .login-logo {
		transform: translateY(58px) scale(0.6) translateX(-2.5%);
		transition: transform 520ms cubic-bezier(0.16, 1, 0.3, 1);
	}

	.login-post-auth {
		transform: translateY(-10px);
	}

	.login-post-auth-layer {
		opacity: 0;
		transform: scale(0.84);
		transition:
			opacity 260ms ease,
			transform 320ms cubic-bezier(0.16, 1, 0.3, 1);
	}

	.login-post-auth-layer[data-active='true'] {
		opacity: 1;
		transform: scale(1);
	}

	.login-infinity-trace {
		stroke-dasharray: 34 66;
		stroke-dashoffset: 0;
		animation: pepo-infinity-loop 1.15s linear infinite;
	}

	.login-check-trace {
		stroke-dasharray: 100;
		stroke-dashoffset: 100;
		transition: stroke-dashoffset 320ms cubic-bezier(0.16, 1, 0.3, 1) 60ms;
	}

	.login-post-auth-layer[data-active='true'] .login-check-trace {
		stroke-dashoffset: 0;
	}

	@keyframes pepo-infinity-loop {
		from {
			stroke-dashoffset: 0;
		}
		to {
			stroke-dashoffset: -100;
		}
	}

	.login-code-pocket {
		pointer-events: none;
	}

	.login-code-pocket[data-open='true'] {
		pointer-events: auto;
	}

	.login-code-slide {
		transform: translateY(calc(-100% - 8px));
		opacity: 0;
		transition:
			transform 240ms cubic-bezier(0.4, 0, 1, 1),
			opacity 180ms ease;
		will-change: transform, opacity;
	}

	.login-code-pocket[data-open='true'] .login-code-slide {
		transform: translateY(0);
		opacity: 1;
		transition:
			transform 500ms cubic-bezier(0.16, 1, 0.3, 1) 80ms,
			opacity 380ms ease 80ms;
	}

	.login-icon-layer {
		opacity: 0;
		transform: scale(0.72);
		transition:
			opacity 240ms ease,
			transform 300ms cubic-bezier(0.16, 1, 0.3, 1);
	}

	.login-icon-layer[data-active='true'] {
		opacity: 1;
		transform: scale(1);
	}

	.login-icon-external[data-active='true'] {
		transition:
			opacity 260ms ease 80ms,
			transform 320ms cubic-bezier(0.16, 1, 0.3, 1) 80ms;
	}

	.login-action-label-wrap {
		display: grid;
		grid-template-columns: 0fr;
		opacity: 0;
		margin-left: 0;
		transition:
			grid-template-columns 220ms cubic-bezier(0.4, 0, 1, 1),
			opacity 160ms ease,
			margin-left 220ms cubic-bezier(0.4, 0, 1, 1);
	}

	:global(.login-primary-action[data-expanded='true']) .login-action-label-wrap {
		grid-template-columns: 1fr;
		opacity: 1;
		margin-left: 0.375rem;
		transition:
			grid-template-columns 420ms cubic-bezier(0.16, 1, 0.3, 1) 140ms,
			opacity 300ms ease 180ms,
			margin-left 420ms cubic-bezier(0.16, 1, 0.3, 1) 140ms;
	}

	.login-cancel-slot {
		display: grid;
		grid-template-columns: 0fr;
		opacity: 0;
		margin-left: 0;
		pointer-events: none;
		transition:
			grid-template-columns 220ms cubic-bezier(0.4, 0, 1, 1),
			opacity 160ms ease,
			margin-left 220ms cubic-bezier(0.4, 0, 1, 1);
	}

	.login-cancel-slot[data-open='true'] {
		grid-template-columns: 1fr;
		opacity: 1;
		margin-left: 0.25rem;
		pointer-events: auto;
		transition:
			grid-template-columns 360ms cubic-bezier(0.16, 1, 0.3, 1),
			opacity 260ms ease 80ms,
			margin-left 360ms cubic-bezier(0.16, 1, 0.3, 1);
	}

	.login-url-reveal {
		opacity: 0;
		transform: translateY(-4px);
		pointer-events: none;
		transition:
			opacity 160ms ease,
			transform 180ms ease;
	}

	.login-url-reveal[data-open='true'] {
		opacity: 1;
		transform: translateY(0);
		pointer-events: auto;
		transition:
			opacity 400ms ease 460ms,
			transform 420ms cubic-bezier(0.16, 1, 0.3, 1) 460ms;
	}

	@media (prefers-reduced-motion: reduce) {
		.login-logo[data-highlighted='true'] {
			transform: scale(1) translateX(-2.5%);
		}

		.login-infinity-trace {
			stroke-dasharray: none;
			stroke-dashoffset: 0;
			animation: none;
		}

		.login-check-trace {
			stroke-dashoffset: 0;
			transition: none;
		}

		.login-logo,
		.login-post-auth,
		.login-post-auth-layer,
		.login-code-slide,
		.login-code-pocket[data-open='true'] .login-code-slide,
		.login-icon-layer,
		.login-icon-external[data-active='true'],
		.login-action-label-wrap,
		:global(.login-primary-action[data-expanded='true']) .login-action-label-wrap,
		.login-cancel-slot,
		.login-cancel-slot[data-open='true'],
		.login-url-reveal,
		.login-url-reveal[data-open='true'] {
			transition: none;
		}
	}
</style>
