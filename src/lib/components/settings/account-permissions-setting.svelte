<script lang="ts">
	import { onDestroy } from 'svelte';
	import { AlertDialog } from 'bits-ui';
	import Check from '@lucide/svelte/icons/check';
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import ChevronRight from '@lucide/svelte/icons/chevron-right';
	import CircleAlert from '@lucide/svelte/icons/circle-alert';
	import CircleCheck from '@lucide/svelte/icons/circle-check';
	import Copy from '@lucide/svelte/icons/copy';
	import ExternalLink from '@lucide/svelte/icons/external-link';
	import LoaderCircle from '@lucide/svelte/icons/loader-circle';
	import { openUrl } from '@tauri-apps/plugin-opener';
	import { commands } from '#lib/bindings.ts';
	import { copyTextToClipboard } from '#lib/auth.ts';
	import { Button, buttonVariants } from '#lib/components/ui/button/index.ts';
	import {
		authPermissions,
		describeScope,
		getUpgradeActivationUrl,
		hasScopeUpdateAvailable,
		isUpgradeInProgress,
		isUpgradeModalOpen
	} from '#lib/stores/auth-permissions.svelte.ts';

	let { showCategory = false }: { showCategory?: boolean } = $props();

	let detailsOpen = $state(false);
	let actionPending = $state(false);
	let inlineError = $state('');
	let openBrowserError = $state('');
	let copiedTarget = $state<'code' | 'url' | null>(null);
	let copiedTimer: ReturnType<typeof setTimeout> | undefined;

	let permissions = $derived(authPermissions.obj);
	let upgrade = $derived(permissions.upgrade);
	let modalOpen = $derived(isUpgradeModalOpen(upgrade));
	let updateAvailable = $derived(hasScopeUpdateAvailable(permissions));
	let activationHref = $derived(getUpgradeActivationUrl(upgrade));
	let hasAccount = $derived(Boolean(permissions.account_user_id));
	let missingDescriptions = $derived(permissions.missing_scopes.map(describeScope));
	let extraDescriptions = $derived(permissions.extra_scopes.map(describeScope));
	let hasScopeDiffDetails = $derived(
		missingDescriptions.length > 0 || extraDescriptions.length > 0
	);

	onDestroy(() => {
		clearTimeout(copiedTimer);
	});

	$effect(() => {
		if (upgrade.kind !== 'showing_device_code' && upgrade.kind !== 'waiting_for_auth') {
			openBrowserError = '';
			clearTimeout(copiedTimer);
			copiedTimer = undefined;
			copiedTarget = null;
		}
	});

	async function startUpgrade() {
		if (actionPending) return;
		actionPending = true;
		inlineError = '';
		try {
			const result = await commands.startTokenUpgrade();
			if (result.status === 'error') {
				inlineError = result.error;
			}
		} catch (error) {
			inlineError = error instanceof Error ? error.message : String(error);
		} finally {
			actionPending = false;
		}
	}

	async function restartUpgrade() {
		if (actionPending) return;
		actionPending = true;
		inlineError = '';
		try {
			const result = await commands.restartTokenUpgrade();
			if (result.status === 'error') {
				inlineError = result.error;
			}
		} catch (error) {
			inlineError = error instanceof Error ? error.message : String(error);
		} finally {
			actionPending = false;
		}
	}

	async function confirmAccountSwitch(attemptId: number) {
		if (actionPending) return;
		actionPending = true;
		inlineError = '';
		try {
			const result = await commands.confirmTokenUpgradeAccountSwitch(attemptId);
			if (result.status === 'error') {
				inlineError = result.error;
			}
		} catch (error) {
			inlineError = error instanceof Error ? error.message : String(error);
		} finally {
			actionPending = false;
		}
	}

	async function cancelUpgrade() {
		if (actionPending) return;
		actionPending = true;
		try {
			await commands.cancelTokenUpgrade();
		} finally {
			actionPending = false;
		}
	}

	async function dismissUpgrade() {
		if (actionPending) return;
		actionPending = true;
		try {
			await commands.dismissTokenUpgrade();
		} finally {
			actionPending = false;
		}
	}

	function handleModalOpenChange(nextOpen: boolean) {
		if (nextOpen) return;
		if (isUpgradeInProgress(upgrade)) {
			void cancelUpgrade();
		} else {
			void dismissUpgrade();
		}
	}

	async function openActivationInBrowser() {
		if (!activationHref) return;
		openBrowserError = '';
		try {
			await openUrl(activationHref);
		} catch {
			openBrowserError = 'Could not open browser. Copy the link below instead.';
		}
	}

	async function copyValue(target: 'code' | 'url', value: string) {
		if (!value) return;
		const ok = await copyTextToClipboard(value);
		if (!ok) return;
		clearTimeout(copiedTimer);
		copiedTarget = target;
		copiedTimer = setTimeout(() => {
			copiedTarget = null;
		}, 1800);
	}
