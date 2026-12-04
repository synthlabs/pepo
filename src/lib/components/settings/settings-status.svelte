<script lang="ts">
	import { onDestroy, untrack } from 'svelte';
	import CircleAlert from '@lucide/svelte/icons/circle-alert';
	import LoaderCircle from '@lucide/svelte/icons/loader-circle';
	import * as Tooltip from '$lib/components/ui/tooltip';
	import {
		SettingsStatusController,
		type SettingsStatusPhase
	} from '$lib/settings/status-controller.svelte';
	import { settingsState } from '$lib/stores/settings.svelte';

	const controller = new SettingsStatusController();

	let tooltipOpen = $state(false);
	let displayedPhase = $state<Exclude<SettingsStatusPhase, 'idle'>>('saved');
	let displayedLabel = $state('');
	let politeAnnouncement = $state('');
	let errorAnnouncement = $state('');
	let lastPoliteAnnouncement = '';
	let lastErrorAnnouncement = '';
	let disposed = false;
	let announceToken = 0;

	$effect(() => {
		const snapshot = {
			ready: settingsState.ready,
			saving: settingsState.saving,
			result: settingsState.result,
			saveKind: settingsState.saveKind,
			saveSequence: settingsState.saveSequence
		};
		untrack(() => controller.sync(snapshot));
	});

	$effect(() => {
		const phase = controller.phase;
		const inlineLabel = controller.inlineLabel;
		const detailLabel = controller.detailLabel;
		const confirmCycle = controller.confirmCycle;
		const errorCycle = controller.errorCycle;

		if (phase === 'idle') {
			tooltipOpen = false;
			politeAnnouncement = '';
			errorAnnouncement = '';
			lastPoliteAnnouncement = '';
			lastErrorAnnouncement = '';
			return;
		}

		displayedPhase = phase;
		displayedLabel = inlineLabel;

		if (phase === 'error') {
			politeAnnouncement = '';
			lastPoliteAnnouncement = '';
			const token = ++announceToken;
			if (errorCycle > 1 && lastErrorAnnouncement === detailLabel) {
				errorAnnouncement = '';
				queueMicrotask(() => {
					if (!disposed && token === announceToken) {
						errorAnnouncement = detailLabel;
						lastErrorAnnouncement = detailLabel;
					}
				});
			} else {
				errorAnnouncement = detailLabel;
				lastErrorAnnouncement = detailLabel;
			}
			return;
		}

		errorAnnouncement = '';
		lastErrorAnnouncement = '';
		const token = ++announceToken;
		if (phase === 'saved' && confirmCycle > 1 && lastPoliteAnnouncement === detailLabel) {
			politeAnnouncement = '';
			queueMicrotask(() => {
				if (!disposed && token === announceToken) {
					politeAnnouncement = detailLabel;
					lastPoliteAnnouncement = detailLabel;
				}
			});
		} else {
			politeAnnouncement = detailLabel;
			lastPoliteAnnouncement = detailLabel;
		}
	});

	onDestroy(() => {
		disposed = true;
		announceToken += 1;
		controller.dispose();
	});

	let isLoading = $derived(displayedPhase === 'loading');
	let isSaving = $derived(displayedPhase === 'saving');
	let isSaved = $derived(displayedPhase === 'saved');
	let isError = $derived(displayedPhase === 'error');
</script>

<div
	class="settings-status-slot"
	data-settings-status-slot
	data-open={controller.open}
	data-phase={controller.phase}
	aria-hidden={!controller.open}
