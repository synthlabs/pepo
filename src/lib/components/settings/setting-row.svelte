<script lang="ts">
	import { getContext, untrack } from 'svelte';
	import { TRANSLATION_CONTEXT, type TranslationSession } from '#lib/translation/session.svelte.ts';
	import { AlertDialog, Switch } from 'bits-ui';
	import BackgroundCollectionSetting from './background-collection-setting.svelte';
	import ChatEngineStatus from './chat-engine-status.svelte';
	import GoLiveChannelsSetting from './go-live-channels-setting.svelte';
	import ArrowUp from '@lucide/svelte/icons/arrow-up';
	import ArrowDown from '@lucide/svelte/icons/arrow-down';
	import Info from '@lucide/svelte/icons/info';
	import { Button, buttonVariants } from '#lib/components/ui/button/index.ts';
	import * as Popover from '#lib/components/ui/popover/index.ts';
	import {
		controlValue,
		controlUpdate,
		validateControlInput,
		PROVIDER_LABELS,
		SETTINGS_CATEGORIES,
		type SettingControl
	} from '#lib/settings/controls.ts';
	import { desktopNotificationController } from '#lib/settings/desktop-notifications.svelte.ts';
	import {
		getNormalizedAppSettings,
		settingsState,
		updateAppSettings
	} from '#lib/stores/settings.svelte.ts';

	let {
		control,
		showCategory = false,
		translationSession = getContext<TranslationSession | undefined>(TRANSLATION_CONTEXT)
	}: {
		control: SettingControl;
		showCategory?: boolean;
		translationSession?: TranslationSession;
	} = $props();
	let settings = $derived(getNormalizedAppSettings());
	let value = $derived(
		control.kind === 'provider-order' ||
			control.kind === 'go-live-channels' ||
			control.kind === 'background-collection'
			? ''
			: controlValue(settings, control)
	);
	let id = $derived(`setting-${control.id.replaceAll('.', '-')}`);
	let input = $state('');
	let editing = $state(false);
	let error = $state('');
	let disableUsageTrackingOpen = $state(false);
	const emoteSortDisabledByTracking = $derived(
		control.id === 'emotes.search_sort_order' && !settings.emotes.track_usage
	);
	const desktopNotificationPreference = $derived(control.id === 'notifications.desktop_enabled');
	const desktopSoundPreference = $derived(control.id === 'notifications.sound_enabled');
	const notificationStatusActive = $derived(
		(desktopNotificationPreference && value === true) ||
			(desktopSoundPreference && value === true && settings.notifications.desktop_enabled)
	);
	const notificationStatus = $derived(desktopNotificationController.status);
	const notificationError = $derived(desktopNotificationController.error);
	const notificationPermission = $derived(notificationStatus?.permission);
	const notificationSoundBlocked = $derived(
		Boolean(
			notificationStatus?.sound_disabled &&
			settings.notifications.sound_enabled &&
			(notificationPermission === 'available' || notificationPermission === 'quiet')
		)
	);
	const notificationPermissionNote = $derived(
		desktopNotificationPreference
			? notificationPermission === 'blocked'
				? 'Allow notifications for Pepo in macOS Notifications settings.'
				: notificationPermission === 'quiet' && notificationSoundBlocked
					? 'Pepo can send to Notification Center. Enable banners and notification sounds in macOS Notifications settings.'
					: notificationPermission === 'quiet'
						? 'Pepo can send to Notification Center. Enable banners in macOS Notifications settings for desktop alerts.'
						: notificationPermission === 'available' && notificationSoundBlocked
							? 'Allow notification sounds for Pepo in macOS Notifications settings.'
							: notificationPermission === 'permission_needed' && !notificationError
								? 'Turn desktop notifications off and back on to request permission.'
								: ''
			: notificationSoundBlocked
				? 'Allow notification sounds for Pepo in macOS Notifications settings.'
				: ''
	);
	const notificationShowSettingsLink = $derived(
		desktopNotificationPreference
			? notificationPermission === 'blocked' ||
					notificationPermission === 'quiet' ||
					notificationSoundBlocked
			: notificationSoundBlocked
	);
	const translationPreference = $derived(
		control.id === 'translation.enabled' || control.id === 'translation.target_language'
	);
	const translationBusy = $derived(
		translationPreference &&
			Boolean(
				translationSession?.setupTarget ||
				translationSession?.snapshot.pending ||
				(translationSession?.snapshot.installation &&
					!translationSession.snapshot.installation.finished)
			)
	);
	const disabled = $derived(
		!settingsState.ready ||
			emoteSortDisabledByTracking ||
			(translationPreference &&
				(!translationSession ||
					(translationBusy && !(control.id === 'translation.enabled' && value))))
	);
	const topAlign = $derived(
		control.kind === 'provider-order' ||
			control.id === 'chat.background_collection' ||
			emoteSortDisabledByTracking ||
			notificationStatusActive
	);

	$effect(() => {
		const current = String(value);
		if (!editing) {
			input = current;
			error = '';
		}
	});

	$effect(() => {
		if (!settingsState.ready || !notificationStatusActive) return;
		return untrack(() => desktopNotificationController.acquire());
	});

	function openDesktopNotificationSettings() {
		void desktopNotificationController.openSettings();
	}

	async function update(next: string | number | boolean) {
		if (control.id === 'emotes.track_usage' && next === false && value === true) {
			disableUsageTrackingOpen = true;
			return;
		}
		if (desktopNotificationPreference) {
			if (next === value) return;
			await desktopNotificationController.setEnabled(next === true, () =>
				updateAppSettings(controlUpdate(control, next))
			);
			return;
		}
		if (translationPreference) {
			if (!translationSession) return;
			if (control.id === 'translation.enabled' && next === false) translationSession.abandonSetup();
			else if (control.id === 'translation.enabled' || settings.translation.enabled) {
				const previous = { ...settings.translation };
				const target =
					control.id === 'translation.target_language' ? String(next) : previous.target_language;
				if (
					!(await translationSession.prepareTarget(
						target,
						control.id === 'translation.enabled' ? 'enable' : 'language'
					))
				)
					return;
				const current = getNormalizedAppSettings().translation;
				if (
					current.enabled !== previous.enabled ||
					current.target_language !== previous.target_language
				)
					return;
			}
		}
		await updateAppSettings(controlUpdate(control, next));
	}

	function confirmDisableUsageTracking() {
		disableUsageTrackingOpen = false;
		void updateAppSettings(controlUpdate(control, false));
	}

	function commit() {
		if (!editing || !settingsState.ready) return;
		const parsed = validateControlInput(control, input);
		if (parsed.error !== undefined) {
			error = parsed.error;
			return;
		}
		editing = false;
		error = '';
		input = String(parsed.value);
		if (parsed.value !== value) update(parsed.value);
	}

	function moveProvider(index: number, direction: number) {
		const id = settings.emotes.providers[index].id;
		void updateAppSettings((current) => {
			const providers = current.emotes.providers.map((provider) => ({ ...provider }));
			const position = providers.findIndex((provider) => provider.id === id);
			const next = position + direction;
			if (position < 0 || next < 0 || next >= providers.length) return {};
			[providers[position], providers[next]] = [providers[next], providers[position]];
			return { emotes: { providers } };
		});
	}
