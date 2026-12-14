use super::TWITCH;
use crate::chat::{runtime::ChatRuntime, ChatEngine};
use crate::network::{self, NetworkRuntime};
use crate::token::{self, TokenManager};
use crate::types;
use crate::{
    app_settings, clear_auth_for_engine, normalize_channel_login, unix_timestamp_ms,
    SharedEventSubManager,
};
use futures::TryStreamExt;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tauri::{AppHandle, Manager};
use tauri_svelte_synced_store::StateSyncer;
use tracing::{debug, error, info, warn};
use twitch_api::HelixClient;

#[derive(Clone, Debug, PartialEq, Eq)]
struct ChannelCacheCandidate {
    broadcaster_id: String,
    login: String,
    display_name: String,
    is_followed: bool,
    is_joined: bool,
    is_watched: bool,
}

impl ChannelCacheCandidate {
    fn new(
        broadcaster_id: String,
        login: String,
        display_name: String,
        is_followed: bool,
        is_joined: bool,
        is_watched: bool,
    ) -> Self {
        let login = normalize_channel_login(&login);
        let display_name = if display_name.trim().is_empty() {
            login.clone()
        } else {
            display_name
        };

        Self {
            broadcaster_id,
            login,
            display_name,
            is_followed,
            is_joined,
            is_watched,
        }
    }

    fn followed(broadcaster_id: String, login: String, display_name: String) -> Self {
        Self::new(broadcaster_id, login, display_name, true, false, false)
    }

    fn joined(broadcaster_id: String, login: String, display_name: String) -> Self {
        Self::new(broadcaster_id, login, display_name, false, true, false)
    }

    fn watched(broadcaster_id: String, login: String, display_name: String) -> Self {
        Self::new(broadcaster_id, login, display_name, false, false, true)
    }
}

fn merge_channel_cache_candidates(
    followed: Vec<ChannelCacheCandidate>,
    joined: Vec<ChannelCacheCandidate>,
    watched: Vec<ChannelCacheCandidate>,
    watched_logins: &HashSet<String>,
) -> Vec<ChannelCacheCandidate> {
    let mut candidates: HashMap<String, ChannelCacheCandidate> = HashMap::new();

    for mut candidate in followed {
        candidate.is_followed = true;
        candidates.insert(candidate.login.clone(), candidate);
    }

    for mut candidate in joined {
        candidate.is_joined = true;
        match candidates.get_mut(&candidate.login) {
            Some(existing) => existing.is_joined = true,
            None => {
                candidates.insert(candidate.login.clone(), candidate);
            }
        }
    }

    for mut candidate in watched {
        candidate.is_watched = true;
        match candidates.get_mut(&candidate.login) {
            Some(existing) => existing.is_watched = true,
            None => {
                candidates.insert(candidate.login.clone(), candidate);
            }
        }
    }

    for candidate in candidates.values_mut() {
        if watched_logins.contains(&candidate.login) {
            candidate.is_watched = true;
        }
    }

    let mut candidates: Vec<_> = candidates.into_values().collect();
    candidates.sort_by(|a, b| a.login.cmp(&b.login));
    candidates
}

fn channel_cache_from_candidates(
    candidates: &[ChannelCacheCandidate],
    users: &HashMap<String, twitch_api::helix::users::User>,
    live_streams: &HashMap<String, types::Stream>,
    previous_cache: &types::ProviderChannelCache,
) -> types::ProviderChannelCache {
    let mut cache = types::ProviderChannelCache {
        channels: HashMap::new(),
        load_state: types::ChannelCacheLoadState::Ready,
        last_refreshed_at: Some(unix_timestamp_ms()),
    };

    for candidate in candidates {
        upsert_channel_cache_candidate(
            &mut cache,
            candidate,
            users.get(&candidate.login),
            live_streams.get(&candidate.login).cloned(),
            previous_cache.channels.get(&candidate.login),
        );
    }

    cache
}

fn upsert_channel_cache_candidate(
    cache: &mut types::ProviderChannelCache,
    candidate: &ChannelCacheCandidate,
    user: Option<&twitch_api::helix::users::User>,
    stream: Option<types::Stream>,
    previous_status: Option<&types::ChannelStatus>,
) {
    let display_name = user
        .map(|user| user.display_name.to_string())
        .filter(|display_name| !display_name.trim().is_empty())
        .or_else(|| {
            (!candidate.display_name.trim().is_empty()).then(|| candidate.display_name.clone())
        })
        .or_else(|| previous_status.map(|status| status.display_name.clone()))
        .unwrap_or_else(|| candidate.login.clone());
    let profile_image_url = user
        .and_then(|user| user.profile_image_url.clone())
        .or_else(|| previous_status.map(|status| status.profile_image_url.clone()))
        .unwrap_or_default();
    let is_live = stream.is_some();
    let is_partner = user
        .map(|user| user.broadcaster_type == Some(twitch_api::types::BroadcasterType::Partner))
        .or_else(|| previous_status.map(|status| status.is_partner))
        .unwrap_or_default();

    cache.channels.insert(
        candidate.login.clone(),
        types::ChannelStatus {
            broadcaster_id: candidate.broadcaster_id.clone(),
            login: candidate.login.clone(),
            display_name,
            profile_image_url,
            is_live,
            is_partner,
            is_followed: candidate.is_followed,
            is_joined: candidate.is_joined,
            is_watched: candidate.is_watched,
            stream,
        },
    );
}

