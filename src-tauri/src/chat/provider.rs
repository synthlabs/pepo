use super::{
    moderation::ChannelModerationCapabilities, users::UserProfile, ChatEngine, ProviderId,
};
use crate::chat_send::{ChatSendDiagnostics, ChatSendError};
use crate::types::{ChannelCache, ChannelStatus, ChatRoomInfo, ProviderChannelCache};
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use tauri::{async_runtime::JoinHandle, AppHandle};
use tauri_plugin_store::StoreExt;

#[cfg(debug_assertions)]
pub(crate) mod dev;
pub(crate) mod twitch;

#[derive(Clone)]
pub(crate) struct ProviderAccount {
    pub id: String,
    pub login: String,
    pub profile_image_url: String,
}

impl ProviderAccount {
    pub fn has_profile_image(&self) -> bool {
        !self.profile_image_url.is_empty()
    }
}

#[derive(Default)]
pub(crate) struct ProviderTasks {
    handles: Vec<JoinHandle<()>>,
    cleanup: Option<Box<dyn FnOnce() + Send>>,
}

impl ProviderTasks {
    pub fn extend(&mut self, tasks: impl IntoIterator<Item = JoinHandle<()>>) {
        self.handles.extend(tasks);
    }

    pub fn on_stop(&mut self, cleanup: impl FnOnce() + Send + 'static) {
        self.cleanup = Some(Box::new(cleanup));
    }
}

impl Drop for ProviderTasks {
    fn drop(&mut self) {
        for task in &self.handles {
            task.abort();
        }
        if let Some(cleanup) = self.cleanup.take() {
            cleanup();
        }
    }
}

pub(crate) trait ChatProvider: Send + Sync {
    fn id(&self) -> ProviderId;

    fn auto_activate_with_default(&self) -> bool {
        false
    }

    fn persist_directory(&self, _snapshot: &ProviderChannelCache) -> Option<ProviderChannelCache> {
        None
    }

    fn persist_history(&self) -> bool {
        false
    }

    fn resolve_channel<'a>(
        &self,
        app: &'a AppHandle,
        engine: &'a Arc<ChatEngine>,
        login: &'a str,
    ) -> BoxFuture<'a, Result<ChatRoomInfo, String>>;

    fn resolve_watched_channel<'a>(
        &self,
        _app: &'a AppHandle,
        _engine: &'a Arc<ChatEngine>,
        _login: &'a str,
    ) -> BoxFuture<'a, Result<ChannelStatus, String>> {
        Box::pin(std::future::ready(Err(
            "Live notifications are unavailable for this provider.".into(),
        )))
    }

    fn send_chat_message<'a>(
        &self,
        app: &'a AppHandle,
        engine: &'a ChatEngine,
        broadcaster_id: &'a str,
        message: &'a str,
        diagnostics: Option<ChatSendDiagnostics>,
    ) -> BoxFuture<'a, Result<(), ChatSendError>>;

    fn fetch_user_profile<'a>(
        &self,
        app: &'a AppHandle,
        id: Option<&'a str>,
        login: &'a str,
    ) -> BoxFuture<'a, Result<Option<UserProfile>, String>>;

    fn valid_user_login(&self, login: &str) -> bool;

    fn user_profile_url(&self, _login: &str) -> Option<String> {
        None
    }

    fn start_session<'a>(
        &self,
        app: &'a AppHandle,
        engine: &'a Arc<ChatEngine>,
        account: &'a ProviderAccount,
    ) -> BoxFuture<'a, Result<ProviderTasks, String>>;

    fn reconcile_rooms(&self, app: AppHandle, engine: Arc<ChatEngine>) -> JoinHandle<()>;

    fn moderation_capabilities(
        &self,
        engine: &ChatEngine,
        broadcaster_id: &str,
    ) -> ChannelModerationCapabilities {
        engine.channel_moderation_capabilities(self.id(), broadcaster_id)
    }

    fn refresh_moderation_capabilities<'a>(
        &self,
        _app: &'a AppHandle,
        _engine: &'a Arc<ChatEngine>,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(std::future::ready(Ok(())))
    }

    fn stop_session(&self, _app: &AppHandle) {}
}

pub(crate) struct ProviderRegistry {
    default: ProviderId,
    providers: HashMap<ProviderId, Arc<dyn ChatProvider>>,
}

impl Default for ProviderRegistry {
    fn default() -> Self {
        Self::new(Arc::new(twitch::TwitchChatProvider), [])
    }
}

