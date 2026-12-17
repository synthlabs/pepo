<script lang="ts">
	import type { ChatSettings } from '#lib/bindings.ts';
	import { DEFAULT_APP_SETTINGS } from '#lib/settings.ts';
	import { formatUsername, usernameColor, type UsernameActivation } from '#lib/chat/username.ts';
	import type { UserRef } from '#lib/stores/users.svelte.ts';
	import { cn } from '#lib/utils.ts';

	let {
		user,
		kind,
		originalText,
		channelId,
		channelLogin,
		settings = DEFAULT_APP_SETTINGS.chat,
		onactivate
	}: {
		user: UserRef;
		kind: 'author' | 'mention' | 'system';
		originalText?: string;
		channelId: string;
		channelLogin: string;
		settings?: ChatSettings;
		onactivate?: (target: UsernameActivation) => void;
	} = $props();

	let resolvedName = $derived(user.displayName || user.login);
	let resolvedLogin = $derived(user.login);
	let name = $derived(
		formatUsername(resolvedName, resolvedLogin, settings.show_login_for_different_display_name)
	);
	let label = $derived(
		kind === 'mention'
			? settings.use_display_names_in_mentions
				? `@${name}`
				: (originalText ?? `@${resolvedLogin}`)
			: name
	);
	let renderedColor = $derived(usernameColor(user.color));
</script>

<button
	type="button"
	class={cn(
		'focus-visible:outline-foreground inline cursor-pointer appearance-none border-0 bg-transparent p-0 text-left align-baseline leading-[inherit] text-inherit underline-offset-2 select-text hover:underline focus-visible:rounded-sm focus-visible:underline focus-visible:outline-2 focus-visible:outline-offset-2',
		(kind !== 'mention' || settings.bold_mentions) && 'font-bold'
	)}
	style:color={renderedColor}
	data-chat-username={kind}
	data-user-id={user.userId ?? undefined}
	data-user-login={resolvedLogin}
	data-system-user-id={kind === 'system' ? (user.userId ?? undefined) : undefined}
	onclick={(event) =>
		onactivate?.({
			userId: user.userId,
			login: resolvedLogin,
			displayName: resolvedName,
			channelId,
			channelLogin,
			anchor: event.currentTarget
		})}
>
	{label}
</button>
