<script lang="ts">
	import { onDestroy, untrack } from 'svelte';
	import CircleAlert from '@lucide/svelte/icons/circle-alert';
	import LoaderCircle from '@lucide/svelte/icons/loader-circle';
	import * as Tooltip from '#lib/components/ui/tooltip/index.ts';
	import {
		SettingsStatusController,
		type SettingsStatusPhase
	} from '#lib/settings/status-controller.svelte.ts';
	import { settingsState } from '#lib/stores/settings.svelte.ts';
	import { CheckTrace, IconMorph, IconMorphLayer, MorphSlot } from '$utils/motion';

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

<MorphSlot open={controller.open} data-settings-status-slot data-phase={controller.phase}>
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
							<IconMorph class="size-3.5">
								<IconMorphLayer active={isLoading} class="text-muted-foreground">
									<span class="settings-spinner inline-flex">
										<LoaderCircle class="size-3.5" />
									</span>
								</IconMorphLayer>
								<IconMorphLayer active={isSaving} class="text-primary">
									<span class="settings-spinner inline-flex">
										<LoaderCircle class="size-3.5" />
									</span>
								</IconMorphLayer>
								<IconMorphLayer active={isSaved} class="text-primary">
									{#if isSaved}
										{#key controller.confirmCycle}
											<CheckTrace animate strokeWidth={2.5} class="size-3.5" />
										{/key}
									{/if}
								</IconMorphLayer>
								<IconMorphLayer active={isError} class="text-red-700 dark:text-red-400">
									<CircleAlert class="size-3.5" />
								</IconMorphLayer>
							</IconMorph>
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
</MorphSlot>
<span class="sr-only" role="status" aria-live="polite" aria-atomic="true">
	{politeAnnouncement}
</span>
<span class="sr-only" role="alert" aria-live="assertive" aria-atomic="true">
	{errorAnnouncement}
</span>

<style>
	.settings-spinner {
		animation: pepo-settings-spin 900ms linear infinite;
	}

	@keyframes pepo-settings-spin {
		from {
			transform: rotate(0deg);
		}
		to {
			transform: rotate(360deg);
		}
	}

	:global(html[data-reduce-motion='true']) .settings-spinner {
		animation: none;
	}

	@media (prefers-reduced-motion: reduce) {
		:global(html:not([data-reduce-motion='false'])) .settings-spinner {
			animation: none;
		}
	}
</style>
