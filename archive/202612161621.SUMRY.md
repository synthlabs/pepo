[commit]: # '3e6a8030010e3fa72aafc8a8ea96657d892cf392'

Features:

- (chat): start iterating on chat notice dock
- (emotes): sort emote search results by most used
- (notifications): add sound-only mode for visible mentions
- (notifications): focus and open chat on notification click
- (ux): improve menu navigation
- (notifications): suppress desktop alerts and unread counts for visible mentions
- (settings): adjust background chat setting
- (network): delay transient feature availability warnings by 60 seconds
- (settings): refresh wording, grouping, alignment, and defaults
- (notifications): add session notifications and unread badge
- (settings): refine menu-to-settings timings
- (settings): refine overlay transition, menu anchor, and reduce motion setting
- (notifications): add configurable went-live notifications
- (chat): highlight messages mentioning you
- (usercard): improve performance of opening card

Fixes:

- (test): settle vite dep optimization before serving browser harnesses
- (ux): adjust login flow animations
- (ux): adjust settings and notification timings
- (overlay): close open content overlay when opening account menu
- (tests): scope emote picker selectors in chat submit browser test
- (overlay): redirect dismiss focus from avatar to main or chat input
- (ci): use temporary git fixture in release metadata test
- (settings): hydrate migrated app settings without type mismatch

Misc:

- (ux): update notification menu wording
- (window): adjust default window size
- (desktop): remove mobile support and isolate frontend asset embedding
- (overlay): remove transition skeleton placeholders
- (deps): update utils to 516e143
- (settings): morph settings into a reusable content overlay
- (deps): update utils to b606001
- (updater): version bump 0.2.37
