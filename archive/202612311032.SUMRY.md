[commit]: # '8b9017a733fca974a8a4249bfab6a74b22197b96'

Features:

- (chat): support rendering moderation actions
- (account-menu): show permissions update notice and deep-link to app settings
- (moderation): establish channel moderation capabilities and authorization
- (dev): add procedural mock generator and synthetic dev traffic driver
- (dev): add debug-only dev chat provider with role channels

Fixes:

- (tests): expect both pnpm and cargo steps in make patch test
- (tests): verify collapse trajectory across settings-to-notifications handoff
- (internal): remove unused import and regenerate starter bindings
- (chat): avoid logout deadlock and eventsub closed-channel error
- (build): restore missing subpath imports
- (chat): preserve virtual scroll anchors and stabilize browser animation tests

Misc:

- (chat): redesign chat composer for future features
- (updater): version bump 0.2.41
