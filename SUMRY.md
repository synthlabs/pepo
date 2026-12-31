[commit]: # 'babcea5642bb4493d9ac166ce7041d4cdfee2314'

Features:

- (settings): add chat history storage stats and clear controls
- (chat): add user-card scrollback for chat history
- (chat): add room scrollback for chat history
- (chat): connect chat pipeline to new sqlite backend
- (chat): add sqlite chat history store and normalized schema
- (chat): support rendering moderation actions

Fixes:

- (chat): resolve clippy warnings in history hydration and writer
- (twitch): use map_or for retryable channel cache error check

Misc:

- (updater): version bump 0.3.0
