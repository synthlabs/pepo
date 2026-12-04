<script lang="ts">
	import { getContext, untrack } from 'svelte';
	import { commands, type MentionNotificationStatus } from '$lib/bindings';
	import { TRANSLATION_CONTEXT, type TranslationSession } from '$lib/translation/session.svelte';
	import { Switch } from 'bits-ui';
	import ChatEngineStatus from './chat-engine-status.svelte';
	import ArrowUp from '@lucide/svelte/icons/arrow-up';
	import ArrowDown from '@lucide/svelte/icons/arrow-down';
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import {
		controlValue,
		controlUpdate,
		validateControlInput,
		PROVIDER_LABELS,
		SETTINGS_CATEGORIES,
		type SettingControl
	} from '$lib/settings/controls';
	import {
		getNormalizedAppSettings,
		settingsState,
		updateAppSettings
	} from '$lib/stores/settings.svelte';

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
	let value = $derived(control.kind === 'provider-order' ? '' : controlValue(settings, control));
	let id = $derived(`setting-${control.id.replaceAll('.', '-')}`);
	let input = $state('');
	let editing = $state(false);
	let error = $state('');
	const mentionPreference = $derived(control.id === 'chat.desktop_mention_notifications');
	const mentionSoundPreference = $derived(control.id === 'chat.desktop_mention_notification_sound');
	const mentionStatusActive = $derived(
		(mentionPreference && value === true) ||
			(mentionSoundPreference && value === true && settings.chat.desktop_mention_notifications)
	);
	let mentionStatus = $state<MentionNotificationStatus>();
	let mentionError = $state('');
	let mentionUpdate = 0;
	let permissionCheck = 0;
	let enablingMentions = false;
	const mentionPermission = $derived(mentionStatus?.permission);
	const mentionSoundBlocked = $derived(
		Boolean(
			mentionStatus?.sound_disabled &&
			settings.chat.desktop_mention_notification_sound &&
			(mentionPermission === 'available' || mentionPermission === 'quiet')
		)
	);
	const mentionPermissionNote = $derived(
		mentionPreference
			? mentionPermission === 'blocked'
				? 'Allow notifications for Pepo in macOS Notifications settings.'
				: mentionPermission === 'quiet' && mentionSoundBlocked
					? 'Pepo can send to Notification Center. Enable banners and notification sounds in macOS Notifications settings.'
					: mentionPermission === 'quiet'
						? 'Pepo can send to Notification Center. Enable banners in macOS Notifications settings for desktop alerts.'
						: mentionPermission === 'available' && mentionSoundBlocked
							? 'Allow notification sounds for Pepo in macOS Notifications settings.'
							: mentionPermission === 'permission_needed' && !mentionError
								? 'Turn desktop mention notifications off and back on to request permission.'
								: ''
			: mentionSoundBlocked
				? 'Allow notification sounds for Pepo in macOS Notifications settings.'
				: ''
	);
	const mentionShowSettingsLink = $derived(
		mentionPreference
			? mentionPermission === 'blocked' || mentionPermission === 'quiet' || mentionSoundBlocked
			: mentionSoundBlocked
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
			(translationPreference &&
				(!translationSession ||
					(translationBusy && !(control.id === 'translation.enabled' && value))))
	);

	$effect(() => {
		const current = String(value);
		if (!editing) {
			input = current;
			error = '';
		}
	});

	$effect(() => {
		if (!settingsState.ready || !mentionStatusActive) {
			mentionStatus = undefined;
			if (!enablingMentions) mentionError = '';
			return;
		}
		const refreshPermission = () => {
			if (!enablingMentions) void checkMentionPermission(false);
		};
		untrack(refreshPermission);
		window.addEventListener('focus', refreshPermission);
		return () => {
			permissionCheck++;
			window.removeEventListener('focus', refreshPermission);
		};
	});

	async function checkMentionPermission(sendConfirmation: boolean) {
		const check = ++permissionCheck;
		try {
			const result = await commands.mentionNotificationPermission(sendConfirmation);
			if (check !== permissionCheck || !mentionStatusActive) return;
			if (result.status === 'ok') {
				if (result.data.permission !== 'skipped') mentionStatus = result.data;
			} else if (sendConfirmation) {
				mentionError = result.error;
			}
		} catch {
			if (sendConfirmation && check === permissionCheck && mentionStatusActive) {
				mentionError = 'Could not send the test notification.';
			}
		}
	}

	async function openMentionNotificationSettings() {
		try {
			const result = await commands.openMentionNotificationSettings();
			mentionError = result.status === 'error' ? result.error : '';
		} catch {
			mentionError = 'Open System Settings and select Notifications.';
		}
	}

	async function update(next: string | number | boolean) {
		if (mentionPreference) {
			if (next === value) return;
			const revision = ++mentionUpdate;
			permissionCheck++;
			enablingMentions = next === true;
			mentionError = '';
			mentionStatus = undefined;
			const saved = await updateAppSettings(controlUpdate(control, next));
			if (revision !== mentionUpdate) return;
			if (saved && next === true) await checkMentionPermission(true);
			if (revision === mentionUpdate) enablingMentions = false;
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

<div
	class="bg-background flex min-w-0 flex-col gap-3 px-4 py-4 @min-[480px]/settings:flex-row @min-[480px]/settings:items-center @min-[480px]/settings:justify-between @min-[480px]/settings:gap-6"
	data-setting-row={control.id}
>
	<div class="min-w-0 flex-1">
		{#if showCategory}<p class="text-muted-foreground mb-1 text-xs">
				{SETTINGS_CATEGORIES.find((category) => category.id === control.category)?.label}
			</p>{/if}
		<div id={`${id}-label`} class="text-sm font-medium">{control.label}</div>
		<p id={`${id}-description`} class="text-muted-foreground mt-1 text-[13px] leading-relaxed">
			{control.description}
		</p>
		{#if control.id === 'chat.join_mode'}<ChatEngineStatus />{/if}
		{#if mentionStatusActive}
			<div aria-live="polite">
				{#if mentionPermissionNote}
					<p class="text-muted-foreground mt-2 text-[13px] leading-relaxed">
						{mentionPermissionNote}
					</p>
				{/if}
				{#if mentionError}<p class="text-destructive mt-2 text-[13px]">{mentionError}</p>{/if}
			</div>
			{#if mentionShowSettingsLink}
				<Button
					variant="link"
					size="sm"
					class="h-auto px-0 py-2"
					onclick={openMentionNotificationSettings}
				>
					Open Notification Settings
				</Button>
			{/if}
		{/if}
	</div>
	<div class="shrink-0 @min-[480px]/settings:max-w-[55%]">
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
		{:else if control.kind === 'theme'}
			<div
				class="bg-muted inline-flex gap-1 rounded-md border p-1"
				role="group"
				aria-labelledby={`${id}-label`}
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
				class="border-input bg-background focus-visible:ring-ring h-8 max-w-full rounded-md border px-2 text-sm outline-none focus-visible:ring-2 disabled:opacity-50"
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
			<div class="flex items-center gap-2">
				<Input
					{id}
					type={control.kind === 'number' ? 'number' : 'text'}
					value={input}
					min={control.kind === 'number' ? 1 : undefined}
					max={control.kind === 'number' ? (control.max ?? Number.MAX_SAFE_INTEGER) : undefined}
					step={control.kind === 'number' ? 1 : undefined}
					class="h-8 w-28 text-sm"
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
				{#if control.unit}<span class="text-muted-foreground text-xs">{control.unit}</span>{/if}
			</div>
			{#if error}<p id={`${id}-error`} class="text-destructive mt-1 max-w-56 text-xs" role="alert">
					{error}
				</p>{/if}
		{/if}
	</div>
</div>
