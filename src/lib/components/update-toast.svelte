<script lang="ts">
	import { CircleAlert, ExternalLink, Info, LoaderCircle } from '@lucide/svelte';
	import type { UpdateToastController } from '$lib/updater/controller.svelte';

	interface Props {
		controller: UpdateToastController;
		closeToast?: () => void;
	}

	let { controller }: Props = $props();

	let isAvailable = $derived(controller.phase === 'available');
	let isBusy = $derived(controller.phase === 'downloading' || controller.phase === 'installing');
	let isRestarting = $derived(controller.phase === 'restarting');
	let isError = $derived(controller.phase === 'error');
	let showReleaseNotes = $derived(controller.showReleaseNotes);
	let showProgressTrack = $derived(isBusy || isRestarting);
	let isIndeterminate = $derived(
		controller.phase === 'downloading' && controller.downloadPercent === null
	);
	let progressRatio = $derived.by(() => {
		if (controller.phase === 'downloading') {
			return controller.downloadPercent === null ? 0.35 : controller.downloadPercent / 100;
		}
		if (controller.phase === 'installing') return 1;
		if (controller.phase === 'restarting') return controller.countdownProgress;
		return 0;
	});
</script>

<section
	class="bg-popover text-popover-foreground border-border relative flex w-[min(26rem,calc(100vw-3rem))] items-center gap-3 overflow-hidden rounded-lg border px-3.5 py-3 shadow-lg select-none"
	aria-label="App update"
	data-update-toast
	data-update-phase={controller.phase}
>
	<span class="relative size-4 shrink-0" aria-hidden="true">
		<span class="update-icon-layer text-primary" data-active={isAvailable}>
			<Info class="size-4" />
		</span>
		<span class="update-icon-layer text-primary" data-active={isBusy}>
			<span class="update-spinner inline-flex">
				<LoaderCircle class="size-4" />
			</span>
		</span>
		<span class="update-icon-layer text-primary" data-active={isRestarting}>
			<svg
				viewBox="0 0 24 24"
				fill="none"
				stroke="currentColor"
				stroke-width="2.25"
				stroke-linecap="round"
				stroke-linejoin="round"
				class="size-4"
			>
				<path class="update-check-trace" d="M20 6 9 17l-5-5" pathLength="100" />
			</svg>
		</span>
		<span class="update-icon-layer text-destructive" data-active={isError}>
			<CircleAlert class="size-4" />
		</span>
	</span>

	<div
		class="min-w-0 flex-1 text-[13px] leading-snug font-medium tabular-nums"
		role="status"
		aria-live={isError ? 'assertive' : 'polite'}
		data-update-status
	>
		{controller.statusText}
	</div>

	<div class="flex shrink-0 items-center">
		<div
			class="update-slot-available"
			data-update-slot="available"
			data-open={isAvailable}
			aria-hidden={!isAvailable}
		>
			<div class="flex items-center gap-1.5 overflow-hidden">
				<button
					type="button"
					class="bg-muted text-muted-foreground hover:bg-muted/80 focus-visible:ring-ring inline-flex h-7 cursor-pointer items-center justify-center rounded-md px-2.5 text-xs font-medium whitespace-nowrap transition-colors focus-visible:ring-2 focus-visible:outline-hidden"
					tabindex={isAvailable ? 0 : -1}
					data-update-dismiss
					onclick={() => controller.dismiss()}
				>
					{controller.copy.dismiss}
				</button>
				<button
					type="button"
					class="bg-primary text-primary-foreground hover:bg-primary/90 focus-visible:ring-ring inline-flex h-7 cursor-pointer items-center justify-center rounded-md px-2.5 text-xs font-medium whitespace-nowrap transition-colors focus-visible:ring-2 focus-visible:outline-hidden"
					tabindex={isAvailable ? 0 : -1}
					data-update-action
					onclick={() => void controller.triggerPrimaryAction()}
				>
					{controller.primaryActionLabel}
				</button>
			</div>
		</div>

		<div
			class="update-slot-notes"
			data-update-slot="notes"
			data-open={showReleaseNotes}
			aria-hidden={!showReleaseNotes}
		>
			<div class="flex items-center overflow-hidden">
				<button
					type="button"
					class="border-border bg-secondary text-secondary-foreground hover:bg-accent hover:text-accent-foreground focus-visible:ring-ring inline-flex h-7 cursor-pointer items-center justify-center gap-1 rounded-md border px-2.5 text-xs font-medium whitespace-nowrap transition-colors focus-visible:ring-2 focus-visible:outline-hidden"
					tabindex={showReleaseNotes ? 0 : -1}
					data-update-release-notes
					onclick={() => void controller.openReleaseNotes()}
				>
					<span>{controller.copy.releaseNotes}</span>
					<ExternalLink class="size-3 shrink-0 opacity-80" aria-hidden="true" />
				</button>
			</div>
		</div>
	</div>

	<div
		class="update-progress-track pointer-events-none absolute inset-x-0 bottom-0 h-[2px] overflow-hidden"
		data-active={showProgressTrack}
		data-phase={controller.phase}
		data-indeterminate={isIndeterminate}
		aria-hidden="true"
	>
		<div
			class="update-progress-fill bg-primary h-full w-full"
			style:--update-progress={progressRatio}
		></div>
	</div>
