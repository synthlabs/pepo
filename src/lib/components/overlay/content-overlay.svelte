<script lang="ts" generics="T extends string = string">
	import { onDestroy, tick, untrack, type Snippet } from 'svelte';
	import ArrowLeft from '@lucide/svelte/icons/arrow-left';
	import X from '@lucide/svelte/icons/x';
	import { Button } from '#lib/components/ui/button/index.ts';
	import * as Tooltip from '#lib/components/ui/tooltip/index.ts';
	import {
		captureElementRect,
		resolveOverlaySizeRect,
		runCardCollapseMorph,
		runCardContentReveal,
		runCardExpandMorph,
		type MorphHandle,
		type MorphRect
	} from '#lib/overlay/card-morph.ts';
	import type { ContentOverlayController } from '#lib/overlay/content-overlay.svelte.ts';

	interface Props {
		controller: ContentOverlayController<T>;
		title: string;
		closeLabel?: string;
		size?: 'full' | 'compact';
		resolvePanelSize?: (panel: T) => 'full' | 'compact';
		scrim?: 'dimmed' | 'transparent';
		headerExtras?: Snippet;
		headerActions?: Snippet;
		children: Snippet;
	}

	let {
		controller,
		title,
		closeLabel,
		size = 'full',
		resolvePanelSize,
		scrim = 'dimmed',
		headerExtras,
		headerActions,
		children
	}: Props = $props();

	let backdropEl = $state<HTMLDivElement | null>(null);
	let scrimEl = $state<HTMLDivElement | null>(null);
	let cardEl = $state<HTMLDivElement | null>(null);
	let innerEl = $state<HTMLDivElement | null>(null);
	let titleEl = $state<HTMLHeadingElement | null>(null);

	let activeMorph: MorphHandle | null = null;
	let transitionToken = 0;

	function cancelMorph() {
		activeMorph?.cancel();
		activeMorph = null;
	}

	export function captureCardRect(): MorphRect | null {
		return captureElementRect(cardEl);
	}

	function focusHeading() {
		titleEl?.focus({ preventScroll: true });
	}

	function isFocusableAvailable(element: HTMLElement): boolean {
		if (
			!element.isConnected ||
			element.hasAttribute('hidden') ||
			element.hasAttribute('disabled') ||
			element.closest('[hidden], [inert]')
		) {
			return false;
		}
		if (typeof element.checkVisibility === 'function') {
			return element.checkVisibility({ checkOpacity: false, checkVisibilityCSS: true });
		}
		return true;
	}

	function hasOpenHigherLayer(): boolean {
		if (typeof document === 'undefined') return false;
		if (
			document.querySelector(
				'[role="alertdialog"][data-state="open"], [role="alertdialog"]:not([data-state]), [role="menu"][data-state="open"], [data-popover-content][data-state="open"], [data-sidebar="sidebar"][data-mobile="true"]'
			)
		) {
			return true;
		}
		for (const dialog of document.querySelectorAll('[role="dialog"][data-state="open"]')) {
			if (!dialog.hasAttribute('data-content-overlay')) return true;
		}
		return false;
	}

	function hasOpenTooltip(): boolean {
		return (
			typeof document !== 'undefined' &&
			Boolean(document.querySelector('[data-tooltip-content][data-state$="open"]'))
		);
	}

	let captureEscapeEvent: KeyboardEvent | null = null;
	let hadHigherLayerOnCapture = false;
	let hadOpenTooltipOnCapture = false;

	function handleWindowKeydownCapture(event: KeyboardEvent) {
		if (event.key !== 'Escape' || !controller.isOpen) return;
		captureEscapeEvent = event;
		hadHigherLayerOnCapture = hasOpenHigherLayer();
		hadOpenTooltipOnCapture = hasOpenTooltip();
	}

	function handleWindowKeydown(event: KeyboardEvent) {
		if (event.key !== 'Escape') return;
		const sameEvent = captureEscapeEvent === event;
		const higherLayerBefore = sameEvent && hadHigherLayerOnCapture;
		const tooltipBefore = sameEvent && hadOpenTooltipOnCapture;
		captureEscapeEvent = null;
		hadHigherLayerOnCapture = false;
		hadOpenTooltipOnCapture = false;

		if (!controller.isOpen) return;
		if (higherLayerBefore || hasOpenHigherLayer()) return;
		// Hover/focus tooltips call preventDefault() on Escape via bits-ui EscapeLayer
		// and can flip data-state="closed" on document before the event bubbles to window.
		if (event.defaultPrevented && !tooltipBefore && !hasOpenTooltip()) return;
		event.preventDefault();
		controller.close();
	}

	$effect(() => {
		const phase = controller.phase;
		const sequence = controller.openSequence;
		const closeSequence = controller.closeSequence;
		void sequence;
		void closeSequence;

		if (phase === 'opening') {
			const token = ++transitionToken;
			const openTransition = controller.openTransition;
			untrack(() => {
				cancelMorph();
				if (openTransition === 'reveal') {
					if (!cardEl || !innerEl) {
						controller.markOpen();
						return;
					}
					activeMorph = runCardContentReveal({
						innerEl,
						onComplete: () => {
							if (token !== transitionToken) return;
							activeMorph = null;
							controller.markOpen();
						}
					});
					return;
				}
				void (async () => {
					await tick();
					if (token !== transitionToken || controller.phase !== 'opening') return;
					if (!cardEl || !innerEl) {
						controller.markOpen();
						return;
					}
					const targetRect = captureElementRect(cardEl);
					activeMorph = runCardExpandMorph({
						cardEl,
						innerEl,
						scrimEl: scrim === 'dimmed' ? scrimEl : null,
						fromRect: controller.sourceRect,
						targetRect,
						onComplete: () => {
							if (token !== transitionToken) return;
							activeMorph = null;
							controller.markOpen();
						}
					});
				})();
			});
			return;
		}

		if (phase === 'closing') {
			const token = ++transitionToken;
			untrack(() => {
				// Capture live animated bounds before releasing any active morph lock.
				const fromRect = captureElementRect(cardEl);
				cancelMorph();
				if (!cardEl || !innerEl) {
					controller.finishClose();
					return;
				}
				const returningPanel = controller.returningToPanel;
				const returnTargetRect =
					controller.returningToExternal !== null
						? controller.resolveReturnTargetRect()
						: returningPanel !== null
							? resolveOverlaySizeRect({
									size: resolvePanelSize?.(returningPanel.panel) ?? 'full',
									backdropEl,
									fallbackBox: fromRect
								})
							: null;
				const targetRect =
					returnTargetRect ??
					(controller.resolveCloseTargetRect
						? controller.resolveCloseTargetRect()
						: captureElementRect(controller.closeTargetEl));
				const isHandoff = Boolean(returnTargetRect);
				activeMorph = runCardCollapseMorph({
					cardEl,
					innerEl,
					scrimEl: scrim === 'dimmed' ? scrimEl : null,
					fromRect,
					targetRect,
					handoff: isHandoff,
					onComplete: () => {
						if (token !== transitionToken) return;
						if (!isHandoff) {
							activeMorph = null;
						}
						controller.finishClose();
					}
				});
			});
			return;
		}

		if (phase === 'closed') {
			transitionToken += 1;
			untrack(cancelMorph);
		}
	});

	let lastFocusedSequence = 0;

	$effect(() => {
		const isOpen = controller.phase === 'open';
		const token = controller.focusToken;
		const sequence = controller.openSequence;
		const heading = titleEl;
		void token;
		if (!isOpen || !heading) return;
		untrack(() => {
			const isNewSequence = sequence !== lastFocusedSequence;
			lastFocusedSequence = sequence;
			const pendingSelector = controller.consumePendingOpenFocusSelector();
			if (pendingSelector) {
				const focusPending = () => {
					const target = cardEl?.querySelector<HTMLElement>(pendingSelector);
					if (target && isFocusableAvailable(target)) {
						const scrollTarget = target.closest<HTMLElement>('[data-settings-section]') ?? target;
						scrollTarget.scrollIntoView?.({ block: 'nearest' });
						target.focus({ preventScroll: true });
						return true;
					}
					return false;
				};
				if (focusPending()) return;
				void tick().then(() => {
					if (controller.phase !== 'open' || controller.focusToken !== token) return;
					if (!focusPending()) {
						focusHeading();
					}
				});
				return;
			}
			if (
				!cardEl?.contains(document.activeElement) ||
				(isNewSequence && document.activeElement?.hasAttribute('data-overlay-back'))
			) {
				focusHeading();
			}
		});
	});

	onDestroy(() => {
		transitionToken += 1;
		cancelMorph();
	});

	let resolvedCloseLabel = $derived(closeLabel ?? `Close ${title.toLowerCase()}`);
