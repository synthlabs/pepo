<script lang="ts">
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import type { BackgroundChatCollection } from '#lib/bindings.ts';
	import * as DropdownMenu from '#lib/components/ui/dropdown-menu/index.ts';
	import {
		BACKGROUND_CHAT_COLLECTION_ORDER,
		normalizeBackgroundCollection
	} from '#lib/settings.ts';
	import {
		getNormalizedAppSettings,
		settingsState,
		updateAppSettings
	} from '#lib/stores/settings.svelte.ts';

	const CATEGORY_OPTIONS: readonly { value: BackgroundChatCollection; label: string }[] = [
		{ value: 'recent', label: 'Recent' },
		{ value: 'live', label: 'Live' },
		{ value: 'offline', label: 'Offline' }
	];

	let { id }: { id: string } = $props();

	let selected = $derived(getNormalizedAppSettings().chat.background_collection);
	let selectedSet = $derived(new Set(selected));
	let allSelected = $derived(selected.length === BACKGROUND_CHAT_COLLECTION_ORDER.length);
	let someSelected = $derived(selected.length > 0 && !allSelected);
	let summary = $derived.by(() => {
		if (allSelected) return 'All';
		if (selected.length === 0) return 'Open only';
		const labels = CATEGORY_OPTIONS.filter((option) => selectedSet.has(option.value)).map(
			(option) => option.label
		);
		return ['Open', ...labels].join(', ');
	});

	function setCategories(next: BackgroundChatCollection[]) {
		if (!settingsState.ready) return;
		const normalized = normalizeBackgroundCollection(next);
		void updateAppSettings({
			chat: { background_collection: normalized }
		});
	}

	function toggleAll() {
		setCategories(allSelected ? [] : [...BACKGROUND_CHAT_COLLECTION_ORDER]);
	}

	function toggleCategory(category: BackgroundChatCollection) {
		const next = selectedSet.has(category)
			? selected.filter((item) => item !== category)
			: [...selected, category];
		setCategories(next);
	}
</script>

<DropdownMenu.Root>
	<DropdownMenu.Trigger
		{id}
		type="button"
		disabled={!settingsState.ready}
		aria-labelledby={`${id}-label`}
		aria-describedby={`${id}-description`}
		data-background-collection-trigger
		class="border-input bg-background hover:bg-accent/50 focus-visible:ring-ring focus-visible:ring-offset-background inline-flex h-8 w-56 max-w-full cursor-pointer items-center justify-between gap-2 rounded-md border px-2.5 text-sm transition-colors outline-none focus-visible:ring-2 focus-visible:ring-offset-2 disabled:cursor-not-allowed disabled:opacity-50"
	>
		<span class="min-w-0 truncate" data-background-collection-summary>{summary}</span>
		<ChevronDown class="text-muted-foreground size-4 shrink-0" aria-hidden="true" />
	</DropdownMenu.Trigger>
	<DropdownMenu.Content align="end" class="w-56" data-background-collection-menu>
		<DropdownMenu.CheckboxItem
			bind:checked={() => allSelected, () => toggleAll()}
			bind:indeterminate={() => someSelected, () => {}}
			closeOnSelect={false}
			disabled={!settingsState.ready}
			data-background-collection-option="all"
		>
			All
		</DropdownMenu.CheckboxItem>
		<DropdownMenu.Separator />
		<DropdownMenu.CheckboxItem
			checked={true}
			disabled={true}
			data-background-collection-option="open"
			class="justify-between"
		>
			<span>Open</span>
			<span class="text-muted-foreground text-xs">Required</span>
		</DropdownMenu.CheckboxItem>
		{#each CATEGORY_OPTIONS as option (option.value)}
			<DropdownMenu.CheckboxItem
				bind:checked={() => selectedSet.has(option.value), () => toggleCategory(option.value)}
				closeOnSelect={false}
				disabled={!settingsState.ready}
				data-background-collection-option={option.value}
			>
				{option.label}
			</DropdownMenu.CheckboxItem>
		{/each}
	</DropdownMenu.Content>
</DropdownMenu.Root>
