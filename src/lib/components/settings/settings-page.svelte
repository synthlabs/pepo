<script lang="ts">
	import { getContext, onDestroy, tick, untrack } from 'svelte';
	import Languages from '@lucide/svelte/icons/languages';
	import { TRANSLATION_CONTEXT, type TranslationSession } from '#lib/translation/session.svelte.ts';
	import TranslationModels from './translation-models.svelte';
	import TranslationSettings from './translation-settings.svelte';
	import { AlertDialog } from 'bits-ui';
	import AppWindow from '@lucide/svelte/icons/app-window';
	import Bell from '@lucide/svelte/icons/bell';
	import MessageSquare from '@lucide/svelte/icons/message-square';
	import Smile from '@lucide/svelte/icons/smile';
	import Search from '@lucide/svelte/icons/search';
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import ChevronRight from '@lucide/svelte/icons/chevron-right';
	import RotateCcw from '@lucide/svelte/icons/rotate-ccw';
	import { Button, buttonVariants } from '#lib/components/ui/button/index.ts';
	import { Input } from '#lib/components/ui/input/index.ts';
	import * as DropdownMenu from '#lib/components/ui/dropdown-menu/index.ts';
	import { commands } from '#lib/bindings.ts';
	import {
		SETTINGS_CATEGORIES,
		SETTINGS_CONTROLS,
		matchingControls,
		resetSettingsPatch,
		type SettingControl,
		type SettingsCategory
	} from '#lib/settings/controls.ts';
	import {
		getNormalizedAppSettings,
		settingsState,
		updateAppSettings
	} from '#lib/stores/settings.svelte.ts';
	import SettingRow from './setting-row.svelte';
	import AccountPermissionsSetting from './account-permissions-setting.svelte';
	import ChatHistoryStorageSetting from './chat-history-storage-setting.svelte';
	import {
		NETWORK_STATUS_CONTEXT,
		type NetworkStatusController
	} from '#lib/network/status.svelte.ts';
	import {
		CONTENT_OVERLAY_CONTEXT,
		type AppOverlayPanel,
		type ContentOverlayController
	} from '#lib/overlay/content-overlay.svelte.ts';
	const network = getContext<NetworkStatusController | undefined>(NETWORK_STATUS_CONTEXT);
	const contextOverlay = getContext<ContentOverlayController<AppOverlayPanel> | undefined>(
		CONTENT_OVERLAY_CONTEXT
	);
	let {
		translationSession = getContext<TranslationSession | undefined>(TRANSLATION_CONTEXT),
		overlayController = contextOverlay,
		initialCategory = 'chat'
	}: {
		translationSession?: TranslationSession;
		overlayController?: ContentOverlayController<AppOverlayPanel>;
		initialCategory?: SettingsCategory;
	} = $props();

	let selected = $state<SettingsCategory>(untrack(() => initialCategory));
	let lastOverlayFocusToken = untrack(() => overlayController?.focusToken ?? 0);
	let query = $state('');
	let advanced = $state(false);
	let more = $state<Record<SettingsCategory, boolean>>({
		chat: false,
		notifications: false,
		emotes: false,
		translation: false,
		app: false
	});
	let resetOpen = $state(false);
	let resetTarget = $state<SettingsCategory | 'all'>('chat');
	let resetVersion = $state(0);
	let resetEmoteUsageOpen = $state(false);
	let resetEmoteUsagePending = $state(false);
	let resetEmoteUsageStatus = $state<{ tone: 'success' | 'error'; message: string } | null>(null);
	let normalizedSettings = $derived(getNormalizedAppSettings());
	let category = $derived(SETTINGS_CATEGORIES.find((item) => item.id === selected)!);
	let searching = $derived(query.trim().length > 0);
	let basicControls = $derived(
		SETTINGS_CONTROLS.filter((control) => control.category === selected && !control.more)
	);
	let basicSections = $derived.by(() => {
		const groups: { title: string | undefined; controls: SettingControl[] }[] = [];
		for (const control of basicControls) {
			const last = groups.at(-1);
			if (last && last.title === control.group) last.controls.push(control);
			else groups.push({ title: control.group, controls: [control] });
		}
		return groups;
	});
	let extraControls = $derived(
		SETTINGS_CONTROLS.filter((control) => control.category === selected && control.more)
	);
	let results = $derived(matchingControls(query));
	let modelsMatch = $derived(
		query
			.trim()
			.toLowerCase()
			.split(/\s+/)
			.every((term) =>
				'translation models download install remove repair verify language russian english local'.includes(
					term
				)
			)
	);
	let emoteUsageResetMatch = $derived(
		query
			.trim()
			.toLowerCase()
			.split(/\s+/)
			.every((term) =>
				'emotes reset clear emote usage history most used frequency counts'.includes(term)
			)
	);
	let accountPermissionsMatch = $derived(
		query
			.trim()
			.toLowerCase()
			.split(/\s+/)
			.every((term) =>
				'app account twitch permissions scopes scope reauthorize token login moderation moderator'.includes(
					term
				)
			)
	);
	let chatHistoryStorageMatch = $derived(
		query
			.trim()
			.toLowerCase()
			.split(/\s+/)
			.every((term) =>
				'chat history stored storage disk size clear delete database sqlite saved messages channels'.includes(
					term
				)
			)
	);
	$effect.pre(() => {
		const focusToken = overlayController?.focusToken ?? 0;
		if (focusToken === lastOverlayFocusToken) return;
		lastOverlayFocusToken = focusToken;
		const nextCategory = overlayController?.settingsCategory;
		if (!nextCategory) return;
		selected = nextCategory;
		query = '';
		if (advanced) {
			advanced = false;
			overlayController?.popSubview('translation-advanced');
		}
	});
	$effect(() => {
		const openSequence = overlayController?.openSequence ?? 0;
		const focusToken = overlayController?.focusToken ?? 0;
		void openSequence;
		void focusToken;
		const selector = untrack(() => overlayController?.peekPendingOpenFocusSelector() ?? null);
		if (!selector) return;
		untrack(() => {
			void tick().then(() => {
				const content = document.querySelector<HTMLElement>('[data-settings-content]');
				const target = content?.querySelector<HTMLElement>(selector);
				if (!target) return;
				const scrollTarget = target.closest<HTMLElement>('[data-settings-section]') ?? target;
				scrollTarget.scrollIntoView?.({ block: 'nearest' });
			});
		});
	});
	$effect(() => {
		if (!searching && selected === 'translation' && advanced)
			untrack(() => {
				void translationSession?.connect();
			});
	});
	$effect(() => {
		if (searching && advanced) {
			untrack(() => {
				advanced = false;
				overlayController?.popSubview('translation-advanced');
			});
		}
	});
	onDestroy(() => {
		overlayController?.popSubview('translation-advanced');
	});
	async function openTranslationAdvanced(destination: 'top' | 'models') {
		selected = 'translation';
		query = '';
		advanced = true;
		overlayController?.pushSubview({
			id: 'translation-advanced',
			panel: 'settings',
			backLabel: 'Back to Translation',
			onBack: () => {
				void closeModels();
			}
		});
		await tick();
		document.querySelector('[data-settings-content]')?.scrollTo?.(0, 0);
		if (destination === 'models') document.getElementById('translation-models')?.focus();
		else document.getElementById('settings-category-title')?.focus({ preventScroll: true });
	}
	async function closeModels() {
		advanced = false;
		overlayController?.popSubview('translation-advanced');
		await tick();
		document.querySelector('[data-settings-content]')?.scrollTo?.(0, 0);
		document.querySelector<HTMLButtonElement>('[data-open-translation-models]')?.focus();
	}
	let resetLabel = $derived(
		resetTarget === 'all'
			? 'all settings'
			: `${SETTINGS_CATEGORIES.find((item) => item.id === resetTarget)!.label} settings`
	);

	function requestReset(target: SettingsCategory | 'all') {
		resetTarget = target;
		resetOpen = true;
	}
	function reset() {
		if (resetTarget === 'translation' || resetTarget === 'all') translationSession?.abandonSetup();
		void updateAppSettings(resetSettingsPatch(resetTarget), { kind: 'reset' });
		resetVersion += 1;
	}

	async function resetEmoteUsage() {
		resetEmoteUsageOpen = false;
		resetEmoteUsagePending = true;
		resetEmoteUsageStatus = null;
		try {
			const result = await commands.resetEmoteUsage();
			if (result.status === 'ok') {
				resetEmoteUsageStatus = {
					tone: 'success',
					message: 'Emote usage history cleared.'
				};
			} else {
				resetEmoteUsageStatus = {
					tone: 'error',
					message: result.error
				};
			}
		} catch (error) {
			resetEmoteUsageStatus = {
				tone: 'error',
				message: error instanceof Error ? error.message : String(error)
			};
		} finally {
			resetEmoteUsagePending = false;
		}
	}
