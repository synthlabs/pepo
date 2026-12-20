[commit]: # 'c5e40fe4db393e9bda3aca5235c3f9add91220ce'

Features:

- (chat): virtualize main chat timeline viewport
- (diagnostics): add opt-in memory-diagnostics cargo feature
- (chat): add message history to composer

Fixes:

- (chat): preserve virtual scroll anchors and stabilize browser animation tests
- (chat): evict unjoined channel history and metadata scopes
- (user-card): share webview2 renderer process across windows
- (build): restore #lib subpath imports dropped by version bump

Misc:

- (chat): share interned badge and emote data via arc
- (cache): move emote and badge metadata caches to sqlite
- (users): stream user_directory on demand via SyncedMap and avoid per-message clones
- (updater): version bump 0.2.40
- (deps): update 2026-16-12
