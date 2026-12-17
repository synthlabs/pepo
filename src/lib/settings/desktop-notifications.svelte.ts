import { commands, type DesktopNotificationStatus } from '#lib/bindings.ts';

class DesktopNotificationController {
	status = $state<DesktopNotificationStatus | undefined>(undefined);
	error = $state('');

	private activeCount = 0;
	private enabling = false;
	private permissionCheck = 0;
	private updateRevision = 0;
	private focusListenerAttached = false;

	private readonly handleFocus = () => {
		if (!this.enabling && this.activeCount > 0) {
			void this.checkPermission(false);
		}
	};

	acquire(): () => void {
		const wasIdle = this.activeCount === 0;
		this.activeCount += 1;
		if (!this.focusListenerAttached) {
			window.addEventListener('focus', this.handleFocus);
			this.focusListenerAttached = true;
		}
		if (wasIdle && !this.enabling) {
			void this.checkPermission(false);
		}
		return () => {
			this.activeCount = Math.max(0, this.activeCount - 1);
			if (this.activeCount === 0) {
				this.permissionCheck += 1;
				this.status = undefined;
				if (!this.enabling) this.error = '';
				if (this.focusListenerAttached) {
					window.removeEventListener('focus', this.handleFocus);
					this.focusListenerAttached = false;
				}
			}
		};
	}

	async setEnabled(next: boolean, save: () => Promise<boolean>): Promise<void> {
		const revision = ++this.updateRevision;
		this.permissionCheck += 1;
		this.enabling = next;
		this.error = '';
		this.status = undefined;
		const saved = await save();
		if (revision !== this.updateRevision) return;
		if (saved && next) {
			await this.checkPermission(true);
		}
		if (revision === this.updateRevision) {
			this.enabling = false;
		}
	}

	async checkPermission(sendConfirmation: boolean): Promise<void> {
		const check = ++this.permissionCheck;
		try {
			const result = await commands.desktopNotificationPermission(sendConfirmation);
			if (check !== this.permissionCheck || this.activeCount === 0) return;
			if (result.status === 'ok') {
				if (result.data.permission !== 'skipped') {
					this.status = result.data;
				}
			} else if (sendConfirmation) {
				this.error = result.error;
			}
		} catch {
			if (sendConfirmation && check === this.permissionCheck && this.activeCount > 0) {
				this.error = 'Could not send the test notification.';
			}
		}
	}

	async openSettings(): Promise<void> {
		try {
			const result = await commands.openDesktopNotificationSettings();
			this.error = result.status === 'error' ? result.error : '';
		} catch {
			this.error = 'Open System Settings and select Notifications.';
		}
	}
}

export const desktopNotificationController = new DesktopNotificationController();