</section>

<style>
	.update-icon-layer {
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

	.update-icon-layer[data-active='true'] {
		opacity: 1;
		transform: scale(1);
	}

	.update-spinner {
		animation: pepo-update-spin 900ms linear infinite;
	}

	.update-check-trace {
		stroke-dasharray: 100;
		stroke-dashoffset: 100;
		transition: stroke-dashoffset 320ms cubic-bezier(0.16, 1, 0.3, 1) 60ms;
	}

	.update-icon-layer[data-active='true'] .update-check-trace {
		stroke-dashoffset: 0;
	}

	.update-slot-available {
		display: grid;
		grid-template-columns: 0fr;
		opacity: 0;
		pointer-events: none;
		transition:
			grid-template-columns 220ms cubic-bezier(0.4, 0, 1, 1),
			opacity 160ms ease;
	}

	.update-slot-available[data-open='true'] {
		grid-template-columns: 1fr;
		opacity: 1;
		pointer-events: auto;
		transition:
			grid-template-columns 360ms cubic-bezier(0.16, 1, 0.3, 1),
			opacity 260ms ease 60ms;
	}

	.update-slot-notes {
		display: grid;
		grid-template-columns: 0fr;
		opacity: 0;
		pointer-events: none;
		transition:
			grid-template-columns 220ms cubic-bezier(0.4, 0, 1, 1),
			opacity 160ms ease;
	}

	.update-slot-notes[data-open='true'] {
		grid-template-columns: 1fr;
		opacity: 1;
		pointer-events: auto;
		transition:
			grid-template-columns 420ms cubic-bezier(0.16, 1, 0.3, 1) 120ms,
			opacity 300ms ease 160ms;
	}

	.update-progress-track {
		background-color: hsl(var(--primary) / 0.14);
		opacity: 0;
		transition: opacity 260ms ease;
	}

	.update-progress-track[data-active='true'] {
		opacity: 1;
		transition: opacity 320ms ease 80ms;
	}

	.update-progress-fill {
		transform-origin: left center;
		transform: scaleX(var(--update-progress, 0));
		transition:
			transform 180ms cubic-bezier(0.16, 1, 0.3, 1),
			opacity 200ms ease;
		will-change: transform;
	}

	.update-progress-track[data-phase='restarting'] .update-progress-fill {
		transition:
			transform 60ms linear,
			opacity 200ms ease;
	}

	.update-progress-track[data-phase='installing'] .update-progress-fill {
		animation: pepo-update-pulse 1.2s ease-in-out infinite;
	}

	.update-progress-track[data-indeterminate='true'] .update-progress-fill {
		animation: pepo-update-indeterminate 1.4s cubic-bezier(0.16, 1, 0.3, 1) infinite;
	}

	@keyframes pepo-update-spin {
		from {
			transform: rotate(0deg);
		}
		to {
			transform: rotate(360deg);
		}
	}

	@keyframes pepo-update-pulse {
		0%,
		100% {
			opacity: 0.45;
		}
		50% {
			opacity: 0.95;
		}
	}

	@keyframes pepo-update-indeterminate {
		0% {
			transform: translateX(-100%) scaleX(0.35);
		}
		100% {
			transform: translateX(300%) scaleX(0.35);
		}
	}

	@media (prefers-reduced-motion: reduce) {
		.update-icon-layer,
		.update-check-trace,
		.update-slot-available,
		.update-slot-available[data-open='true'],
		.update-slot-notes,
		.update-slot-notes[data-open='true'],
		.update-progress-track,
		.update-progress-track[data-active='true'],
		.update-progress-fill,
		.update-progress-track[data-phase='restarting'] .update-progress-fill {
			transition: none;
		}

		.update-check-trace {
			stroke-dashoffset: 0;
		}

		.update-spinner,
		.update-progress-track[data-phase='installing'] .update-progress-fill,
		.update-progress-track[data-indeterminate='true'] .update-progress-fill {
			animation: none;
		}
	}
</style>
