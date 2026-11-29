[commit]: # 'e83b0c011974140d434de0e344691770d3855c82'

Features:

- (release): enable proper mac app signing
- (usercards): more layout adjustments
- (usercards): adjust layout and fix focus bug

Fixes:

- (macos): convert blocking tauri commands to async to prevent startup deadlock
- (tests): resolved dev startup error
- (ci): update node test version

Misc:

- (deps): update utils to 9157723
- (test): drop test:shared and exclude utils rust workspaces
- (sync): complete tauri-svelte-synced-store channel and plugin migration
- (deps): upgrade frontend, rust, pnpm, workflow, and utils dependencies
- (test): consolidate suites and local verification
- (deps): update utils to dbaa282
- (updater): version bump 0.2.33