</script>

{#snippet emoteUsageResetRow(showCategory = false)}
	<div
		class="bg-background flex min-w-0 flex-col gap-3 px-4 py-4 @min-[480px]/settings:flex-row @min-[480px]/settings:items-center @min-[480px]/settings:justify-between @min-[480px]/settings:gap-6"
		data-setting-action="reset-emote-usage"
	>
		<div class="min-w-0 flex-1">
			{#if showCategory}<p class="text-muted-foreground mb-1 text-xs">Emotes</p>{/if}
			<div class="text-sm font-medium">Emote usage history</div>
			<p class="text-muted-foreground mt-1 text-[13px] leading-relaxed">
				Clear saved emote usage counts for this account. Your emote settings and provider
				preferences will be kept.
			</p>
			{#if resetEmoteUsageStatus}
				<p
					class={[
						'mt-2 text-[13px] leading-relaxed',
						resetEmoteUsageStatus.tone === 'error' ? 'text-destructive' : 'text-muted-foreground'
					]}
					role={resetEmoteUsageStatus.tone === 'error' ? 'alert' : 'status'}
					data-reset-emote-usage-status
				>
					{resetEmoteUsageStatus.message}
				</p>
			{/if}
		</div>
		<div
			class="shrink-0 @min-[480px]/settings:flex @min-[480px]/settings:max-w-[55%] @min-[480px]/settings:flex-col @min-[480px]/settings:items-end"
		>
			<Button
				variant="outline"
				size="sm"
				class="h-8 shrink-0 px-3 text-xs"
				disabled={!settingsState.ready ||
					resetEmoteUsagePending ||
					!normalizedSettings.emotes.track_usage}
				onclick={() => {
					resetEmoteUsageOpen = true;
				}}
				data-reset-emote-usage
			>
				{resetEmoteUsagePending ? 'Clearing…' : 'Reset usage history'}
			</Button>
		</div>
	</div>
{/snippet}

<div class="settings-shell h-full min-h-0 min-w-0 flex-1" data-settings-page>
	<div class="settings-layout flex h-full min-h-0 flex-col">
		<aside
			data-overlay-reveal-chrome="nav"
			class="settings-navigation flex shrink-0 flex-col border-b p-4"
		>
			<div data-overlay-reveal-motion="nav" class="flex flex-col gap-4">
				<div class="relative">
					<Search
						class="text-muted-foreground pointer-events-none absolute top-2.5 left-2.5 size-4"
					/>
					<Input
						type="search"
						bind:value={query}
						aria-label="Search settings"
						placeholder="Search settings…"
						class="h-9 pl-8 text-sm"
					/>
				</div>
				<nav class="settings-categories flex flex-wrap gap-1" aria-label="Settings categories">
					{#each SETTINGS_CATEGORIES as item (item.id)}
						<Button
							variant={!searching && selected === item.id ? 'secondary' : 'ghost'}
							size="sm"
							class="justify-start gap-2.5"
							aria-current={!searching && selected === item.id ? 'page' : undefined}
							data-settings-category={item.id}
							onclick={() => {
								selected = item.id;
								query = '';
								if (advanced) {
									advanced = false;
									overlayController?.popSubview('translation-advanced');
								}
							}}
						>
							{#if item.id === 'translation'}<Languages
								/>{:else if item.id === 'chat'}<MessageSquare
								/>{:else if item.id === 'notifications'}<Bell
								/>{:else if item.id === 'emotes'}<Smile />{:else}<AppWindow />{/if}
							{item.label}
						</Button>
					{/each}
				</nav>
			</div>
		</aside>
		<section
			data-overlay-reveal-chrome="body"
			class="min-h-0 min-w-0 flex-1 overflow-y-auto overscroll-contain px-4 py-6 @min-[640px]/settings:px-7"
			aria-labelledby="settings-category-title"
			data-settings-content
		>
			<div data-overlay-reveal-motion="body" class="mx-auto flex max-w-3xl flex-col gap-5">
				<div class="flex flex-wrap items-start justify-between gap-4">
					<div class="min-w-0">
						<h2 id="settings-category-title" tabindex="-1" class="text-lg font-medium">
							{searching
								? 'Search results'
								: selected === 'translation' && advanced
									? 'Advanced translation'
									: category.label}
						</h2>
						<p class="text-muted-foreground mt-1 text-sm">
							{searching
								? `${results.length + (modelsMatch ? 1 : 0) + (emoteUsageResetMatch ? 1 : 0) + (accountPermissionsMatch ? 1 : 0) + (chatHistoryStorageMatch ? 1 : 0)} matching results`
								: selected === 'translation' && advanced
									? 'Additional translation settings.'
									: category.description}
						</p>
					</div>
					{#if searching || selected !== 'translation' || advanced}<div
							class="inline-flex shrink-0"
							role="group"
							aria-label="Reset settings"
						>
							<Button
								variant="outline"
								size="sm"
								class="h-8 rounded-r-none border-r-0 px-2.5 text-xs"
								disabled={!settingsState.ready}
								onclick={() => requestReset(selected)}
							>
								<RotateCcw class="size-3.5" />Reset {category.label}
							</Button>
							<DropdownMenu.Root>
								<DropdownMenu.Trigger
									class={buttonVariants({
										variant: 'outline',
										size: 'icon',
										class: 'h-8 w-8 rounded-l-none'
									})}
									aria-label="More reset actions"
									disabled={!settingsState.ready}
								>
									<ChevronDown class="size-3.5" />
								</DropdownMenu.Trigger>
								<DropdownMenu.Content align="end">
									<DropdownMenu.Item onclick={() => requestReset('all')}>
										Reset all settings
									</DropdownMenu.Item>
								</DropdownMenu.Content>
							</DropdownMenu.Root>
						</div>{/if}
				</div>
				{#if !settingsState.ready}<p class="text-muted-foreground text-sm" role="status">
						Loading settings…
					</p>{/if}
				{#key resetVersion}
					{#if searching}
						{#if results.length > 0 || modelsMatch || emoteUsageResetMatch || accountPermissionsMatch || chatHistoryStorageMatch}
							<div class="divide-y overflow-hidden rounded-lg border">
								{#each results as control (control.id)}<SettingRow
										{control}
										{translationSession}
										showCategory
									/>{/each}
								{#if chatHistoryStorageMatch}<ChatHistoryStorageSetting showCategory />{/if}
								{#if accountPermissionsMatch}<AccountPermissionsSetting showCategory />{/if}
								{#if emoteUsageResetMatch}{@render emoteUsageResetRow(true)}{/if}
								{#if modelsMatch}<div class="flex items-center justify-between gap-4 px-4 py-4">
										<div>
											<p class="text-sm font-medium">Translation models</p>
											<p class="text-muted-foreground mt-1 text-sm">
												Download and manage local language models.
											</p>
										</div>
										<Button
											variant="outline"
											size="sm"
											onclick={() => openTranslationAdvanced('models')}
											data-open-translation-models
										>
											Open translation models
										</Button>
									</div>{/if}
							</div>
						{:else}<p class="text-muted-foreground rounded-lg border px-4 py-8 text-center text-sm">
								No settings match “{query.trim()}”.
							</p>{/if}
						{#if translationSession}<TranslationSettings
								session={translationSession}
								onadvanced={() => openTranslationAdvanced('top')}
								statusOnly
							/>{/if}
					{:else if selected === 'translation'}
						{#if advanced}
							{#if extraControls.length > 0}<div class="divide-y overflow-hidden rounded-lg border">
									{#each extraControls as control (control.id)}<SettingRow {control} />{/each}
								</div>{/if}
							{#if translationSession}<TranslationModels
									session={translationSession}
									target={settingsState.value.translation.target_language}
								/>{/if}
						{:else}
							<TranslationSettings
								session={translationSession}
								onadvanced={() => openTranslationAdvanced('top')}
							/>
						{/if}
					{:else}
						{#each basicSections as section (section.title ?? 'default')}
							<div class="flex flex-col gap-2" data-settings-section={section.title}>
								{#if section.title}<h3 class="text-muted-foreground text-xs font-medium">
										{section.title}
									</h3>{/if}
								<div class="divide-y overflow-hidden rounded-lg border">
									{#each section.controls as control (control.id)}<SettingRow {control} />{/each}
									{#if selected === 'chat' && section.title === 'Chat history'}
										<ChatHistoryStorageSetting />
									{/if}
									{#if selected === 'app' && section.title === 'Diagnostics & activity'}
										<div
											class="bg-background flex min-w-0 flex-col gap-3 px-4 py-4 @min-[480px]/settings:flex-row @min-[480px]/settings:items-center @min-[480px]/settings:justify-between @min-[480px]/settings:gap-6"
											data-setting-action="background-activity"
										>
											<div class="min-w-0 flex-1">
												<div class="text-sm font-medium">Background activity</div>
												<p class="text-muted-foreground mt-1 text-[13px] leading-relaxed">
													Check live refresh status, view recent connection issues, and retry paused
													requests.
												</p>
											</div>
											<div
												class="shrink-0 @min-[480px]/settings:flex @min-[480px]/settings:max-w-[55%] @min-[480px]/settings:flex-col @min-[480px]/settings:items-end"
											>
												<Button
													variant="outline"
													size="sm"
													class="h-8 shrink-0 px-3 text-xs"
													onclick={(event) => network?.show(event.currentTarget)}
													data-open-background-activity
												>
													View activity
												</Button>
											</div>
										</div>
									{/if}
								</div>
							</div>
						{/each}
						{#if selected === 'app'}
							<div class="flex flex-col gap-2" data-settings-section="Account & permissions">
								<h3 class="text-muted-foreground text-xs font-medium">Account & permissions</h3>
								<div class="divide-y overflow-hidden rounded-lg border">
									<AccountPermissionsSetting />
								</div>
							</div>
						{/if}
						{#if extraControls.length > 0}
							<Button
								variant="ghost"
								size="sm"
								class="text-muted-foreground self-start px-0 hover:bg-transparent"
								aria-expanded={more[selected]}
								aria-controls={`settings-more-${selected}`}
								onclick={() => {
									more[selected] = !more[selected];
								}}
							>
								{#if more[selected]}<ChevronDown />{:else}<ChevronRight />{/if}
								{selected === 'app'
									? more.app
										? 'Hide advanced settings'
										: 'Advanced'
									: more[selected]
										? 'Hide extra options'
										: `More options (${extraControls.length})`}
							</Button>
							{#if more[selected]}<div
									id={`settings-more-${selected}`}
									class="divide-y overflow-hidden rounded-lg border"
								>
									{#each extraControls as control (control.id)}<SettingRow {control} />{/each}
									{#if selected === 'emotes'}{@render emoteUsageResetRow(false)}{/if}
								</div>{/if}
						{/if}
					{/if}
				{/key}
			</div>
		</section>
	</div>
</div>

<AlertDialog.Root bind:open={resetOpen}>
	<AlertDialog.Portal>
		<AlertDialog.Overlay class="fixed inset-0 z-50 bg-black/50" />
		<AlertDialog.Content
			class="bg-background fixed top-1/2 left-1/2 z-50 w-[calc(100%-2rem)] max-w-md -translate-x-1/2 -translate-y-1/2 rounded-lg border p-6 shadow-lg"
		>
			<AlertDialog.Title class="text-lg font-semibold">Reset {resetLabel}?</AlertDialog.Title>
			<AlertDialog.Description class="text-muted-foreground mt-2 text-sm leading-relaxed">
				{resetTarget === 'all'
					? 'Restore Chat, Notifications, Emotes, Translation, and App preferences to their defaults. Saved chat history, model files, and downloads will be kept.'
					: resetTarget === 'chat'
						? 'Restore Chat preferences to their defaults. Saved chat history will be kept.'
						: `Restore ${SETTINGS_CATEGORIES.find((item) => item.id === resetTarget)!.label} preferences to their defaults.`}
				Changes save automatically.
			</AlertDialog.Description>
			<div class="mt-6 flex justify-end gap-2">
				<AlertDialog.Cancel class={buttonVariants({ variant: 'outline', size: 'sm' })}>
					Cancel
				</AlertDialog.Cancel>
				<AlertDialog.Action class={buttonVariants({ size: 'sm' })} onclick={reset}>
					Reset to defaults
				</AlertDialog.Action>
			</div>
		</AlertDialog.Content>
	</AlertDialog.Portal>
</AlertDialog.Root>

<AlertDialog.Root bind:open={resetEmoteUsageOpen}>
	<AlertDialog.Portal>
		<AlertDialog.Overlay class="fixed inset-0 z-50 bg-black/50" />
		<AlertDialog.Content
			class="bg-background fixed top-1/2 left-1/2 z-50 w-[calc(100%-2rem)] max-w-md -translate-x-1/2 -translate-y-1/2 rounded-lg border p-6 shadow-lg"
			data-reset-emote-usage-dialog
		>
			<AlertDialog.Title class="text-lg font-semibold">
				Reset emote usage history?
			</AlertDialog.Title>
			<AlertDialog.Description class="text-muted-foreground mt-2 text-sm leading-relaxed">
				Clear saved emote usage counts for this account. Your emote settings and provider
				preferences will be kept.
			</AlertDialog.Description>
			<div class="mt-6 flex justify-end gap-2">
				<AlertDialog.Cancel class={buttonVariants({ variant: 'outline', size: 'sm' })}>
					Cancel
				</AlertDialog.Cancel>
				<AlertDialog.Action class={buttonVariants({ size: 'sm' })} onclick={resetEmoteUsage}>
					Reset usage history
				</AlertDialog.Action>
			</div>
		</AlertDialog.Content>
	</AlertDialog.Portal>
</AlertDialog.Root>

<style>
	.settings-shell {
		container: settings / inline-size;
	}
	@container settings (min-width: 640px) {
		.settings-layout {
			flex-direction: row;
		}
		.settings-navigation {
			width: 220px;
			border-bottom: 0;
			border-right-width: 1px;
		}
		.settings-categories {
			flex-direction: column;
		}
	}
</style>
