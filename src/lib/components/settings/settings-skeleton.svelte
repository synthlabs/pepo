<script lang="ts">
	let { wide = true }: { wide?: boolean } = $props();
</script>

<div
	class="flex h-full min-h-0 w-full flex-col overflow-hidden"
	data-settings-skeleton
	data-skeleton-layout={wide ? 'wide' : 'compact'}
>
	<div class="border-border/45 flex h-12 shrink-0 items-center justify-between border-b px-4">
		<div class="bg-foreground/[0.08] h-3.5 w-16 rounded-sm"></div>
		<div class="bg-foreground/[0.05] size-6 rounded-md"></div>
	</div>
	<div class={['flex min-h-0 flex-1 overflow-hidden', wide ? 'flex-row' : 'flex-col']}>
		<div
			class={[
				'border-border/45 flex shrink-0 flex-col gap-3.5 p-4',
				wide ? 'w-[28%] max-w-[220px] min-w-[72px] border-r' : 'border-b'
			]}
		>
			<div class="border-border/40 bg-foreground/[0.04] h-8 w-full rounded-md border"></div>
			<div class={['flex gap-1.5', wide ? 'flex-col' : 'flex-wrap']}>
				<div class={['bg-foreground/[0.08] h-7 rounded-md', wide ? 'w-full' : 'w-16']}></div>
				<div class={['bg-foreground/[0.045] h-7 rounded-md', wide ? 'w-4/5' : 'w-20']}></div>
				<div class={['bg-foreground/[0.045] h-7 rounded-md', wide ? 'w-3/4' : 'w-16']}></div>
				<div class={['bg-foreground/[0.045] h-7 rounded-md', wide ? 'w-5/6' : 'w-20']}></div>
				<div class={['bg-foreground/[0.045] h-7 rounded-md', wide ? 'w-2/3' : 'w-14']}></div>
			</div>
		</div>
		<div class={['min-h-0 min-w-0 flex-1 overflow-hidden py-6', wide ? 'px-7' : 'px-4']}>
			<div class="mx-auto flex max-w-3xl flex-col gap-5">
				<div class="flex flex-col gap-2">
					<div class="bg-foreground/[0.08] h-5 w-20 rounded-sm"></div>
					<div class="bg-foreground/[0.045] h-3 w-44 max-w-full rounded-sm"></div>
				</div>
				<div class="border-border/40 divide-border/30 divide-y overflow-hidden rounded-lg border">
					{#each [0, 1, 2, 3, 4] as row (row)}
						<div class="flex items-center justify-between gap-4 px-4 py-4">
							<div class="flex min-w-0 flex-1 flex-col gap-2">
								<div class="bg-foreground/[0.07] h-3.5 w-40 max-w-[70%] rounded-sm"></div>
								<div class="bg-foreground/[0.04] h-3 w-64 max-w-[90%] rounded-sm"></div>
							</div>
							<div class="bg-foreground/[0.06] h-5 w-9 shrink-0 rounded-full"></div>
						</div>
					{/each}
				</div>
			</div>
		</div>
	</div>
</div>