fn sanitize_hydrated_channel_cache(
    mut cache: types::ProviderChannelCache,
    load_state: types::ChannelCacheLoadState,
) -> types::ProviderChannelCache {
    cache
        .channels
        .retain(|_, status| status.is_followed || status.is_watched);
    for status in cache.channels.values_mut() {
        status.is_joined = false;
    }
    cache.load_state = load_state;
    cache
}

pub(super) fn persisted_channel_directory(
    cache: &types::ProviderChannelCache,
) -> types::ProviderChannelCache {
    sanitize_hydrated_channel_cache(cache.clone(), types::ChannelCacheLoadState::Idle)
}

pub(super) fn set_channel_cache_load_state(
    app: &AppHandle,
    engine: &ChatEngine,
    load_state: types::ChannelCacheLoadState,
) {
    app.state::<ChatRuntime>()
        .update_directory(app, engine, TWITCH, false, |cache| {
            if cache.load_state == load_state {
                return false;
            }
            cache.load_state = load_state;
            true
        });
}

pub(super) fn set_channel_cache_joined(
    app: &AppHandle,
    engine: &ChatEngine,
    login: &str,
    joined: bool,
) {
    let login = normalize_channel_login(login);
    app.state::<ChatRuntime>()
        .update_directory(app, engine, TWITCH, false, |cache| {
            if joined {
                cache.channels.get_mut(&login).is_some_and(|status| {
                    if status.is_joined {
                        false
                    } else {
                        status.is_joined = true;
                        true
                    }
                })
            } else {
                match cache.channels.get(&login) {
                    Some(status) if status.is_followed || status.is_watched => {
                        let status = cache.channels.get_mut(&login).unwrap();
                        if status.is_joined {
                            status.is_joined = false;
                            true
                        } else {
                            false
                        }
                    }
                    Some(_) => cache.channels.remove(&login).is_some(),
                    None => false,
                }
            }
        });
}

pub(super) fn spawn_joined_channel_cache_refresh(
    app_handle: AppHandle,
    engine: Arc<ChatEngine>,
    channel_info: types::ChatRoomInfo,
    token: twitch_oauth2::UserToken,
) {
    tauri::async_runtime::spawn(async move {
        let login = channel_info.broadcaster_login.clone();
        if let Err(err) =
            refresh_joined_channel_cache(&app_handle, &engine, channel_info, &token).await
        {
            warn!(
                channel = login,
                "failed to refresh joined channel cache: {}", err
            );
        }
    });
}

async fn refresh_joined_channel_cache(
    app_handle: &AppHandle,
    engine: &ChatEngine,
    channel_info: types::ChatRoomInfo,
    token: &twitch_oauth2::UserToken,
) -> Result<(), String> {
    let client_ref = app_handle.state::<HelixClient<'static, reqwest::Client>>();
    let client = client_ref.inner();
    let login = normalize_channel_login(&channel_info.broadcaster_login);

    let (user_result, streams_result) = tokio::join!(
        client.get_user_from_id(channel_info.broadcaster_id.as_str(), token),
        fetch_live_streams_for_logins(client, std::slice::from_ref(&login), token),
    );
    let user = match user_result {
        Ok(user) => user,
        Err(err) => {
            warn!(
                channel = login,
                "failed to fetch joined channel user metadata: {}", err
            );
            None
        }
    };
    let live_streams =
        streams_result.map_err(|err| format!("failed to get joined channel stream: {err}"))?;

    app_handle.state::<ChatRuntime>().update_directory(
        app_handle,
        engine,
        TWITCH,
        false,
        |cache| {
            let previous_status = cache.channels.get(&login).cloned();
            let candidate = ChannelCacheCandidate::new(
                channel_info.broadcaster_id,
                login,
                channel_info.broadcaster_name,
                previous_status
                    .as_ref()
                    .is_some_and(|status| status.is_followed),
                true,
                previous_status
                    .as_ref()
                    .is_some_and(|status| status.is_watched),
            );

            upsert_channel_cache_candidate(
                cache,
                &candidate,
                user.as_ref(),
                live_streams.get(&candidate.login).cloned(),
                previous_status.as_ref(),
            );
            true
        },
    );

    Ok(())
}

