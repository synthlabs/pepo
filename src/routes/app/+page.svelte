<script lang="ts">
	import { onMount } from 'svelte';
	import {
		consumeLoginHandoff,
		GOOSE_MOVE_DURATION_MS,
		GOOSE_MOVE_EASING,
		HANDOFF_CHECK_FADE_MS,
		type LoginHandoffRect
	} from '$lib/auth-transition';

	const prefersReducedMotion =
		typeof window !== 'undefined' && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
	const initialHandoff =
		typeof window !== 'undefined' && !prefersReducedMotion ? consumeLoginHandoff('logo') : null;

	let logoEl = $state<HTMLImageElement | null>(null);
	let checkEl = $state<SVGSVGElement | null>(null);
	let handoffCheckRect = $state<LoginHandoffRect | null>(initialHandoff?.check ?? null);

	onMount(() => {
		if (!initialHandoff) return;

		const animations: Animation[] = [];

		if (logoEl) {
			const fromRect = initialHandoff.logo;
			const toRect = logoEl.getBoundingClientRect();
			if (toRect.width > 0 && toRect.height > 0) {
				const dx = fromRect.left + fromRect.width / 2 - (toRect.left + toRect.width / 2);
				const dy = fromRect.top + fromRect.height / 2 - (toRect.top + toRect.height / 2);
				const sx = fromRect.width / toRect.width;
				const sy = fromRect.height / toRect.height;

				animations.push(
					logoEl.animate(
						[
							{
								transform: `translate(${dx}px, ${dy}px) scale(${sx}, ${sy})`
							},
							{
								transform: 'translate(0px, 0px) scale(1, 1)'
							}
						],
						{
							duration: GOOSE_MOVE_DURATION_MS,
							easing: GOOSE_MOVE_EASING
						}
					)
				);
			}
		}

		if (checkEl) {
			const checkAnimation = checkEl.animate(
				[
					{ opacity: 1, transform: 'scale(1)' },
					{ opacity: 0, transform: 'scale(0.88)' }
				],
				{
					duration: HANDOFF_CHECK_FADE_MS,
					fill: 'forwards',
					easing: 'ease-out'
				}
			);
			animations.push(checkAnimation);
			void checkAnimation.finished
				.then(() => {
					handoffCheckRect = null;
				})
				.catch(() => {
					// Cancelled on unmount.
				});
		}

		return () => {
			for (const animation of animations) {
				animation.cancel();
			}
		};
	});
</script>

<div class="flex h-full w-full flex-col items-center justify-center">
	<img
		bind:this={logoEl}
		class="size-24 -translate-x-[2.5%] select-none"
		alt="The project logo"
		src="/pepo.png"
		draggable="false"
	/>
</div>

{#if handoffCheckRect}
	<svg
		bind:this={checkEl}
		viewBox="0 0 24 24"
		fill="none"
		stroke="currentColor"
		stroke-width="2.25"
		stroke-linecap="round"
		stroke-linejoin="round"
		class="text-primary pointer-events-none fixed z-20"
		style:left="{handoffCheckRect.left}px"
		style:top="{handoffCheckRect.top}px"
		style:width="{handoffCheckRect.width}px"
		style:height="{handoffCheckRect.height}px"
		data-handoff-check
		aria-hidden="true"
	>
		<path d="M20 6 9 17l-5-5" />
	</svg>
{/if}
