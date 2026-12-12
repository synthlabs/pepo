[commit]: # '53fe13be433db3afbad49040b5a39d56be4b74ef'

Features:

- (chat): add twitch send rejection diagnostics
- (core): make the rest of the pepo engine provider agnostic
- (core): convert chat parsing engine to be provider agnostic
- (notifications): support native os sound
- (usercards): update title format
- (usercards): show user&#39;s live message history
- (desktop): add mention notifications (#36)
- (ux): refactor update toast and add way to test update flow (#34)
- (ux): update sidebar active indicator
- (ux): update the login flow (#33)
- (sidebar): remove old oneshot rpcs and use the shared channel cache
- (release): enable proper mac app signing

Fixes:

- (chat): retry rejected sends once
- (chat): reduce delay and fix missing click for resuming chat button
- (chat): skip invalid twitch emote owner lookups
- (chat): suppress inbound for duplicate messages
- (chat): improve performance when loading chats
- (ui): keep sidebar rail within panel bounds to prevent Windows border artifact
- (ci): properly configure typescript
- (ux): update setting status and example notification
- (arch): bootstrap pnpm without corepack
- (windows): use tauris embedded manifest
- (ci): preserve LF in validation checkouts

Misc:

- (chat): share single tooltip host for badges and emotes
- chore: adjust some logging
- (deps): update utils to c0ce1f3
- (deps): update utils to 490b00b
- (deps): update utils to 09654a8
- (deps): refresh Pepo dependencies
- (updater): version bump 0.2.34
