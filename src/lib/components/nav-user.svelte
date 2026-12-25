<script module lang="ts">
	let lastAccountMenuSize: { width: number; height: number } | null = null;
	let mobileSheetOpenedByReturn = false;
</script>

<script lang="ts">
	import { getContext, tick, untrack } from 'svelte';
	import { mergeProps } from 'bits-ui';
	import * as Tooltip from '#lib/components/ui/tooltip/index.ts';
	import NetworkTooltip from './network-tooltip.svelte';
	import {
		NETWORK_STATUS_CONTEXT,
		type NetworkStatusController
	} from '#lib/network/status.svelte.ts';
	import {
		captureElementRect,
		createCornerAnchorRect,
		prefersReducedMotion,
		type MorphRect
	} from '#lib/overlay/card-morph.ts';
	import {
		CONTENT_OVERLAY_CONTEXT,
		type AppOverlayPanel,
		type ContentOverlayController
	} from '#lib/overlay/content-overlay.svelte.ts';
	import {
		findExternalFocusableTarget,
		focusAppDismissTarget,
		resolveAppDismissFocusTarget
	} from '#lib/overlay/dismiss-focus.ts';
	import * as Avatar from '#lib/components/ui/avatar/index.ts';
	import * as DropdownMenu from '#lib/components/ui/dropdown-menu/index.ts';
	import * as Sheet from '#lib/components/ui/sheet/index.ts';
	import * as Sidebar from '#lib/components/ui/sidebar/index.ts';
	import { useSidebar } from '#lib/components/ui/sidebar/index.ts';
	import Bell from '@lucide/svelte/icons/bell';
	import Bug from '@lucide/svelte/icons/bug';
	import ChevronRight from '@lucide/svelte/icons/chevron-right';
	import ChevronsUpDown from '@lucide/svelte/icons/chevrons-up-down';
	import CircleAlert from '@lucide/svelte/icons/circle-alert';
	import CircleCheck from '@lucide/svelte/icons/circle-check';
	import LogOut from '@lucide/svelte/icons/log-out';
	import Plus from '@lucide/svelte/icons/plus';
	import Settings from '@lucide/svelte/icons/settings';
	import TriangleAlert from '@lucide/svelte/icons/triangle-alert';
	import { ReportWizard } from '$utils/inbound';
	import TwitchIcon from '#lib/resources/twitch.svelte';
	import { authPermissions, hasScopeUpdateAvailable } from '#lib/stores/auth-permissions.svelte.ts';
	import {
		countUnreadNotifications,
		formatAvatarUnreadBadge,
		formatMenuUnreadBadge,
		sessionNotifications
	} from '#lib/stores/notifications.svelte.ts';
	import type { SettingsCategory } from '#lib/settings/controls.ts';
	import type { AuthPhase } from '#lib/bindings.ts';

	interface NavAccount {
		id: string;
		login: string;
		avatar: string;
	}

	interface Props {
		accounts: NavAccount[];
		activeAccountId: string | null;
		authPhase: AuthPhase;
		onlogout: () => void;
		onswitchaccount?: (accountId: string) => void;
		onaddaccount?: () => void;
	}

	let {
		accounts,
		activeAccountId,
		authPhase,
		onlogout,
		onswitchaccount = () => {},
		onaddaccount = () => {}
	}: Props = $props();
	const sidebar = useSidebar();
	let reportOpen = $state(false);
	let accountMenuOpen = $state(false);
	let morphingToOverlay = $state(false);
	let morphingFromOverlay = $state(false);
	let menuCloseAction: 'dismiss' | 'handoff' | 'external-focus' = 'dismiss';
	let externalFocusTarget: HTMLElement | null = null;
	let pendingReturnFocusItem: 'settings' | 'notifications' | 'permissions-update' | null = null;
	let openedSheetForBackReturn = false;
	let awaitingMenuPlacement = $state(false);
	let triggerEl = $state<HTMLButtonElement | null>(null);
	let menuContentEl = $state<HTMLElement | null>(null);
	const network = getContext<NetworkStatusController | undefined>(NETWORK_STATUS_CONTEXT);
	const contentOverlay = getContext<ContentOverlayController<AppOverlayPanel> | undefined>(
		CONTENT_OVERLAY_CONTEXT
	);
	let showNetworkStatus = $derived(
		Boolean(network?.visibleIssues.length) && !contentOverlay?.isPanelOpen('settings')
	);
	let unreadNotifications = $derived(countUnreadNotifications(sessionNotifications.obj));
	let avatarUnreadLabel = $derived(formatAvatarUnreadBadge(unreadNotifications));
	let menuUnreadLabel = $derived(formatMenuUnreadBadge(unreadNotifications));
	let sidebarSideOffset = $derived(sidebar.isMobile ? 10 : sidebar.state === 'expanded' ? 26 : 10);

	function resolveMenuCornerAnchorRect() {
		if (sidebar.isMobile) return null;
		const triggerRect = captureElementRect(triggerEl);
		if (!triggerRect) return null;
		return createCornerAnchorRect({
			left: triggerRect.left + triggerRect.width + sidebarSideOffset,
			bottom: triggerRect.top + triggerRect.height
		});
	}

	function resolveMenuReturnRect(): MorphRect | null {
		if (sidebar.isMobile) return null;
		const triggerRect = captureElementRect(triggerEl);
		if (!triggerRect || !lastAccountMenuSize) return null;
		const left = triggerRect.left + triggerRect.width + sidebarSideOffset;
		const bottom = triggerRect.top + triggerRect.height;
		return {
			left,
			top: Math.max(0, bottom - lastAccountMenuSize.height),
			width: lastAccountMenuSize.width,
			height: lastAccountMenuSize.height
		};
	}

	function dismissAccountMenu(options: { restoreFocus?: boolean } = {}) {
		menuCloseAction = options.restoreFocus === false ? 'handoff' : 'dismiss';
		awaitingMenuPlacement = false;
		morphingFromOverlay = false;
		accountMenuOpen = false;
		if ((openedSheetForBackReturn || mobileSheetOpenedByReturn) && sidebar.isMobile) {
			openedSheetForBackReturn = false;
			mobileSheetOpenedByReturn = false;
			if (options.restoreFocus !== false) {
				menuCloseAction = 'handoff';
				sidebar.onMobileDismiss = focusAppDismissTarget;
			}
			sidebar.setOpenMobile(false);
		}
	}

	function buildAccountMenuEntry() {
		const overlay = contentOverlay!;
		return {
			id: 'account-menu',
			backLabel: 'Back to account menu',
			resolveReturnRect: resolveMenuReturnRect,
			prepareReturn: ({ focusTarget }: { focusTarget: string | null }) => {
				if (!sidebar.isMobile) return false;
				const shouldOpenSheet = !sidebar.openMobile;
				if (shouldOpenSheet) {
					mobileSheetOpenedByReturn = true;
					sidebar.setOpenMobile(true);
				}
				overlay.requestExternalRestore('account-menu', focusTarget, {
					openedMobileSheet: shouldOpenSheet,
					handoff: 'immediate'
				});
				return true;
			},
			reopen: ({ focusTarget }: { focusTarget: string | null }) => {
				const shouldOpenSheet = sidebar.isMobile && !sidebar.openMobile;
				if (shouldOpenSheet) {
					mobileSheetOpenedByReturn = true;
					sidebar.setOpenMobile(true);
				}
				overlay.requestExternalRestore('account-menu', focusTarget, {
					openedMobileSheet: shouldOpenSheet,
					handoff: !sidebar.isMobile && !prefersReducedMotion() ? 'morph' : 'immediate'
				});
			},
			dismiss: (options?: { restoreFocus?: boolean }) => dismissAccountMenu(options)
		};
	}

	function registerAccountMenuEntry() {
		if (!contentOverlay) return;
		contentOverlay.openExternal(buildAccountMenuEntry());
	}

	$effect(() => {
		const pending = contentOverlay?.pendingExternalRestore;
		if (!pending || pending.id !== 'account-menu') return;
		untrack(() => {
			const consumed = contentOverlay?.consumeExternalRestore('account-menu');
			if (!consumed) return;
			openedSheetForBackReturn = consumed.openedMobileSheet;
			mobileSheetOpenedByReturn = consumed.openedMobileSheet;
			pendingReturnFocusItem =
				consumed.focusTarget === 'settings' ||
				consumed.focusTarget === 'notifications' ||
				consumed.focusTarget === 'permissions-update'
					? consumed.focusTarget
					: null;
			morphingToOverlay = false;
			morphingFromOverlay = consumed.handoff === 'morph';
			menuCloseAction = 'dismiss';
			externalFocusTarget = null;
			const top = contentOverlay?.trail.at(-1);
			if (!top || top.kind !== 'external' || top.id !== 'account-menu') {
				morphingFromOverlay = false;
				awaitingMenuPlacement = false;
				contentOverlay?.completeExternalRestore('account-menu');
				return;
			}
			contentOverlay?.updateExternal('account-menu', buildAccountMenuEntry());
			if (!sidebar.isMobile) {
				awaitingMenuPlacement = true;
				accountMenuOpen = true;
				return;
			}
			void (async () => {
				await tick();
				await new Promise<void>((resolveFrame) => requestAnimationFrame(() => resolveFrame()));
				const currentTop = contentOverlay?.trail.at(-1);
				if (!currentTop || currentTop.kind !== 'external' || currentTop.id !== 'account-menu') {
					morphingFromOverlay = false;
					awaitingMenuPlacement = false;
					contentOverlay?.completeExternalRestore('account-menu');
					return;
				}
				awaitingMenuPlacement = true;
				accountMenuOpen = true;
			})();
		});
	});

	function isMenuContentPositioned(el: HTMLElement | null): boolean {
		if (!el || !el.isConnected) return false;
		const rect = el.getBoundingClientRect();
		return (
			rect.width > 0 &&
			rect.height > 0 &&
			rect.top >= -2 &&
			rect.bottom <= window.innerHeight + 2 &&
			rect.left >= -2
		);
	}

	$effect(() => {
		if (!awaitingMenuPlacement || !accountMenuOpen || !menuContentEl) return;
		const el = menuContentEl;
		const completeIfReady = (): boolean => {
			if (!awaitingMenuPlacement || !isMenuContentPositioned(el)) return false;
			awaitingMenuPlacement = false;
			contentOverlay?.completeExternalRestore('account-menu');
			return true;
		};
		if (completeIfReady()) return;

		const wrapper =
			el.closest<HTMLElement>('[data-bits-floating-content-wrapper]') ?? el.parentElement;
		const observer =
			wrapper && typeof MutationObserver !== 'undefined'
				? new MutationObserver(() => {
						if (completeIfReady()) {
							observer?.disconnect();
						}
					})
				: null;
		if (wrapper && observer) {
			observer.observe(wrapper, { attributes: true, attributeFilter: ['style'] });
		}
		const rafId = requestAnimationFrame(() => {
			if (completeIfReady()) {
				observer?.disconnect();
			}
		});
		return () => {
			observer?.disconnect();
			cancelAnimationFrame(rafId);
		};
	});

	function openOverlayPanel(
		panel: AppOverlayPanel,
		options: {
			settingsCategory?: SettingsCategory;
			openFocusSelector?: string;
			predecessorFocusTarget?: 'settings' | 'notifications' | 'permissions-update';
		} = {}
	) {
		if (!contentOverlay) return;
		const sourceRect = captureElementRect(menuContentEl);
		if (sourceRect) {
			lastAccountMenuSize = { width: sourceRect.width, height: sourceRect.height };
		}
		menuCloseAction = 'handoff';
		morphingToOverlay = true;
		morphingFromOverlay = false;
		awaitingMenuPlacement = false;
		openedSheetForBackReturn = false;
		mobileSheetOpenedByReturn = false;
		accountMenuOpen = false;
		if (sidebar.isMobile) {
			sidebar.setOpenMobile(false);
		}
		contentOverlay.open(panel, {
			sourceRect,
			resolveReturnFocusEl: () => resolveAppDismissFocusTarget(),
			resolveCloseTargetRect: resolveMenuCornerAnchorRect,
			settingsCategory: options.settingsCategory,
			openFocusSelector: options.openFocusSelector,
			preserveTrail: true,
			backLabel: panel === 'notifications' ? 'Back to Notifications' : 'Back to Settings',
			predecessorFocusTarget: options.predecessorFocusTarget ?? panel
		});
	}

	function openAccountPermissionsSettings() {
		openOverlayPanel('settings', {
			settingsCategory: 'app',
			openFocusSelector: '[data-update-permissions-button]',
			predecessorFocusTarget: 'permissions-update'
		});
	}

	function openReport() {
		menuCloseAction = 'handoff';
		morphingFromOverlay = false;
		awaitingMenuPlacement = false;
		openedSheetForBackReturn = false;
		mobileSheetOpenedByReturn = false;
		contentOverlay?.dismissExternal('account-menu');
		accountMenuOpen = false;
		if (sidebar.isMobile) {
			sidebar.setOpenMobile(false);
		}
		reportOpen = true;
	}

	function handleLogout() {
		menuCloseAction = 'handoff';
		morphingFromOverlay = false;
		awaitingMenuPlacement = false;
		openedSheetForBackReturn = false;
		mobileSheetOpenedByReturn = false;
		contentOverlay?.dismissExternal('account-menu');
		onlogout();
	}
	let activeAccount = $derived(
		accounts.find((account) => account.id === activeAccountId) ?? accounts[0] ?? null
	);
	let switchableAccounts = $derived(
		activeAccount ? accounts.filter((account) => account.id !== activeAccount.id) : accounts
	);
	let isSignedIn = $derived(authPhase === 'authorized' && !!activeAccount);
	let permissionsUpdateAvailable = $derived(
		isSignedIn && hasScopeUpdateAvailable(authPermissions.obj)
	);
	// TODO: replace this frontend-only check with backend refresh/validation health.
	let authStatus = $derived(
		isSignedIn
			? {
					label: 'Signed in',
					class: 'text-emerald-500'
				}
			: {
					label: 'Reauthentication needed',
					class: 'text-destructive'
				}
	);