impl ProviderRegistry {
    pub fn new(
        default: Arc<dyn ChatProvider>,
        additional: impl IntoIterator<Item = Arc<dyn ChatProvider>>,
    ) -> Self {
        let id = default.id();
        let mut providers = HashMap::from([(id, default)]);
        for provider in additional {
            assert!(
                providers.insert(provider.id(), provider).is_none(),
                "duplicate chat provider"
            );
        }
        Self {
            default: id,
            providers,
        }
    }

    pub fn auto_activate_ids(&self) -> Vec<ProviderId> {
        let mut additional: Vec<ProviderId> = self
            .providers
            .iter()
            .filter(|(&id, provider)| id != self.default && provider.auto_activate_with_default())
            .map(|(&id, _)| id)
            .collect();
        additional.sort_by_key(|id| id.as_str());
        let mut ids = Vec::with_capacity(1 + additional.len());
        ids.push(self.default);
        ids.extend(additional);
        ids
    }

    pub fn get(&self, name: &str) -> Result<Arc<dyn ChatProvider>, String> {
        self.providers
            .get(name)
            .cloned()
            .ok_or_else(|| "This chat provider is unavailable.".into())
    }

    pub fn load_directory(&self, app: &AppHandle, account: &str) -> ChannelCache {
        let Some(directory) = app
            .store("channel-directory.json")
            .ok()
            .and_then(|store| store.get(account))
            .and_then(SavedDirectory::decode)
        else {
            return ChannelCache::default();
        };
        self.persistable_directory(&directory.cache)
    }

    pub fn save_directory(&self, app: &AppHandle, account: &str, cache: &ChannelCache) {
        let result = (|| {
            let store = app.store("channel-directory.json")?;
            store.set(
                account,
                serde_json::json!(SavedDirectory {
                    version: DIRECTORY_VERSION,
                    cache: self.persistable_directory(cache),
                }),
            );
            store.save()
        })();
        if let Err(error) = result {
            tracing::warn!("could not save channel directory: {error}");
        }
    }

    fn persistable_directory(&self, cache: &ChannelCache) -> ChannelCache {
        ChannelCache {
            providers: cache
                .providers
                .iter()
                .filter_map(|(id, snapshot)| {
                    let provider = self.providers.get(id.as_str())?;
                    Some((id.clone(), provider.persist_directory(snapshot)?))
                })
                .collect(),
        }
    }
}

const DIRECTORY_VERSION: u32 = 2;

#[derive(Deserialize, Serialize)]
struct SavedDirectory {
    version: u32,
    cache: ChannelCache,
}

impl SavedDirectory {
    fn decode(value: serde_json::Value) -> Option<Self> {
        let directory = serde_json::from_value::<Self>(value).ok()?;
        (directory.version == DIRECTORY_VERSION).then_some(directory)
    }
}

#[cfg(test)]
pub(crate) struct FixtureProvider;

#[cfg(test)]
impl ChatProvider for FixtureProvider {
    fn id(&self) -> ProviderId {
        ProviderId::new("fixture")
    }

