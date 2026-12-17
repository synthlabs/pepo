import type { NetworkIssue } from '#lib/bindings.ts';
import { summarizeNetworkIssues } from './summary';

export const NETWORK_STATUS_CONTEXT = Symbol('network-status');

export class NetworkStatusController {
	issues: NetworkIssue[] = $state.raw([]);
	visibleIssues: NetworkIssue[] = $state.raw([]);
	open = $state(false);
	summary = $derived(summarizeNetworkIssues(this.visibleIssues));
	private opener: HTMLElement | null = null;

	show(opener: HTMLElement) {
		this.opener = opener;
		this.open = true;
	}
	closeForReport() {
		this.opener = null;
		this.open = false;
	}
	restoreFocus() {
		if (this.opener?.isConnected) this.opener.focus();
		this.opener = null;
	}
}