fn valid_twitch_login(login: &str) -> bool {
    !login.is_empty()
        && login.len() <= 25
        && login
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

pub(super) async fn resolve_watched_twitch_channel(
    app_handle: AppHandle,
    engine: Arc<ChatEngine>,
    login: String,
) -> Result<types::ChannelStatus, String> {
    let login = normalize_channel_login(login.trim().trim_start_matches(['#', '@']));
    if !valid_twitch_login(&login) {
        return Err("Enter a valid Twitch username (letters, numbers, and underscores).".into());
    }
    if !engine.active() {
        return Err("Sign in to add channels.".into());
    }

    let _request = app_handle
        .state::<NetworkRuntime>()
        .request_guard(&app_handle, "twitch")
        .await;
    let manager = app_handle.state::<TokenManager>();
    let snapshot = manager
        .active_snapshot()
        .await
        .ok_or("Sign in again to add channels.")?;
    let snapshot = manager
        .ready_token_for_session(&snapshot.identity)
        .await
        .map_err(|_| "Could not authenticate with Twitch. Try again.".to_owned())?;
    let client = app_handle.state::<HelixClient<'static, reqwest::Client>>();
    let user = client
        .get_user_from_login(login.as_str(), &snapshot.token)
        .await
        .map_err(|error| {
            let failure = network::Failure::helix(error);
            warn!(category = failure.category, "watched channel lookup failed");
            "Could not look up that channel on Twitch. Try again.".to_owned()
        })?
        .ok_or_else(|| format!("Channel \"{login}\" was not found on Twitch."))?;

    let canonical_login = normalize_channel_login(user.login.as_str());
    let live_streams = fetch_live_streams_for_logins(
        client.inner(),
        std::slice::from_ref(&canonical_login),
        &snapshot.token,
    )
    .await
    .map_err(|error| {
        let failure = network::Failure::helix(error);
        warn!(
            category = failure.category,
            "watched channel stream lookup failed"
        );
        "Could not check channel status on Twitch. Try again.".to_owned()
    })?;
    let stream = live_streams.get(&canonical_login).cloned();
    let stream_id = stream.as_ref().map(|stream| stream.id.clone());

    let mut resolved_status = None;
    app_handle.state::<ChatRuntime>().update_directory(
        &app_handle,
        &engine,
        TWITCH,
        true,
        |cache| {
            let previous_status = cache.channels.get(&canonical_login).cloned();
            let candidate = ChannelCacheCandidate::new(
                user.id.to_string(),
                canonical_login.clone(),
                user.display_name.to_string(),
                previous_status
                    .as_ref()
                    .is_some_and(|status| status.is_followed),
                previous_status
                    .as_ref()
                    .is_some_and(|status| status.is_joined),
                true,
            );
            upsert_channel_cache_candidate(
                cache,
                &candidate,
                Some(&user),
                stream.clone(),
                previous_status.as_ref(),
            );
            resolved_status = cache.channels.get(&canonical_login).cloned();
            true
        },
    );
    let status = resolved_status.ok_or_else(|| "chat session ended".to_owned())?;
    engine.seed_went_live_channel(TWITCH, &canonical_login, stream_id.as_deref());
    Ok(status)
}

#[allow(clippy::result_large_err)]
async fn fetch_live_streams_for_logins<C: twitch_api::HttpClient>(
    client: &HelixClient<'_, C>,
    logins: &[String],
    token: &twitch_oauth2::UserToken,
) -> Result<HashMap<String, types::Stream>, twitch_api::helix::ClientRequestError<C::Error>> {
    if logins.is_empty() {
        return Ok(HashMap::new());
    }

    let login_collection = twitch_api::types::Collection::from(logins);
    let streams: Vec<twitch_api::helix::streams::Stream> = client
        .get_streams_from_logins(&login_collection, token)
        .try_collect()
        .await?;

    Ok(streams
        .into_iter()
        .map(|stream| {
            let stream = types::Stream::from(stream);
            (normalize_channel_login(&stream.user_login), stream)
        })
        .collect())
}

#[cfg(test)]
const CHANNEL_CACHE_POLL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

#[derive(Debug)]
struct ChannelCacheRequestError {
    category: &'static str,
    status: Option<u16>,
}

impl std::fmt::Display for ChannelCacheRequestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} status={:?}", self.category, self.status)
    }
}

impl std::error::Error for ChannelCacheRequestError {}

fn channel_cache_request_category(error: &(dyn std::error::Error + 'static)) -> &'static str {
    if let Some(error) = error.downcast_ref::<reqwest::Error>() {
        if error.is_timeout() {
            "timeout"
        } else if error.is_connect() {
            "connect"
        } else if error.is_body() {
            "response_body"
        } else {
            "request"
        }
    } else if let Some(error) = error.downcast_ref::<std::io::Error>() {
        match error.kind() {
            std::io::ErrorKind::TimedOut => "timeout",
            std::io::ErrorKind::NotConnected
            | std::io::ErrorKind::ConnectionRefused
            | std::io::ErrorKind::ConnectionReset
            | std::io::ErrorKind::ConnectionAborted => "connect",
            _ => "request",
        }
    } else {
        "request"
    }
}

struct ChannelCacheTransport<'a, C> {
    inner: &'a C,
    timeout: std::time::Duration,
}

impl<'a, C: twitch_api::HttpClient> twitch_api::HttpClient for ChannelCacheTransport<'a, C> {
    type Error = ChannelCacheRequestError;

    fn req(
        &self,
        request: twitch_api::client::Request,
    ) -> impl std::future::Future<Output = Result<twitch_api::client::Response, Self::Error>>
           + Send
           + use<'a, C> {
        let response = self.inner.req(request);
        let timeout = self.timeout;
        async move {
            let response = tokio::time::timeout(timeout, response)
                .await
                .map_err(|_| ChannelCacheRequestError {
                    category: "timeout",
                    status: None,
                })?
                .map_err(|error| ChannelCacheRequestError {
                    category: channel_cache_request_category(&error),
                    status: None,
                })?;
            // Capture HTTP status before Helix substitutes the JSON error status.
            if !response.status().is_success() {
                return Err(ChannelCacheRequestError {
                    category: "http",
                    status: Some(response.status().as_u16()),
                });
            }
            Ok(response)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ChannelCacheFetchError {
    operation: &'static str,
    category: &'static str,
    status: Option<u16>,
}

impl ChannelCacheFetchError {
    fn from_helix(
        operation: &'static str,
        error: twitch_api::helix::ClientRequestError<ChannelCacheRequestError>,
    ) -> Self {
        use twitch_api::helix::{ClientRequestError, HelixRequestGetError};

        let (category, status) = match error {
            ClientRequestError::HelixRequestGetError(
                HelixRequestGetError::DeserializeError(_, _, _, status)
                | HelixRequestGetError::InvalidResponse { status, .. },
            ) => ("response", Some(status.as_u16())),
            ClientRequestError::HelixRequestGetError(_) => ("response", None),
            ClientRequestError::RequestError(error) => (error.category, error.status),
            ClientRequestError::CreateRequestError(_) => ("request_build", None),
            _ => ("response", None),
        };
        Self {
            operation,
            category,
            status,
        }
    }

    fn is_auth_rejection(&self) -> bool {
        self.status == Some(401)
    }

    fn is_session_unavailable(&self) -> bool {
        self.category == "session_unavailable"
    }

    fn session_unavailable() -> Self {
        Self {
            operation: "poll",
            category: "session_unavailable",
            status: None,
        }
    }
}

impl std::fmt::Display for ChannelCacheFetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "operation={} category={}", self.operation, self.category)?;
        if let Some(status) = self.status {
            write!(f, " status={status}")?;
        }
        Ok(())
    }
}

