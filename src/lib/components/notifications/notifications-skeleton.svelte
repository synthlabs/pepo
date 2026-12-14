<div class="flex h-full min-h-0 w-full flex-col overflow-hidden" data-notifications-skeleton>
	<div class="border-border/45 flex h-12 shrink-0 items-center justify-between border-b px-4">
		<div class="bg-foreground/[0.08] h-3.5 w-24 rounded-sm"></div>
		<div class="flex items-center gap-1">
			<div class="bg-foreground/[0.05] size-6 rounded-md"></div>
			<div class="bg-foreground/[0.05] size-6 rounded-md"></div>
		</div>
	</div>
	<div class="border-border/45 flex shrink-0 items-center justify-between border-b px-3 py-2">
		<div class="flex items-center gap-1.5">
			<div class="bg-foreground/[0.08] h-7 w-12 rounded-md"></div>
			<div class="bg-foreground/[0.045] h-7 w-18 rounded-md"></div>
			<div class="bg-foreground/[0.045] h-7 w-16 rounded-md"></div>
		</div>
		<div class="bg-foreground/[0.045] h-6 w-12 rounded-md"></div>
	</div>
	<div class="divide-border/30 min-h-0 flex-1 divide-y overflow-hidden">
		{#each [0, 1, 2, 3] as row (row)}
			<div class="flex items-start gap-2.5 px-3 py-3">
				<div class="bg-foreground/[0.06] size-8 shrink-0 rounded-full"></div>
				<div class="flex min-w-0 flex-1 flex-col gap-2">
					<div class="flex items-center justify-between gap-2">
						<div class="bg-foreground/[0.08] h-3.5 w-28 rounded-sm"></div>
						<div class="bg-foreground/[0.045] h-3 w-10 rounded-sm"></div>
					</div>
					<div class="bg-foreground/[0.055] h-3 w-full max-w-[92%] rounded-sm"></div>
					<div class="bg-foreground/[0.04] h-3 w-2/3 rounded-sm"></div>
				</div>
			</div>
		{/each}
	</div>
</div>