</script>

{#snippet labelRow()}
	<div class="flex items-center gap-1.5">
		<div id={`${id}-label`} class="text-sm font-medium">{control.label}</div>
		{#if control.info}
			<Popover.Root>
				<Popover.Trigger
					type="button"
					class="text-muted-foreground hover:text-foreground focus-visible:ring-ring focus-visible:ring-offset-background inline-flex size-5 shrink-0 cursor-pointer items-center justify-center rounded-sm transition-colors outline-none focus-visible:ring-2 focus-visible:ring-offset-2"
					aria-label={`More info about ${control.label}`}
					data-setting-info-trigger={control.id}
				>
					<Info class="size-3.5" aria-hidden="true" />
				</Popover.Trigger>
				<Popover.Content
					side="top"
					align="start"
					sideOffset={6}
					class="border-border bg-popover text-popover-foreground w-72 max-w-[calc(100vw-2rem)] rounded-md border px-3 py-2.5 text-xs leading-relaxed shadow-md ring-0"
					data-setting-info-popover={control.id}
				>
					{control.info}
				</Popover.Content>
			</Popover.Root>
		{/if}
	</div>
{/snippet}

{#if control.kind === 'go-live-channels'}
	<div class="bg-background flex min-w-0 flex-col gap-3 px-4 py-4" data-setting-row={control.id}>
		<div class="min-w-0">
			{#if showCategory}<p class="text-muted-foreground mb-1 text-xs">
					{SETTINGS_CATEGORIES.find((category) => category.id === control.category)?.label}
				</p>{/if}
			{@render labelRow()}
			<p id={`${id}-description`} class="text-muted-foreground mt-1 text-[13px] leading-relaxed">
				{control.description}
			</p>
		</div>
		<GoLiveChannelsSetting {id} />
	</div>
{:else}
	<div
		class={[
			'bg-background flex min-w-0 flex-col gap-3 px-4 py-4 @min-[480px]/settings:flex-row @min-[480px]/settings:justify-between @min-[480px]/settings:gap-6',
			topAlign ? '@min-[480px]/settings:items-start' : '@min-[480px]/settings:items-center'
		]}
		data-setting-row={control.id}
	>
		<div class="min-w-0 flex-1">
			{#if showCategory}<p class="text-muted-foreground mb-1 text-xs">
					{SETTINGS_CATEGORIES.find((category) => category.id === control.category)?.label}
				</p>{/if}
			{@render labelRow()}
			<p id={`${id}-description`} class="text-muted-foreground mt-1 text-[13px] leading-relaxed">
				{control.description}
			</p>
			{#if emoteSortDisabledByTracking}
				<p
					class="text-muted-foreground mt-2 text-[13px] leading-relaxed"
					data-emote-sort-tracking-note
				>
					Emote usage tracking is off in More options; results currently use default order.
				</p>
			{/if}
			{#if control.id === 'chat.background_collection'}<ChatEngineStatus />{/if}
			{#if notificationStatusActive}
				<div aria-live="polite">
					{#if notificationPermissionNote}
						<p class="text-muted-foreground mt-2 text-[13px] leading-relaxed">
							{notificationPermissionNote}
						</p>
					{/if}
					{#if notificationError}<p class="text-destructive mt-2 text-[13px]">
							{notificationError}
						</p>{/if}
				</div>
				{#if notificationShowSettingsLink}
					<Button
						variant="link"
						size="sm"
						class="h-auto px-0 py-2"
						onclick={openDesktopNotificationSettings}
					>
						Open Notification Settings
					</Button>
				{/if}
			{/if}
		</div>
		<div
			class="shrink-0 @min-[480px]/settings:flex @min-[480px]/settings:max-w-[55%] @min-[480px]/settings:flex-col @min-[480px]/settings:items-end"
		>
			{#if control.kind === 'toggle' || control.kind === 'provider'}
				<Switch.Root
					{id}
					bind:checked={() => Boolean(value), (next) => void update(next)}
					{disabled}
					aria-labelledby={`${id}-label`}
					aria-describedby={`${id}-description`}
					class="bg-input data-[state=checked]:bg-primary focus-visible:ring-ring inline-flex h-5 w-9 shrink-0 cursor-pointer items-center rounded-full border-2 border-transparent transition-colors outline-none focus-visible:ring-2 focus-visible:ring-offset-2 disabled:cursor-not-allowed disabled:opacity-50"
				>
					<Switch.Thumb
						class="pointer-events-none block size-4 rounded-full bg-white shadow-sm transition-transform data-[state=checked]:translate-x-4"
					/>
				</Switch.Root>
			{:else if control.kind === 'segmented'}
				<div
					class="bg-muted inline-flex gap-1 rounded-md border p-1"
					role="group"
					aria-labelledby={`${id}-label`}
					aria-describedby={`${id}-description`}
				>
					{#each control.options ?? [] as option (option.value)}
						<Button
							variant={value === option.value ? 'outline' : 'ghost'}
							size="sm"
							class="h-7 px-2.5 text-xs"
							aria-pressed={value === option.value}
							disabled={!settingsState.ready}
							onclick={() => update(option.value)}
						>
							{option.label}
						</Button>
					{/each}
				</div>
			{:else if control.kind === 'background-collection'}
				<BackgroundCollectionSetting {id} />
			{:else if control.kind === 'select'}
				<select
					{id}
					value={String(value)}
					onchange={(event) => {
						const next = event.currentTarget.value;
						if (translationPreference) event.currentTarget.value = String(value);
						void update(next);
					}}
					{disabled}
					aria-labelledby={`${id}-label`}
					aria-describedby={`${id}-description`}
					class="border-input bg-background focus-visible:ring-ring focus-visible:ring-offset-background h-8 w-56 max-w-full rounded-md border px-2 text-sm outline-none focus-visible:ring-2 focus-visible:ring-offset-2 disabled:opacity-50"
				>
					{#each control.options ?? [] as option (option.value)}<option value={option.value}>
							{option.label}
						</option>{/each}
				</select>
			{:else if control.kind === 'provider-order'}
				<ol
					aria-labelledby={`${id}-label`}
					aria-describedby={`${id}-description`}
					class="flex flex-col gap-1"
				>
					{#each settings.emotes.providers as provider, index (provider.id)}
						<li class="flex items-center gap-1" data-provider-priority={provider.id}>
							<span class="text-muted-foreground w-4 text-xs tabular-nums">{index + 1}</span>
							<span class="min-w-16 flex-1 text-sm">{PROVIDER_LABELS[provider.id]}</span>
							<Button
								variant="ghost"
								size="icon"
								class="size-7"
								aria-label={`Move ${PROVIDER_LABELS[provider.id]} up`}
								disabled={!settingsState.ready || index === 0}
								onclick={() => moveProvider(index, -1)}
							>
								<ArrowUp />
							</Button>
							<Button
								variant="ghost"
								size="icon"
								class="size-7"
								aria-label={`Move ${PROVIDER_LABELS[provider.id]} down`}
								disabled={!settingsState.ready || index === settings.emotes.providers.length - 1}
								onclick={() => moveProvider(index, 1)}
							>
								<ArrowDown />
							</Button>
						</li>
					{/each}
				</ol>
			{:else}
				<div
					class="border-input bg-background focus-within:ring-ring focus-within:ring-offset-background flex h-8 w-40 max-w-full items-center gap-2 rounded-md border px-2.5 text-sm transition-colors focus-within:ring-2 focus-within:ring-offset-2 has-[:disabled]:cursor-not-allowed has-[:disabled]:opacity-50"
					data-setting-input-box
				>
					<input
						{id}
						type={control.kind === 'number' ? 'number' : 'text'}
						value={input}
						min={control.kind === 'number' ? 1 : undefined}
						max={control.kind === 'number' ? (control.max ?? Number.MAX_SAFE_INTEGER) : undefined}
						step={control.kind === 'number' ? 1 : undefined}
						class="placeholder:text-muted-foreground min-w-0 flex-1 [appearance:textfield] bg-transparent text-sm tabular-nums outline-none disabled:cursor-not-allowed [&::-webkit-inner-spin-button]:appearance-none [&::-webkit-outer-spin-button]:appearance-none"
						disabled={!settingsState.ready}
						aria-labelledby={`${id}-label`}
						aria-describedby={`${id}-description${error ? ` ${id}-error` : ''}`}
						aria-invalid={error ? true : undefined}
						oninput={(event) => {
							input = event.currentTarget.value;
							editing = true;
							error = '';
						}}
						onblur={commit}
						onkeydown={(event) => {
							if (event.key === 'Enter') {
								event.preventDefault();
								commit();
							}
						}}
					/>
					{#if control.unit}<span
							class="text-muted-foreground pointer-events-none shrink-0 text-xs select-none"
							data-setting-input-unit
						>
							{control.unit}
						</span>{/if}
				</div>
				{#if error}<p
						id={`${id}-error`}
						class="text-destructive mt-1 max-w-56 text-xs @min-[480px]/settings:text-right"
						role="alert"
					>
						{error}
					</p>{/if}
			{/if}
		</div>
	</div>
{/if}

{#if control.id === 'emotes.track_usage'}
	<AlertDialog.Root bind:open={disableUsageTrackingOpen}>
		<AlertDialog.Portal>
			<AlertDialog.Overlay class="fixed inset-0 z-50 bg-black/50" />
			<AlertDialog.Content
				class="bg-background fixed top-1/2 left-1/2 z-50 w-[calc(100%-2rem)] max-w-md -translate-x-1/2 -translate-y-1/2 rounded-lg border p-6 shadow-lg"
				data-disable-emote-usage-dialog
			>
				<AlertDialog.Title class="text-lg font-semibold">
					Turn off emote usage tracking?
				</AlertDialog.Title>
				<AlertDialog.Description class="text-muted-foreground mt-2 text-sm leading-relaxed">
					Pepo will stop counting sent emotes, sort suggestions in default order, and delete saved
					emote usage counts from disk.
				</AlertDialog.Description>
				<div class="mt-6 flex justify-end gap-2">
					<AlertDialog.Cancel class={buttonVariants({ variant: 'outline', size: 'sm' })}>
						Cancel
					</AlertDialog.Cancel>
					<AlertDialog.Action
						class={buttonVariants({ size: 'sm' })}
						onclick={confirmDisableUsageTracking}
					>
						Turn off & delete
					</AlertDialog.Action>
				</div>
			</AlertDialog.Content>
		</AlertDialog.Portal>
	</AlertDialog.Root>
{/if}