#[derive(Debug)]
pub(super) struct ChannelCachePollError {
    failure: ChannelCacheFetchError,
    identity: Option<token::TokenIdentity>,
}

#[derive(Debug)]
struct ChannelCachePollUpdate {
    channels: Vec<twitch_api::helix::channels::FollowedBroadcaster>,
    cache: types::ProviderChannelCache,
}

pub(super) async fn poll_channel_cache(
    app_handle: &AppHandle,
    polling_engine: &Arc<ChatEngine>,
) -> Result<(), ChannelCachePollError> {
    if !polling_engine.active() {
        return Err(ChannelCachePollError {
            failure: ChannelCacheFetchError::session_unavailable(),
            identity: None,
        });
    }
    let snapshot = app_handle
        .state::<TokenManager>()
        .active_snapshot()
        .await
        .ok_or_else(|| ChannelCachePollError {
            failure: ChannelCacheFetchError::session_unavailable(),
            identity: None,
        })?;
    poll_channel_cache_with_token(
        app_handle,
        snapshot.token,
        &snapshot.identity,
        polling_engine,
    )
    .await
    .map_err(|failure| ChannelCachePollError {
        failure,
        identity: Some(snapshot.identity),
    })
}

async fn poll_channel_cache_with_token(
    app_handle: &AppHandle,
    token: twitch_oauth2::UserToken,
    identity: &token::TokenIdentity,
    polling_engine: &Arc<ChatEngine>,
) -> Result<(), ChannelCacheFetchError> {
    let client = app_handle.state::<HelixClient<'static, reqwest::Client>>();
    let client = client.inner();
    let state_syncer = app_handle.state::<StateSyncer>();
    let current_settings = app_settings(state_syncer.inner());
    let channel_cache_settings = current_settings.channel_cache;
    let watched_logins = current_settings
        .notifications
        .watched_logins_for(TWITCH.as_str());
    let watched_set: HashSet<String> = watched_logins
        .iter()
        .map(|login| normalize_channel_login(login))
        .collect();
    let runtime = app_handle.state::<ChatRuntime>();
    let previous_cache = runtime.directory_for(polling_engine, TWITCH);
    if previous_cache.load_state != types::ChannelCacheLoadState::Ready
        && previous_cache.load_state != types::ChannelCacheLoadState::Loading
    {
        set_channel_cache_load_state(
            app_handle,
            polling_engine,
            types::ChannelCacheLoadState::Loading,
        );
    }
    let desired_channels = {
        let eventsub_manager = app_handle
            .state::<SharedEventSubManager>()
            .lock()
            .await
            .clone();
        eventsub_manager.desired_channels_snapshot()
    };

    let mut joined_map: HashMap<String, ChannelCacheCandidate> = HashMap::new();
    for (login, id) in desired_channels {
        let login = normalize_channel_login(&login);
        let display_name = previous_cache
            .channels
            .get(&login)
            .map(|status| status.display_name.clone())
            .unwrap_or_else(|| login.clone());
        joined_map.insert(
            login.clone(),
            ChannelCacheCandidate::joined(id.to_string(), login, display_name),
        );
    }
    {
        let state = polling_engine.state.lock().unwrap();
        if let Some(rooms) = state.providers.get(&TWITCH) {
            for login in &rooms.membership.foreground {
                let login = normalize_channel_login(login);
                if joined_map.contains_key(&login) {
                    continue;
                }
                if let Some(room) = rooms.directory.get(&login) {
                    joined_map.insert(
                        login.clone(),
                        ChannelCacheCandidate::joined(
                            room.broadcaster_id.clone(),
                            login,
                            room.broadcaster_name.clone(),
                        ),
                    );
                } else if let Some(status) = previous_cache.channels.get(&login) {
                    joined_map.insert(
                        login.clone(),
                        ChannelCacheCandidate::joined(
                            status.broadcaster_id.clone(),
                            login,
                            status.display_name.clone(),
                        ),
                    );
                }
            }
        }
    }
    let joined_candidates: Vec<ChannelCacheCandidate> = joined_map.into_values().collect();

    debug!("polling channel cache");
    let fetched = fetch_channel_cache(
        client,
        &token,
        channel_cache_settings,
        &previous_cache,
        joined_candidates,
        &watched_logins,
        std::time::Duration::from_secs(current_settings.network.request_timeout_secs),
    )
    .await?;
    let token_manager = app_handle.state::<TokenManager>();
    let _session = token_manager
        .guard_active_session(identity)
        .await
        .ok_or_else(ChannelCacheFetchError::session_unavailable)?;
    let mut published_channels: Option<HashMap<String, types::ChannelStatus>> = None;
    complete_channel_cache_poll(
        async { Ok(fetched) },
        |ChannelCachePollUpdate {
             channels,
             mut cache,
         }| {
            runtime.update_directory(app_handle, polling_engine, TWITCH, true, |current_cache| {
                let mut state = polling_engine.state.lock().unwrap();
                let rooms = state.rooms_for_mut(TWITCH);
                for login in &rooms.membership.foreground {
                    let login = normalize_channel_login(login);
                    if let std::collections::hash_map::Entry::Vacant(entry) =
                        cache.channels.entry(login)
                    {
                        if let Some(existing) = current_cache.channels.get(entry.key()) {
                            let mut preserved = existing.clone();
                            preserved.is_followed = false;
                            preserved.is_joined = true;
                            preserved.is_watched = watched_set.contains(entry.key());
                            entry.insert(preserved);
                        }
                    }
                }
                rooms.membership.followed = channels
                    .iter()
                    .map(|channel| {
                        let login = normalize_channel_login(channel.broadcaster_login.as_str());
                        let live = cache
                            .channels
                            .get(&login)
                            .is_some_and(|status| status.is_live);
                        (login, live)
                    })
                    .collect();
                for channel in &channels {
                    let login = normalize_channel_login(channel.broadcaster_login.as_str());
                    rooms.directory.insert(
                        login.clone(),
                        types::ChatRoomInfo {
                            broadcaster_id: channel.broadcaster_id.to_string(),
                            broadcaster_login: login,
                            broadcaster_name: channel.broadcaster_name.to_string(),
                        },
                    );
                }
                published_channels = Some(cache.channels.clone());
                *current_cache = cache;
                true
            });
            if let Some(channels) = published_channels.as_ref() {
                let alerts = polling_engine.observe_went_live_poll(TWITCH, channels);
                #[cfg(not(any(target_os = "android", target_os = "ios")))]
                for alert in alerts {
                    if polling_engine.active() {
                        alert.show(app_handle, polling_engine);
                    }
                }
                #[cfg(any(target_os = "android", target_os = "ios"))]
                drop(alerts);
            }
            polling_engine.wake();
            app_handle
                .state::<NetworkRuntime>()
                .recovered(app_handle, "channels.refresh");
        },
    )
    .await
}