>
	<div class="min-w-0 overflow-hidden">
		<div class="flex items-center py-1 pr-1 pl-2.5">
			<Tooltip.Provider delayDuration={0}>
				<Tooltip.Root bind:open={tooltipOpen} disabled={!controller.open}>
					<Tooltip.Trigger disabled={!controller.open}>
						{#snippet child({ props })}
							<button
								{...props}
								type="button"
								aria-label={controller.detailLabel || undefined}
								tabindex={controller.open ? 0 : -1}
								disabled={!controller.open}
								class="text-muted-foreground focus-visible:ring-ring focus-visible:ring-offset-background inline-flex h-6 cursor-default items-center gap-1.5 rounded-sm px-1 text-xs leading-none font-medium whitespace-nowrap outline-hidden focus-visible:ring-2 focus-visible:ring-offset-2 disabled:pointer-events-none"
								data-settings-status
								data-phase={controller.phase}
								data-confirm-cycle={controller.confirmCycle}
							>
								<span class="relative size-3.5 shrink-0" aria-hidden="true">
									<span class="settings-icon-layer text-muted-foreground" data-active={isLoading}>
										<span class="settings-spinner inline-flex">
											<LoaderCircle class="size-3.5" />
										</span>
									</span>
									<span class="settings-icon-layer text-primary" data-active={isSaving}>
										<span class="settings-spinner inline-flex">
											<LoaderCircle class="size-3.5" />
										</span>
									</span>
									<span class="settings-icon-layer text-primary" data-active={isSaved}>
										{#if isSaved}
											{#key controller.confirmCycle}
												<svg
													viewBox="0 0 24 24"
													fill="none"
													stroke="currentColor"
													stroke-width="2.5"
													stroke-linecap="round"
													stroke-linejoin="round"
													class="size-3.5"
												>
													<path class="settings-check-trace" d="M20 6 9 17l-5-5" pathLength="100" />
												</svg>
											{/key}
										{/if}
									</span>
									<span
										class="settings-icon-layer text-red-700 dark:text-red-400"
										data-active={isError}
									>
										<CircleAlert class="size-3.5" />
									</span>
								</span>
								<span
									class={isError ? 'text-red-700 dark:text-red-400' : undefined}
									data-settings-status-label
								>
									{displayedLabel}
								</span>
							</button>
						{/snippet}
					</Tooltip.Trigger>
					{#if controller.detailLabel}
						<Tooltip.Content data-settings-status-tooltip>{controller.detailLabel}</Tooltip.Content>
					{/if}
				</Tooltip.Root>
			</Tooltip.Provider>
		</div>
	</div>
</div>
<span class="sr-only" role="status" aria-live="polite" aria-atomic="true">
	{politeAnnouncement}
</span>
<span class="sr-only" role="alert" aria-live="assertive" aria-atomic="true">
	{errorAnnouncement}
</span>

<style>
	.settings-status-slot {
		display: grid;
		grid-template-columns: 0fr;
		opacity: 0;
		pointer-events: none;
		transition:
			grid-template-columns 220ms cubic-bezier(0.4, 0, 1, 1),
			opacity 160ms ease;
	}

	.settings-status-slot[data-open='true'] {
		grid-template-columns: 1fr;
		opacity: 1;
		pointer-events: auto;
		transition:
			grid-template-columns 360ms cubic-bezier(0.16, 1, 0.3, 1),
			opacity 240ms ease 40ms;
	}

	.settings-icon-layer {
		position: absolute;
		inset: 0;
		display: flex;
		align-items: center;
		justify-content: center;
		opacity: 0;
		transform: scale(0.72);
		transition:
			opacity 240ms ease,
			transform 300ms cubic-bezier(0.16, 1, 0.3, 1);
	}

	.settings-icon-layer[data-active='true'] {
		opacity: 1;
		transform: scale(1);
	}

	.settings-spinner {
		animation: pepo-settings-spin 900ms linear infinite;
	}

	.settings-check-trace {
		stroke-dasharray: 100;
		stroke-dashoffset: 100;
		animation: pepo-settings-check-draw 320ms cubic-bezier(0.16, 1, 0.3, 1) 60ms both;
	}

	@keyframes pepo-settings-spin {
		from {
			transform: rotate(0deg);
		}
		to {
			transform: rotate(360deg);
		}
	}

	@keyframes pepo-settings-check-draw {
		from {
			stroke-dashoffset: 100;
		}
		to {
			stroke-dashoffset: 0;
		}
	}

	@media (prefers-reduced-motion: reduce) {
		.settings-status-slot,
		.settings-status-slot[data-open='true'],
		.settings-icon-layer {
			transition: none;
		}

		.settings-spinner,
		.settings-check-trace {
			animation: none;
		}

		.settings-check-trace {
			stroke-dashoffset: 0;
		}
	}
</style>