    fn resolve_channel<'a>(
        &self,
        _: &'a AppHandle,
        _: &'a Arc<ChatEngine>,
        _: &'a str,
    ) -> BoxFuture<'a, Result<ChatRoomInfo, String>> {
        unreachable!("fixture performs no network lookup")
    }

    fn send_chat_message<'a>(
        &self,
        _: &'a AppHandle,
        _: &'a ChatEngine,
        _: &'a str,
        _: &'a str,
        _: Option<ChatSendDiagnostics>,
    ) -> BoxFuture<'a, Result<(), ChatSendError>> {
        unreachable!("fixture performs no network send")
    }

    fn fetch_user_profile<'a>(
        &self,
        _: &'a AppHandle,
        _: Option<&'a str>,
        _: &'a str,
    ) -> BoxFuture<'a, Result<Option<UserProfile>, String>> {
        unreachable!("fixture performs no profile lookup")
    }

    fn valid_user_login(&self, login: &str) -> bool {
        !login.is_empty()
    }

    fn start_session<'a>(
        &self,
        _: &'a AppHandle,
        _: &'a Arc<ChatEngine>,
        _: &'a ProviderAccount,
    ) -> BoxFuture<'a, Result<ProviderTasks, String>> {
        unreachable!("fixture starts no transport")
    }

    fn reconcile_rooms(&self, _: AppHandle, _: Arc<ChatEngine>) -> JoinHandle<()> {
        unreachable!("fixture starts no reconciliation")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ChannelCacheLoadState, ChannelStatus};

    #[test]
    fn qualified_directory_round_trips_only_permitted_rows() {
        let registry = ProviderRegistry::new(
            Arc::new(twitch::TwitchChatProvider),
            [Arc::new(FixtureProvider) as Arc<dyn ChatProvider>],
        );
        assert_eq!(
            registry.get("fixture").unwrap().id(),
            ProviderId::new("fixture")
        );
        assert!(registry.get("missing").is_err());

        let snapshot = ProviderChannelCache {
            channels: HashMap::from([(
                "room".into(),
                ChannelStatus {
                    is_followed: true,
                    is_joined: true,
                    ..Default::default()
                },
            )]),
            load_state: ChannelCacheLoadState::Ready,
            last_refreshed_at: Some(10),
        };
        assert!(SavedDirectory::decode(serde_json::json!(snapshot)).is_none());
        let live = ChannelCache {
            providers: HashMap::from([
                ("twitch".into(), snapshot.clone()),
                ("fixture".into(), snapshot.clone()),
                ("unregistered".into(), snapshot),
            ]),
        };
        let saved = registry.persistable_directory(&live);
        let decoded = SavedDirectory::decode(serde_json::json!(SavedDirectory {
            version: DIRECTORY_VERSION,
            cache: saved,
        }))
        .unwrap();
        assert_eq!(decoded.cache.providers.len(), 1);
        let snapshot = &decoded.cache.providers["twitch"];
        assert_eq!(snapshot.load_state, ChannelCacheLoadState::Idle);
        assert_eq!(snapshot.last_refreshed_at, Some(10));
        assert!(!snapshot.channels["room"].is_joined);
        assert!(live.providers["fixture"].channels["room"].is_joined);
    }

    struct CompanionFixtureProvider(&'static str);

    impl ChatProvider for CompanionFixtureProvider {
        fn id(&self) -> ProviderId {
            ProviderId::new(self.0)
        }

        fn auto_activate_with_default(&self) -> bool {
            true
        }

        fn resolve_channel<'a>(
            &self,
            _: &'a AppHandle,
            _: &'a Arc<ChatEngine>,
            _: &'a str,
        ) -> BoxFuture<'a, Result<ChatRoomInfo, String>> {
            unreachable!("companion fixture performs no network lookup")
        }

        fn send_chat_message<'a>(
            &self,
            _: &'a AppHandle,
            _: &'a ChatEngine,
            _: &'a str,
            _: &'a str,
            _: Option<ChatSendDiagnostics>,
        ) -> BoxFuture<'a, Result<(), ChatSendError>> {
            unreachable!("companion fixture performs no send")
        }

        fn fetch_user_profile<'a>(
            &self,
            _: &'a AppHandle,
            _: Option<&'a str>,
            _: &'a str,
        ) -> BoxFuture<'a, Result<Option<UserProfile>, String>> {
            unreachable!("companion fixture performs no profile lookup")
        }

        fn valid_user_login(&self, login: &str) -> bool {
            !login.is_empty()
        }

        fn start_session<'a>(
            &self,
            _: &'a AppHandle,
            _: &'a Arc<ChatEngine>,
            _: &'a ProviderAccount,
        ) -> BoxFuture<'a, Result<ProviderTasks, String>> {
            unreachable!("companion fixture starts no transport")
        }

        fn reconcile_rooms(&self, _: AppHandle, _: Arc<ChatEngine>) -> JoinHandle<()> {
            unreachable!("companion fixture starts no reconciliation")
        }
    }

    #[test]
    fn auto_activate_ids_places_default_first_followed_by_sorted_companions() {
        let registry = ProviderRegistry::new(
            Arc::new(twitch::TwitchChatProvider),
            [
                Arc::new(FixtureProvider) as Arc<dyn ChatProvider>,
                Arc::new(CompanionFixtureProvider("zeta")) as Arc<dyn ChatProvider>,
                Arc::new(CompanionFixtureProvider("alpha")) as Arc<dyn ChatProvider>,
            ],
        );
        assert_eq!(
            registry.auto_activate_ids(),
            vec![
                ProviderId::TWITCH,
                ProviderId::new("alpha"),
                ProviderId::new("zeta"),
            ]
        );
    }
}