async fn complete_channel_cache_poll(
    fetch: impl std::future::Future<Output = Result<ChannelCachePollUpdate, ChannelCacheFetchError>>,
    publish: impl FnOnce(ChannelCachePollUpdate),
) -> Result<(), ChannelCacheFetchError> {
    let update = fetch.await?;
    publish(update);
    Ok(())
}

async fn fetch_channel_cache<C: twitch_api::HttpClient + Send + Sync>(
    client: &HelixClient<'_, C>,
    token: &twitch_oauth2::UserToken,
    settings: types::ChannelCacheSettings,
    previous_cache: &types::ProviderChannelCache,
    joined_candidates: Vec<ChannelCacheCandidate>,
    watched_logins: &[String],
    timeout: std::time::Duration,
) -> Result<ChannelCachePollUpdate, ChannelCacheFetchError> {
    let client = HelixClient::with_client(ChannelCacheTransport {
        inner: client.get_client(),
        timeout,
    });
    let followed_req =
        twitch_api::helix::channels::GetFollowedChannels::user_id(token.user_id.as_str())
            .first(100);
    let channels: Vec<twitch_api::helix::channels::FollowedBroadcaster> =
        twitch_api::helix::make_stream(
            followed_req,
            token,
            &client,
            std::collections::VecDeque::from,
        )
        .try_collect()
        .await
        .map_err(|error| ChannelCacheFetchError::from_helix("followed_channels", error))?;

    let followed_candidates: Vec<ChannelCacheCandidate> = channels
        .iter()
        .map(|channel| {
            ChannelCacheCandidate::followed(
                channel.broadcaster_id.to_string(),
                channel.broadcaster_login.to_string(),
                channel.broadcaster_name.to_string(),
            )
        })
        .collect();
    let known_logins: HashSet<String> = followed_candidates
        .iter()
        .chain(joined_candidates.iter())
        .map(|candidate| candidate.login.clone())
        .collect();
    let mut watched_set = HashSet::new();
    let mut watched_candidates = Vec::new();
    let mut unresolved_watched_logins = Vec::new();
    for raw_login in watched_logins {
        let login = normalize_channel_login(raw_login);
        if login.is_empty() || !watched_set.insert(login.clone()) {
            continue;
        }
        if known_logins.contains(&login) {
            continue;
        }
        if let Some(existing) = previous_cache
            .channels
            .get(&login)
            .filter(|status| !status.broadcaster_id.is_empty())
        {
            watched_candidates.push(ChannelCacheCandidate::watched(
                existing.broadcaster_id.clone(),
                login,
                existing.display_name.clone(),
            ));
        } else if valid_twitch_login(&login) {
            unresolved_watched_logins.push(login);
        }
    }
    unresolved_watched_logins.sort();

    let mut users: HashMap<String, twitch_api::helix::users::User> = HashMap::new();
    if !unresolved_watched_logins.is_empty() {
        let login_chunks = unresolved_watched_logins
            .chunks(settings.user_lookup_chunk_size)
            .map(|chunk| {
                let logins: Vec<String> = chunk.to_vec();
                let client = &client;
                async move {
                    let login_collection = twitch_api::types::Collection::from(logins);
                    client
                        .get_users_from_logins(&login_collection, token)
                        .try_collect::<Vec<twitch_api::helix::users::User>>()
                        .await
                        .map_err(|error| ChannelCacheFetchError::from_helix("users", error))
                }
            });
        for chunk_users in futures::future::try_join_all(login_chunks).await? {
            for user in chunk_users {
                let login = normalize_channel_login(user.login.as_str());
                watched_candidates.push(ChannelCacheCandidate::watched(
                    user.id.to_string(),
                    login.clone(),
                    user.display_name.to_string(),
                ));
                users.insert(login, user);
            }
        }
    }

    let candidates = merge_channel_cache_candidates(
        followed_candidates,
        joined_candidates,
        watched_candidates,
        &watched_set,
    );

    let remaining_candidates: Vec<&ChannelCacheCandidate> = candidates
        .iter()
        .filter(|candidate| !users.contains_key(&candidate.login))
        .collect();
    let user_chunks = remaining_candidates
        .chunks(settings.user_lookup_chunk_size)
        .map(|chunk| {
            let ids: Vec<twitch_api::types::UserId> = chunk
                .iter()
                .map(|candidate| twitch_api::types::UserId::new(candidate.broadcaster_id.clone()))
                .collect();
            let client = &client;
            async move {
                let id_collection = twitch_api::types::Collection::from(ids);
                client
                    .get_users_from_ids(&id_collection, token)
                    .try_collect::<Vec<twitch_api::helix::users::User>>()
                    .await
                    .map_err(|error| ChannelCacheFetchError::from_helix("users", error))
            }
        });
    for chunk_users in futures::future::try_join_all(user_chunks).await? {
        for user in chunk_users {
            users.insert(normalize_channel_login(user.login.as_str()), user);
        }
    }

    let logins: Vec<String> = candidates
        .iter()
        .map(|candidate| candidate.login.clone())
        .collect();
    let live_streams = fetch_live_streams_for_logins(&client, &logins, token)
        .await
        .map_err(|error| ChannelCacheFetchError::from_helix("streams", error))?;
    let cache = channel_cache_from_candidates(&candidates, &users, &live_streams, previous_cache);

    Ok(ChannelCachePollUpdate { channels, cache })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ChannelCachePollAction {
    Stop,
    RetryImmediately,
    WaitForNextPoll,
}

pub(super) async fn handle_channel_cache_poll_error(
    app_handle: &AppHandle,
    engine: &ChatEngine,
    context: &str,
    failure: ChannelCachePollError,
    can_retry_immediately: bool,
) -> ChannelCachePollAction {
    let mut action = channel_cache_poll_action(
        &failure,
        async {
            let identity = failure
                .identity
                .as_ref()
                .ok_or(token::RecoveryError::SessionChanged)?;
            app_handle
                .state::<TokenManager>()
                .recover_rejected_token(identity)
                .await
                .map(|_| ())
        },
        |failure| async move {
            clear_auth_for_engine(app_handle, Some(&failure.identity), Some(engine)).await;
        },
    )
    .await;
    if action == ChannelCachePollAction::RetryImmediately && !can_retry_immediately {
        action = ChannelCachePollAction::WaitForNextPoll;
    }
    if action != ChannelCachePollAction::WaitForNextPoll {
        return action;
    }

    let state_syncer = app_handle.state::<StateSyncer>();
    set_channel_cache_load_state(app_handle, engine, types::ChannelCacheLoadState::Error);
    let has_cached_follows = app_handle
        .state::<ChatRuntime>()
        .directory_for(engine, TWITCH)
        .channels
        .values()
        .any(|status| status.is_followed);

    if !engine.active() {
        return ChannelCachePollAction::Stop;
    }
    let error = failure.failure;
    let retryable = error.is_auth_rejection()
        || error.status.map_or_else(
            || {
                matches!(
                    error.category,
                    "timeout" | "connect" | "response_body" | "request"
                )
            },
            |status| status == 408 || status == 429 || (500..600).contains(&status),
        );
    let failure = network::Failure::new(
        error.category,
        format!("Channel list refresh failed ({}).", error.category),
        retryable,
    );
    app_handle.state::<NetworkRuntime>().failed(
        app_handle,
        "channels.refresh",
        "Channel list",
        &failure,
        has_cached_follows,
        false,
        Some(
            app_settings(state_syncer.inner())
                .channel_cache
                .poll_interval(),
        ),
    );
    if !retryable {
        error!("{context} channel cache poll failed: {error}");
    }
    ChannelCachePollAction::WaitForNextPoll
}

async fn channel_cache_poll_action<F: std::future::Future<Output = ()>>(
    failure: &ChannelCachePollError,
    recovery: impl std::future::Future<Output = Result<(), token::RecoveryError>>,
    clear_auth: impl FnOnce(token::AuthFailure) -> F,
) -> ChannelCachePollAction {
    if failure.identity.is_none() || failure.failure.is_session_unavailable() {
        return ChannelCachePollAction::Stop;
    }
    if failure.failure.is_auth_rejection() {
        match recovery.await {
            Ok(_) => {
                info!("channel cache token recovered; retrying poll immediately");
                return ChannelCachePollAction::RetryImmediately;
            }
            Err(token::RecoveryError::ReauthenticationRequired(failure)) => {
                clear_auth(failure).await;
                return ChannelCachePollAction::Stop;
            }
            Err(token::RecoveryError::SessionChanged) => return ChannelCachePollAction::Stop,
            Err(error) => {
                warn!(operation = "channel_cache_recovery", "{error}");
                return ChannelCachePollAction::WaitForNextPoll;
            }
        }
    }

    ChannelCachePollAction::WaitForNextPoll
}

#[cfg(test)]
async fn run_channel_cache_poll_loop<P, E>(
    settings: impl Fn() -> types::ChannelCacheSettings,
    poll: impl FnMut() -> P,
    handle_error: impl FnMut(&'static str, ChannelCachePollError, bool) -> E,
) where
    P: std::future::Future<Output = Result<(), ChannelCachePollError>>,
    E: std::future::Future<Output = ChannelCachePollAction>,
{
    run_channel_cache_poll_loop_with_wake(settings, poll, handle_error, None).await;
}

pub(super) async fn run_channel_cache_poll_loop_with_wake<P, E>(
    settings: impl Fn() -> types::ChannelCacheSettings,
    mut poll: impl FnMut() -> P,
    mut handle_error: impl FnMut(&'static str, ChannelCachePollError, bool) -> E,
    wake: Option<Arc<tokio::sync::Notify>>,
) where
    P: std::future::Future<Output = Result<(), ChannelCachePollError>>,
    E: std::future::Future<Output = ChannelCachePollAction>,
{
    let mut context = "initial";
    let mut immediate_retry_used = false;
    loop {
        match poll().await {
            Ok(()) => {
                immediate_retry_used = false;
            }
            Err(error) => match handle_error(context, error, !immediate_retry_used).await {
                ChannelCachePollAction::Stop => return,
                ChannelCachePollAction::RetryImmediately if !immediate_retry_used => {
                    immediate_retry_used = true;
                    continue;
                }
                ChannelCachePollAction::RetryImmediately
                | ChannelCachePollAction::WaitForNextPoll => {
                    immediate_retry_used = false;
                }
            },
        }
        context = "recurring";
        loop {
            let manual = if let Some(wake) = &wake {
                tokio::select! {
                    _ = tokio::time::sleep(settings().poll_interval()) => false,
                    _ = wake.notified() => true,
                }
            } else {
                tokio::time::sleep(settings().poll_interval()).await;
                false
            };
            if manual || settings().recurring_poll_enabled {
                break;
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../channel_cache_poll_tests.rs"]
mod channel_cache_poll_tests;

#[cfg(test)]
mod directory_tests {
    use super::*;

    fn stream(login: &str, title: &str) -> types::Stream {
        types::Stream {
            game_id: "game-id".to_owned(),
            game_name: "Game".to_owned(),
            id: format!("stream-{login}"),
            language: "en".to_owned(),
            is_mature: false,
            started_at: "2026-01-01T00:00:00Z".to_owned(),
            tags: Vec::new(),
            thumbnail_url: String::new(),
            title: title.to_owned(),
            user_id: format!("user-{login}"),
            user_name: login.to_owned(),
            user_login: login.to_owned(),
            viewer_count: 42,
        }
    }

    #[test]
    fn merged_channel_cache_candidates_keep_followed_metadata() {
        let watched_set = HashSet::from(["maya".to_owned(), "watcher".to_owned()]);
        let candidates = merge_channel_cache_candidates(
            vec![ChannelCacheCandidate::followed(
                "1".to_owned(),
                "Maya".to_owned(),
                "Maya Followed".to_owned(),
            )],
            vec![
                ChannelCacheCandidate::joined(
                    "1".to_owned(),
                    "maya".to_owned(),
                    "Maya Joined".to_owned(),
                ),
                ChannelCacheCandidate::joined(
                    "2".to_owned(),
                    "luna".to_owned(),
                    "Luna Joined".to_owned(),
                ),
            ],
            vec![ChannelCacheCandidate::watched(
                "3".to_owned(),
                "watcher".to_owned(),
                "Watcher".to_owned(),
            )],
            &watched_set,
        );

        assert_eq!(candidates.len(), 3);
        assert_eq!(candidates[0].login, "luna");
        assert_eq!(candidates[0].display_name, "Luna Joined");
        assert!(!candidates[0].is_followed);
        assert!(candidates[0].is_joined);
        assert!(!candidates[0].is_watched);
        assert_eq!(candidates[1].login, "maya");
        assert_eq!(candidates[1].display_name, "Maya Followed");
        assert!(candidates[1].is_followed);
        assert!(candidates[1].is_joined);
        assert!(candidates[1].is_watched);
        assert_eq!(candidates[2].login, "watcher");
        assert!(!candidates[2].is_followed);
        assert!(!candidates[2].is_joined);
        assert!(candidates[2].is_watched);
    }

    #[test]
    fn channel_cache_from_candidates_marks_live_and_offline_channels() {
        let candidates = vec![
            ChannelCacheCandidate::new(
                "1".to_owned(),
                "maya".to_owned(),
                "Maya".to_owned(),
                true,
                true,
                false,
            ),
            ChannelCacheCandidate::followed("2".to_owned(), "luna".to_owned(), "Luna".to_owned()),
        ];
        let live_streams = HashMap::from([("maya".to_owned(), stream("maya", "Live title"))]);

        let cache = channel_cache_from_candidates(
            &candidates,
            &HashMap::new(),
            &live_streams,
            &types::ProviderChannelCache::default(),
        );

        assert_eq!(cache.load_state, types::ChannelCacheLoadState::Ready);
        assert!(cache.last_refreshed_at.is_some());

        let live = cache.channels.get("maya").unwrap();
        assert!(live.is_live);
        assert!(live.is_followed);
        assert!(live.is_joined);
        assert_eq!(live.stream.as_ref().unwrap().title, "Live title");

        let offline = cache.channels.get("luna").unwrap();
        assert!(!offline.is_live);
        assert!(offline.is_followed);
        assert!(!offline.is_joined);
        assert!(offline.stream.is_none());
        assert_eq!(offline.display_name, "Luna");
    }

    #[test]
    fn sanitize_hydrated_and_persisted_channel_cache_strips_ephemeral_state() {
        let mut cache = types::ProviderChannelCache {
            channels: HashMap::new(),
            load_state: types::ChannelCacheLoadState::Ready,
            last_refreshed_at: Some(1_700_000_000_000),
        };
        cache.channels.insert(
            "maya".to_owned(),
            types::ChannelStatus {
                broadcaster_id: "1".to_owned(),
                login: "maya".to_owned(),
                display_name: "Maya".to_owned(),
                is_followed: true,
                is_joined: true,
                ..Default::default()
            },
        );
        cache.channels.insert(
            "guest".to_owned(),
            types::ChannelStatus {
                broadcaster_id: "2".to_owned(),
                login: "guest".to_owned(),
                display_name: "Guest".to_owned(),
                is_followed: false,
                is_joined: true,
                is_watched: false,
                ..Default::default()
            },
        );
        cache.channels.insert(
            "watcher".to_owned(),
            types::ChannelStatus {
                broadcaster_id: "3".to_owned(),
                login: "watcher".to_owned(),
                display_name: "Watcher".to_owned(),
                is_followed: false,
                is_joined: true,
                is_watched: true,
                ..Default::default()
            },
        );

        let hydrated =
            sanitize_hydrated_channel_cache(cache.clone(), types::ChannelCacheLoadState::Loading);
        assert_eq!(hydrated.load_state, types::ChannelCacheLoadState::Loading);
        assert_eq!(hydrated.last_refreshed_at, Some(1_700_000_000_000));
        assert_eq!(hydrated.channels.len(), 2);
        assert!(hydrated.channels["maya"].is_followed);
        assert!(!hydrated.channels["maya"].is_joined);
        assert!(!hydrated.channels.contains_key("guest"));
        assert!(hydrated.channels["watcher"].is_watched);
        assert!(!hydrated.channels["watcher"].is_joined);

        let persisted = persisted_channel_directory(&cache);
        assert_eq!(persisted.load_state, types::ChannelCacheLoadState::Idle);
        assert_eq!(persisted.last_refreshed_at, Some(1_700_000_000_000));
        assert_eq!(persisted.channels.len(), 2);
        assert!(!persisted.channels["maya"].is_joined);
        assert!(persisted.channels["watcher"].is_watched);
        assert!(!persisted.channels["watcher"].is_joined);
    }

    #[test]
    fn channel_cache_tracks_partner_status_and_preserves_it_without_user_metadata() {
        let candidate =
            ChannelCacheCandidate::followed("1".to_owned(), "maya".to_owned(), "Maya".to_owned());
        let mut cache = types::ProviderChannelCache::default();
        for (broadcaster_type, expected) in [("partner", true), ("affiliate", false), ("", false)] {
            let user: twitch_api::helix::users::User = serde_json::from_value(serde_json::json!({
                "id": "1", "login": "maya", "display_name": "Maya", "type": "",
                "broadcaster_type": broadcaster_type, "description": "", "profile_image_url": "",
                "offline_image_url": "", "view_count": 0, "created_at": "2026-01-01T00:00:00Z"
            }))
            .unwrap();
            upsert_channel_cache_candidate(&mut cache, &candidate, Some(&user), None, None);
            assert_eq!(cache.channels["maya"].is_partner, expected);
            let previous = cache.channels["maya"].clone();
            upsert_channel_cache_candidate(&mut cache, &candidate, None, None, Some(&previous));
            assert_eq!(cache.channels["maya"].is_partner, expected);
        }
    }

    #[test]
    fn channel_cache_refresh_clears_previous_partner_status_for_a_non_partner() {
        let candidate =
            ChannelCacheCandidate::followed("1".to_owned(), "maya".to_owned(), "Maya".to_owned());
        let previous = types::ChannelStatus {
            is_partner: true,
            ..Default::default()
        };
        let user: twitch_api::helix::users::User = serde_json::from_value(serde_json::json!({
            "id": "1", "login": "maya", "display_name": "Maya", "type": "",
            "broadcaster_type": "affiliate", "description": "", "profile_image_url": "",
            "offline_image_url": "", "view_count": 0, "created_at": "2026-01-01T00:00:00Z"
        }))
        .unwrap();
        let mut cache = types::ProviderChannelCache::default();
        upsert_channel_cache_candidate(&mut cache, &candidate, Some(&user), None, Some(&previous));
        assert!(!cache.channels["maya"].is_partner);
    }

    #[test]
    fn channel_cache_without_partner_field_remains_readable() {
        let cache: types::ProviderChannelCache = serde_json::from_value(serde_json::json!({
            "channels": { "maya": { "broadcaster_id": "1", "login": "maya", "display_name": "Maya",
                "profile_image_url": "", "is_live": false, "stream": null } }
        }))
        .unwrap();
        assert_eq!(cache.load_state, types::ChannelCacheLoadState::Idle);
        assert_eq!(cache.last_refreshed_at, None);
        assert!(!cache.channels["maya"].is_partner);
        assert!(!cache.channels["maya"].is_followed);
        assert!(!cache.channels["maya"].is_joined);
    }
}
