import { commands } from '#lib/bindings.ts';
import { appErrors } from '#lib/errors/controller.ts';
import type { UsernameActivation } from './username';

export async function openUserCard(provider: string, target: UsernameActivation): Promise<void> {
	const { x, y, width, height } = target.anchor.getBoundingClientRect();
	try {
		const result = await commands.openUserCard({
			provider,
			user_id: target.userId,
			login: target.login,
			display_name: target.displayName,
			channel_id: target.channelId,
			channel_login: target.channelLogin,
			anchor: { x, y, width, height }
		});
		if (result.status === 'error') throw result.error;
	} catch (error) {
		appErrors.capture(error, { source: 'user-card.open', title: 'Could not open user card' });
	}
}
