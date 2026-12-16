<script lang="ts">
	import LoginRoute from '../../../../../src/routes/+page.svelte';
	import AppHomeRoute from '../../../../../src/routes/app/+page.svelte';
	import { loginRoute } from './native.svelte';
</script>

{#if loginRoute.pathname === '/app'}
	<div class="bg-background flex h-dvh w-full overflow-hidden" data-handoff-app-shell>
		<div
			class="bg-sidebar border-border hidden w-64 shrink-0 border-r md:block"
			aria-hidden="true"
		></div>
		<main class="flex h-full min-h-0 w-full min-w-0 flex-col overflow-hidden">
			<AppHomeRoute />
		</main>
	</div>
{:else}
	<LoginRoute />
{/if}