</script>

<div
	class="bg-background flex min-w-0 flex-col gap-3 px-4 py-4"
	data-setting-action="account-permissions"
>
	<div
		class="flex min-w-0 flex-col gap-3 @min-[480px]/settings:flex-row @min-[480px]/settings:items-center @min-[480px]/settings:justify-between @min-[480px]/settings:gap-6"
	>
		<div class="min-w-0 flex-1">
			{#if showCategory}<p class="text-muted-foreground mb-1 text-xs">App</p>{/if}
			<div class="flex flex-wrap items-center gap-2">
				<span class="text-sm font-medium">Twitch permissions</span>
				{#if permissions.scope_status === 'update_available'}
					<span
						class="inline-flex items-center gap-1 rounded-full bg-amber-500/15 px-2 py-0.5 text-[11px] font-medium text-amber-700 dark:text-amber-300"
						data-permissions-status="update_available"
					>
						<CircleAlert class="size-3" aria-hidden="true" />
						Update available
					</span>
				{:else if permissions.scope_status === 'up_to_date'}
					<span
						class="inline-flex items-center gap-1 rounded-full bg-emerald-500/15 px-2 py-0.5 text-[11px] font-medium text-emerald-700 dark:text-emerald-300"
						data-permissions-status="up_to_date"
					>
						<CircleCheck class="size-3" aria-hidden="true" />
						Up to date
					</span>
				{:else}
					<span
						class="bg-muted text-muted-foreground inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-[11px] font-medium"
						data-permissions-status="unknown"
					>
						{hasAccount ? 'Checking…' : 'Signed out'}
					</span>
				{/if}
			</div>

			<p class="text-muted-foreground mt-1 text-[13px] leading-relaxed">
				{#if !hasAccount}
					Sign in with Twitch to view or update account permissions.
				{:else if updateAvailable}
					Pepo's requested Twitch permissions have changed since your login for
					<span class="text-foreground font-medium">{permissions.account_login}</span> was authorized.
					Update your token in place without disconnecting chat.
				{:else if permissions.scope_status === 'up_to_date'}
					Your signed-in account
					<span class="text-foreground font-medium">{permissions.account_login}</span> has all permissions
					currently requested by Pepo.
				{:else}
					Confirming granted Twitch permissions for
					<span class="text-foreground font-medium">{permissions.account_login}</span>…
				{/if}
			</p>

			{#if inlineError}
				<p
					class="text-destructive mt-2 text-[13px] leading-relaxed"
					role="alert"
					data-permissions-inline-error
				>
					{inlineError}
				</p>
			{/if}

			{#if hasScopeDiffDetails}
				<Button
					variant="ghost"
					size="sm"
					class="text-muted-foreground mt-2 h-auto px-0 py-0.5 text-xs hover:bg-transparent"
					aria-expanded={detailsOpen}
					onclick={() => {
						detailsOpen = !detailsOpen;
					}}
					data-permissions-details-toggle
				>
					{#if detailsOpen}
						<ChevronDown class="size-3.5" aria-hidden="true" />
						Hide scope changes
					{:else}
						<ChevronRight class="size-3.5" aria-hidden="true" />
						View scope changes ({missingDescriptions.length + extraDescriptions.length})
					{/if}
				</Button>
			{/if}
		</div>

		<div
			class="shrink-0 @min-[480px]/settings:flex @min-[480px]/settings:max-w-[55%] @min-[480px]/settings:flex-col @min-[480px]/settings:items-end"
		>
			<Button
				variant={updateAvailable ? 'default' : 'outline'}
				size="sm"
				class="h-8 shrink-0 px-3 text-xs"
				disabled={!hasAccount || actionPending || isUpgradeInProgress(upgrade)}
				onclick={startUpgrade}
				data-update-permissions-button
			>
				{updateAvailable ? 'Update permissions' : 'Reauthorize'}
			</Button>
		</div>
	</div>

	{#if detailsOpen && hasScopeDiffDetails}
		<div
			class="bg-muted/40 space-y-3 rounded-md border px-3 py-2.5 text-xs"
			data-permissions-details
		>
			{#if missingDescriptions.length > 0}
				<div>
					<p class="text-foreground font-medium">
						New permissions to grant ({missingDescriptions.length})
					</p>
					<ul class="mt-1.5 space-y-1">
						{#each missingDescriptions as item (item.raw)}
							<li class="flex flex-wrap items-baseline justify-between gap-2">
								<span>{item.label}</span>
								<code class="text-muted-foreground font-mono text-[11px]">{item.raw}</code>
							</li>
						{/each}
					</ul>
				</div>
			{/if}
			{#if extraDescriptions.length > 0}
				<div>
					<p class="text-foreground font-medium">
						Permissions no longer requested ({extraDescriptions.length})
					</p>
					<ul class="mt-1.5 space-y-1">
						{#each extraDescriptions as item (item.raw)}
							<li class="flex flex-wrap items-baseline justify-between gap-2">
								<span>{item.label}</span>
								<code class="text-muted-foreground font-mono text-[11px]">{item.raw}</code>
							</li>
						{/each}
					</ul>
				</div>
			{/if}
		</div>
	{/if}
</div>

<AlertDialog.Root open={modalOpen} onOpenChange={handleModalOpenChange}>
	<AlertDialog.Portal>
		<AlertDialog.Overlay class="fixed inset-0 z-50 bg-black/50" />
		<AlertDialog.Content
			class="bg-background fixed top-1/2 left-1/2 z-50 w-[calc(100%-2rem)] max-w-md -translate-x-1/2 -translate-y-1/2 rounded-lg border p-6 shadow-lg"
			data-token-upgrade-dialog
			data-upgrade-kind={upgrade.kind}
		>
			{#if upgrade.kind === 'starting'}
				<AlertDialog.Title class="text-lg font-semibold">Updating permissions</AlertDialog.Title>
				<AlertDialog.Description class="text-muted-foreground mt-2 text-sm leading-relaxed">
					Contacting Twitch to start authorization for {permissions.account_login ??
						'your account'}. Your active chat session stays connected.
				</AlertDialog.Description>
				<div class="mt-5 flex items-center gap-2 text-sm">
					<LoaderCircle class="text-primary size-4 animate-spin" aria-hidden="true" />
					<span>Requesting device code…</span>
				</div>
				<div class="mt-6 flex justify-end">
					<Button
						variant="outline"
						size="sm"
						disabled={actionPending}
						onclick={cancelUpgrade}
						data-upgrade-cancel
					>
						Cancel
					</Button>
				</div>
			{:else if upgrade.kind === 'showing_device_code' || upgrade.kind === 'waiting_for_auth'}
				<AlertDialog.Title class="text-lg font-semibold">
					Authorize updated permissions
				</AlertDialog.Title>
				<AlertDialog.Description class="text-muted-foreground mt-2 text-sm leading-relaxed">
					Enter this code on Twitch while signed in as
					<span class="text-foreground font-medium">
						{permissions.account_login ?? 'your account'}
					</span>. Chat stays connected in the background.
				</AlertDialog.Description>

				<div class="mt-4 flex flex-col items-center gap-3">
					<button
						type="button"
						class="bg-muted/50 border-border hover:bg-accent flex items-center justify-center gap-3 rounded-md border px-5 py-2.5 transition-colors"
						onclick={() => copyValue('code', upgrade.device_code)}
						data-upgrade-device-code-button
					>
						<span
							class="font-mono text-2xl font-semibold tracking-[0.2em]"
							data-upgrade-device-code
						>
							{upgrade.device_code}
						</span>
						{#if copiedTarget === 'code'}
							<Check class="text-primary size-4 shrink-0" aria-hidden="true" />
						{:else}
							<Copy class="text-muted-foreground size-4 shrink-0" aria-hidden="true" />
						{/if}
					</button>

					{#if activationHref}
						<Button
							variant="outline"
							size="sm"
							disabled={upgrade.kind === 'showing_device_code'}
							onclick={openActivationInBrowser}
							data-upgrade-open-browser
						>
							<ExternalLink class="size-3.5" aria-hidden="true" />
							Open in browser
						</Button>

						<button
							type="button"
							class="text-muted-foreground hover:text-foreground inline-flex max-w-full items-center gap-1.5 text-center text-xs break-all"
							onclick={() => copyValue('url', activationHref)}
							data-upgrade-activation-url
						>
							<span>{activationHref}</span>
							{#if copiedTarget === 'url'}
								<Check class="text-primary size-3 shrink-0" aria-hidden="true" />
							{:else}
								<Copy class="size-3 shrink-0" aria-hidden="true" />
							{/if}
						</button>
					{/if}

					{#if openBrowserError}
						<p class="text-destructive text-center text-xs" role="alert">
							{openBrowserError}
						</p>
					{/if}
				</div>

				<div class="mt-6 flex justify-end">
					<Button
						variant="outline"
						size="sm"
						disabled={actionPending}
						onclick={cancelUpgrade}
						data-upgrade-cancel
					>
						Cancel
					</Button>
				</div>
			{:else if upgrade.kind === 'account_mismatch'}
				<AlertDialog.Title class="text-lg font-semibold">
					Different Twitch account
				</AlertDialog.Title>
				<AlertDialog.Description
					class="text-muted-foreground mt-2 text-sm leading-relaxed"
					data-upgrade-mismatch-message
				>
					You were updating your login for
					<span class="text-foreground font-medium">{upgrade.expected_login}</span>, but it looks
					like you are now attempting to log in with
					<span class="text-foreground font-medium">{upgrade.received_login}</span>.
				</AlertDialog.Description>
				<p class="text-muted-foreground mt-2 text-xs leading-relaxed">
					Continue to switch your active Pepo session to {upgrade.received_login}, or restart to
					authorize again with {upgrade.expected_login}.
				</p>
				<div class="mt-6 flex flex-wrap justify-end gap-2">
					<Button
						variant="ghost"
						size="sm"
						disabled={actionPending}
						onclick={cancelUpgrade}
						data-upgrade-cancel
					>
						Cancel
					</Button>
					<Button
						variant="outline"
						size="sm"
						disabled={actionPending}
						onclick={restartUpgrade}
						data-upgrade-mismatch-restart
					>
						Restart
					</Button>
					<Button
						size="sm"
						disabled={actionPending}
						onclick={() => confirmAccountSwitch(upgrade.attempt_id)}
						data-upgrade-mismatch-continue
					>
						Continue as {upgrade.received_login}
					</Button>
				</div>
			{:else if upgrade.kind === 'completed'}
				<AlertDialog.Title class="text-lg font-semibold">Permissions updated</AlertDialog.Title>
				<AlertDialog.Description
					class="text-muted-foreground mt-2 text-sm leading-relaxed"
					data-upgrade-completed-message
				>
					{#if upgrade.switched_account}
						Switched your active Pepo session to
						<span class="text-foreground font-medium">{upgrade.login}</span> with updated Twitch permissions.
					{:else}
						Updated Twitch permissions for
						<span class="text-foreground font-medium">{upgrade.login}</span>.
					{/if}
				</AlertDialog.Description>
				<div class="mt-6 flex justify-end">
					<AlertDialog.Action
						class={buttonVariants({ size: 'sm' })}
						disabled={actionPending}
						onclick={dismissUpgrade}
						data-upgrade-done
					>
						Done
					</AlertDialog.Action>
				</div>
			{:else if upgrade.kind === 'failed'}
				<AlertDialog.Title class="text-lg font-semibold">
					Could not update permissions
				</AlertDialog.Title>
				<AlertDialog.Description
					class="text-destructive mt-2 text-sm leading-relaxed"
					role="alert"
					data-upgrade-error
				>
					{upgrade.error}
				</AlertDialog.Description>
				<p class="text-muted-foreground mt-2 text-xs leading-relaxed">
					Your existing Twitch session was not changed.
				</p>
				<div class="mt-6 flex justify-end gap-2">
					<Button
						variant="outline"
						size="sm"
						disabled={actionPending}
						onclick={dismissUpgrade}
						data-upgrade-close
					>
						Close
					</Button>
					<Button size="sm" disabled={actionPending} onclick={startUpgrade} data-upgrade-retry>
						Try again
					</Button>
				</div>
			{/if}
		</AlertDialog.Content>
	</AlertDialog.Portal>
</AlertDialog.Root>