</script>

<svelte:window onkeydowncapture={handleWindowKeydownCapture} onkeydown={handleWindowKeydown} />

{#if controller.visible}
	<div
		bind:this={backdropEl}
		data-content-overlay-backdrop
		class={[
			'absolute inset-0 z-30 flex p-2 sm:p-3',
			size === 'compact' && 'items-end justify-start',
			controller.phase === 'closing' && 'pointer-events-none'
		]}
	>
		<div
			bind:this={scrimEl}
			data-content-overlay-scrim
			data-overlay-scrim={scrim}
			class={[
				'absolute inset-0',
				scrim === 'dimmed' ? 'bg-black/25 dark:bg-black/45' : 'bg-transparent'
			]}
			aria-hidden="true"
			onclick={() => controller.close()}
		></div>
		<div
			bind:this={cardEl}
			role="dialog"
			aria-modal="false"
			aria-labelledby="content-overlay-title"
			data-content-overlay
			data-overlay-panel={controller.panel}
			data-overlay-size={size}
			data-overlay-state={controller.phase}
			class={[
				'bg-background relative flex min-h-0 min-w-0 flex-col overflow-hidden rounded-lg border shadow-xl',
				size === 'compact'
					? 'h-[min(34rem,100%)] w-full max-w-[23.5rem] sm:w-[23.5rem]'
					: 'h-full w-full'
			]}
		>
			<div bind:this={innerEl} class="relative z-10 flex h-full min-h-0 w-full min-w-0 flex-col">
				<header
					data-overlay-reveal-chrome="header"
					class="flex h-12 min-w-0 shrink-0 items-center overflow-hidden border-b px-4"
				>
					<div
						data-overlay-reveal-motion="header"
						class="flex min-w-0 flex-1 items-center justify-between gap-2"
					>
						<div class="flex min-w-0 items-center gap-1.5">
							{#if controller.canGoBack && controller.backLabel}
								<Tooltip.Provider delayDuration={0}>
									<Tooltip.Root>
										<Tooltip.Trigger onclick={() => controller.goBack()}>
											{#snippet child({ props })}
												<Button
													{...props}
													type="button"
													variant="ghost"
													size="icon"
													class="-ml-2 size-8 shrink-0 [&_svg]:size-4"
													aria-label={controller.backLabel}
													data-overlay-back
												>
													<ArrowLeft aria-hidden="true" />
												</Button>
											{/snippet}
										</Tooltip.Trigger>
										<Tooltip.Content data-overlay-back-tooltip>
											{controller.backLabel}
										</Tooltip.Content>
									</Tooltip.Root>
								</Tooltip.Provider>
							{/if}
							<h1
								bind:this={titleEl}
								id="content-overlay-title"
								tabindex="-1"
								class="shrink-0 text-base font-semibold outline-hidden"
							>
								{title}
							</h1>
							{@render headerExtras?.()}
						</div>
						<div class="flex shrink-0 items-center gap-1">
							{@render headerActions?.()}
							<Tooltip.Provider delayDuration={0}>
								<Tooltip.Root>
									<Tooltip.Trigger onclick={() => controller.close()}>
										{#snippet child({ props })}
											<Button
												{...props}
												variant="ghost"
												size="icon"
												class="size-8 shrink-0 [&_svg]:size-5"
												aria-label={resolvedCloseLabel}
												data-overlay-close
											>
												<X aria-hidden="true" />
											</Button>
										{/snippet}
									</Tooltip.Trigger>
									<Tooltip.Content data-overlay-close-tooltip>Close</Tooltip.Content>
								</Tooltip.Root>
							</Tooltip.Provider>
						</div>
					</div>
				</header>
				<div data-overlay-body class="flex min-h-0 w-full flex-1 overflow-hidden">
					{#key controller.openSequence}
						{@render children()}
					{/key}
				</div>
			</div>
		</div>
	</div>
{/if}