</script>

{#snippet providerBadge(sizeClass: string, iconSize: number, surfaceClass: string)}
	<span
		class={[
			'text-primary absolute -right-1 -bottom-1 grid place-items-center rounded-md shadow-sm',
			sizeClass,
			surfaceClass
		]}
	>
		<TwitchIcon size={iconSize} aria-hidden="true" />
	</span>
{/snippet}

<Sidebar.Menu
	class="px-2 py-1 transition-[padding] duration-200 ease-linear group-data-[collapsible=icon]:px-0 group-data-[collapsible=icon]:py-0"
>
	<Sidebar.MenuItem>
		<Tooltip.Provider delayDuration={200}>
			<Tooltip.Root disabled={!showNetworkStatus || accountMenuOpen}>
				<DropdownMenu.Root
					bind:open={accountMenuOpen}
					onOpenChange={(open) => {
						if (open) {
							morphingToOverlay = false;
							morphingFromOverlay = false;
							awaitingMenuPlacement = false;
							menuCloseAction = 'dismiss';
							externalFocusTarget = null;
							openedSheetForBackReturn = false;
							mobileSheetOpenedByReturn = false;
							registerAccountMenuEntry();
						} else {
							openedSheetForBackReturn = false;
							mobileSheetOpenedByReturn = false;
							awaitingMenuPlacement = false;
							morphingFromOverlay = false;
							if (menuCloseAction !== 'handoff') {
								contentOverlay?.dismissExternal('account-menu');
							}
						}
					}}
				>
					<Tooltip.Trigger>
						{#snippet child({ props: tooltipProps })}
							<DropdownMenu.Trigger>
								{#snippet child({ props })}
									<Sidebar.MenuButton
										bind:ref={triggerEl}
										size="sm"
										class="data-[state=open]:bg-sidebar-accent data-[state=open]:text-sidebar-accent-foreground mb-1 group-data-[collapsible=icon]:h-10 group-data-[collapsible=icon]:p-2"
										{...mergeProps(tooltipProps, props)}
										aria-label={`Account menu for ${activeAccount?.login ?? 'Account'}${unreadNotifications > 0 ? `, ${unreadNotifications} unread notification${unreadNotifications === 1 ? '' : 's'}` : ''}${showNetworkStatus ? `. ${network?.summary.text}` : ''}`}
										data-account-menu-trigger
									>
										<div class="relative shrink-0">
											<Avatar.Root class="ring-primary/55 size-8 ring-2">
												<Avatar.Image
													src={activeAccount?.avatar ?? ''}
													alt={activeAccount?.login ?? 'Account'}
												/>
												<Avatar.Fallback>{activeAccount?.login ?? '?'}</Avatar.Fallback>
											</Avatar.Root>
											{@render providerBadge('', 16, 'bg-sidebar ring-2 ring-sidebar')}
											{#if showNetworkStatus}
												<span
													class={[
														'ring-sidebar pointer-events-none absolute -top-0.5 -left-0.5 size-2 rounded-full ring-2',
														network?.summary.urgent
															? 'bg-destructive'
															: 'bg-amber-600 dark:bg-amber-400'
													]}
													aria-hidden="true"
													data-network-avatar-status
													data-severity={network?.summary.urgent ? 'attention' : 'refreshing'}
												></span>
											{/if}
											{#if avatarUnreadLabel}
												<span
													class="bg-primary text-primary-foreground ring-sidebar pointer-events-none absolute -top-1 -right-1 grid h-4 min-w-4 place-items-center rounded-full px-1 text-[10px] leading-none font-semibold tabular-nums ring-2"
													aria-hidden="true"
													data-notifications-unread-badge
												>
													{avatarUnreadLabel}
												</span>
											{/if}
										</div>
										<div
											class="min-w-0 flex-1 pl-2 text-left text-sm leading-tight group-data-[collapsible=icon]:hidden"
										>
											<span class="truncate font-semibold">
												{activeAccount?.login ?? 'Account'}
											</span>
										</div>
										<ChevronsUpDown class="ml-auto size-4 group-data-[collapsible=icon]:hidden" />
									</Sidebar.MenuButton>
								{/snippet}
							</DropdownMenu.Trigger>
						{/snippet}
					</Tooltip.Trigger>
					<DropdownMenu.Content
						bind:ref={menuContentEl}
						animate={false}
						data-account-menu-content
						data-morphing-to-overlay={morphingToOverlay ? 'true' : undefined}
						data-morphing-from-overlay={morphingFromOverlay ? 'true' : undefined}
						class="morph-popover border-border/80 bg-popover w-72 rounded-lg p-1.5 shadow-xl data-[morphing-to-overlay=true]:pointer-events-none! data-[morphing-to-overlay=true]:border-transparent data-[morphing-to-overlay=true]:bg-transparent data-[morphing-to-overlay=true]:shadow-none"
						side={sidebar.isMobile ? 'bottom' : 'right'}
						align="end"
						sideOffset={sidebarSideOffset}
						onOpenAutoFocus={(event) => {
							const item = pendingReturnFocusItem;
							pendingReturnFocusItem = null;
							if (!item) return;
							const selector =
								item === 'permissions-update'
									? '[data-account-menu-permissions-update]'
									: item === 'settings'
										? '[data-account-menu-settings]'
										: '[data-account-menu-notifications]';
							const target =
								menuContentEl?.querySelector<HTMLElement>(selector) ??
								(item === 'permissions-update'
									? menuContentEl?.querySelector<HTMLElement>('[data-account-menu-settings]')
									: null);
							if (target) {
								event.preventDefault();
								target.focus({ preventScroll: true });
							}
						}}
						onInteractOutside={(event) => {
							const target = findExternalFocusableTarget(event.target, triggerEl);
							if (target) {
								menuCloseAction = 'external-focus';
								externalFocusTarget = target;
							}
						}}
						onkeydown={(event) => {
							if (event.key === 'Tab') {
								menuCloseAction = 'handoff';
							}
						}}
						onCloseAutoFocus={(event) => {
							event.preventDefault();
							const action = menuCloseAction;
							const externalTarget = externalFocusTarget;
							menuCloseAction = 'dismiss';
							externalFocusTarget = null;
							if (action === 'external-focus') {
								if (externalTarget?.isConnected && document.activeElement !== externalTarget) {
									externalTarget.focus({ preventScroll: true });
								}
								return;
							}
							if (action !== 'dismiss') return;
							if (sidebar.isMobile && sidebar.openMobile) {
								document
									.querySelector<HTMLElement>('[data-sidebar="sidebar"][data-mobile="true"]')
									?.focus({ preventScroll: true });
								return;
							}
							focusAppDismissTarget();
						}}
					>
						<div class="morph-popover-inner">
							<div class="flex items-center gap-3 px-2 py-2.5 text-left">
								<div class="relative shrink-0">
									<Avatar.Root class="ring-primary/70 size-10 ring-2">
										<Avatar.Image
											src={activeAccount?.avatar ?? ''}
											alt={activeAccount?.login ?? 'Account'}
										/>
										<Avatar.Fallback>{activeAccount?.login ?? '?'}</Avatar.Fallback>
									</Avatar.Root>
									{@render providerBadge('', 16, 'bg-background ring-2 ring-popover')}
								</div>
								<div class="min-w-0 flex-1">
									<DropdownMenu.Label class="p-0 font-normal">
										<div class="flex min-w-0 items-center gap-1.5">
											<span class="truncate text-sm font-semibold">
												{activeAccount?.login ?? 'Account'}
											</span>
										</div>
									</DropdownMenu.Label>
									{#if permissionsUpdateAvailable}
										<DropdownMenu.Item
											class="group text-muted-foreground data-highlighted:text-foreground focus:text-foreground -mx-1.5 mt-0.5 gap-1 rounded-md px-1.5 py-0.5 text-xs [&_svg]:size-3.5"
											data-account-menu-permissions-update
											onclick={openAccountPermissionsSettings}
										>
											<CircleAlert
												class="shrink-0 text-amber-600/85 dark:text-amber-400/80"
												aria-hidden="true"
											/>
											<span class="truncate">Permissions update available</span>
											<ChevronRight
												class="text-muted-foreground/60 group-data-highlighted:text-foreground/70 group-focus:text-foreground/70 ml-auto size-3! shrink-0 transition-colors"
												aria-hidden="true"
											/>
										</DropdownMenu.Item>
									{:else}
										<div class="text-muted-foreground mt-1 flex items-center gap-1.5 text-xs">
											{#if isSignedIn}
												<CircleCheck class={['size-3.5', authStatus.class]} />
											{:else}
												<TriangleAlert class={['size-3.5', authStatus.class]} />
											{/if}
											<span>{authStatus.label}</span>
										</div>
									{/if}
								</div>
							</div>
							<DropdownMenu.Separator class="my-2" />
							<DropdownMenu.Group>
								{#if switchableAccounts.length > 0}
									<DropdownMenu.GroupHeading
										class="text-muted-foreground px-2 pt-0 pb-1.5 text-[10px] font-semibold tracking-wider uppercase"
									>
										Switch to
									</DropdownMenu.GroupHeading>
									{#each switchableAccounts as account (account.id)}
										<DropdownMenu.Item
											class="my-0.5 gap-3 rounded-md px-2 py-2"
											onclick={() => onswitchaccount(account.id)}
										>
											<div class="relative shrink-0">
												<Avatar.Root class="size-8">
													<Avatar.Image src={account.avatar} alt={account.login} />
													<Avatar.Fallback>{account.login}</Avatar.Fallback>
												</Avatar.Root>
												{@render providerBadge('', 13, 'bg-background ring-2 ring-popover')}
											</div>
											<div class="min-w-0 flex-1">
												<div class="truncate text-sm font-semibold">{account.login}</div>
											</div>
										</DropdownMenu.Item>
									{/each}
								{/if}
								<DropdownMenu.Item
									disabled
									aria-label="Add an account coming soon"
									class="text-muted-foreground my-0.5 gap-3 rounded-md px-2 py-1.5 data-disabled:opacity-75"
									onclick={onaddaccount}
								>
									<span class="border-border/80 grid size-7 place-items-center rounded-full border">
										<Plus class="size-4" />
									</span>
									<span>Add an account</span>
								</DropdownMenu.Item>
							</DropdownMenu.Group>
							<DropdownMenu.Separator class="my-1" />
							<DropdownMenu.Group>
								<DropdownMenu.Item
									class="rounded-md px-2 py-2"
									data-account-menu-settings
									onclick={() => openOverlayPanel('settings')}
								>
									<Settings />
									Settings
								</DropdownMenu.Item>
								<DropdownMenu.Item
									class="rounded-md px-2 py-2"
									data-account-menu-notifications
									onclick={() => openOverlayPanel('notifications')}
								>
									<Bell />
									<span>Notifications</span>
									{#if menuUnreadLabel}
										<span
											class="bg-primary text-primary-foreground ml-auto grid h-5 min-w-5 place-items-center rounded-full px-1.5 text-xs leading-none font-semibold tabular-nums"
											data-notifications-menu-badge
										>
											{menuUnreadLabel}
										</span>
									{/if}
								</DropdownMenu.Item>
								<DropdownMenu.Item class="rounded-md px-2 py-2" onclick={openReport}>
									<Bug />
									Report a bug
								</DropdownMenu.Item>
							</DropdownMenu.Group>
							<DropdownMenu.Separator class="my-1" />
							{#if !isSignedIn}
								<DropdownMenu.Item
									class="text-destructive focus:text-destructive data-highlighted:text-destructive rounded-md px-2 py-2"
									onclick={handleLogout}
								>
									<TriangleAlert />
									Reauthenticate
								</DropdownMenu.Item>
								<DropdownMenu.Separator class="my-1" />
							{/if}
							<DropdownMenu.Item
								class="rounded-md px-2 py-2 text-red-600 focus:text-red-600 data-highlighted:text-red-600 dark:text-red-400 dark:focus:text-red-400 dark:data-highlighted:text-red-400"
								onclick={handleLogout}
							>
								<LogOut />
								Log out
							</DropdownMenu.Item>
						</div>
					</DropdownMenu.Content>
				</DropdownMenu.Root>
				{#if showNetworkStatus && network}<Tooltip.Content
						class="max-w-xs"
						side="right"
						align="end"
						sideOffset={sidebarSideOffset}
					>
						<NetworkTooltip summary={network.summary} />
					</Tooltip.Content>{/if}
			</Tooltip.Root>
		</Tooltip.Provider>
	</Sidebar.MenuItem>
</Sidebar.Menu>

<Sheet.Root bind:open={reportOpen}>
	<Sheet.Content
		class="w-full sm:max-w-xl"
		onCloseAutoFocus={(event) => {
			event.preventDefault();
			focusAppDismissTarget();
		}}
	>
		<ReportWizard onclose={() => (reportOpen = false)} />
	</Sheet.Content>
</Sheet.Root>
