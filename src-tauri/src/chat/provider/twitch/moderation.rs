use super::TWITCH;
use crate::chat::moderation::{ModeratedChannelsSyncStatus, ModerationScopeGrants};
use crate::chat::ChatEngine;
use crate::token::{RecoveryError, TokenIdentity, TokenManager};
use crate::{app_settings, clear_auth_for_engine};
use futures::TryStreamExt;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Manager};
use tauri_svelte_synced_store::StateSyncer;
use tokio::sync::Notify;
use tracing::{debug, warn};
use twitch_api::helix::moderation::GetModeratedChannelsRequest;
use twitch_api::HelixClient;

#[derive(Debug)]
struct ModerationRequestError {
    category: &'static str,
    status: Option<u16>,
}

impl std::fmt::Display for ModerationRequestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} status={:?}", self.category, self.status)
    }
}

impl std::error::Error for ModerationRequestError {}

fn request_category(error: &(dyn std::error::Error + 'static)) -> &'static str {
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

struct ModerationTransport<'a, C> {
    inner: &'a C,
    timeout: Duration,
}

impl<'a, C: twitch_api::HttpClient> twitch_api::HttpClient for ModerationTransport<'a, C> {
    type Error = ModerationRequestError;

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
                .map_err(|_| ModerationRequestError {
                    category: "timeout",
                    status: None,
                })?
                .map_err(|error| ModerationRequestError {
                    category: request_category(&error),
                    status: None,
                })?;
            if !response.status().is_success() {
                return Err(ModerationRequestError {
                    category: "http",
                    status: Some(response.status().as_u16()),
                });
            }
            Ok(response)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ModerationLookupError {
    Unauthorized,
    Forbidden,
    Transient {
        category: &'static str,
        status: Option<u16>,
    },
}

impl ModerationLookupError {
    fn from_helix(error: twitch_api::helix::ClientRequestError<ModerationRequestError>) -> Self {
        use twitch_api::helix::{ClientRequestError, HelixRequestGetError};
        let (category, status) = match error {
            ClientRequestError::RequestError(err) => (err.category, err.status),
            ClientRequestError::HelixRequestGetError(
                HelixRequestGetError::DeserializeError(_, _, _, status)
                | HelixRequestGetError::InvalidResponse { status, .. },
            ) => ("response", Some(status.as_u16())),
            ClientRequestError::HelixRequestGetError(_) => ("response", None),
            ClientRequestError::CreateRequestError(_) => ("request_build", None),
            _ => ("response", None),
        };
        match status {
            Some(401) => Self::Unauthorized,
            Some(403) => Self::Forbidden,
            _ => Self::Transient { category, status },
        }
    }
}

pub(crate) async fn fetch_moderated_channels<C: twitch_api::HttpClient + Send + Sync>(
    client: &HelixClient<'_, C>,
    token: &twitch_oauth2::UserToken,
    timeout: Duration,
) -> Result<HashSet<String>, ModerationLookupError> {
    let transport_client = HelixClient::with_client(ModerationTransport {
        inner: client.get_client(),
        timeout,
    });
    let request = GetModeratedChannelsRequest::user_id(token.user_id.as_str()).first(100);
    let channels: Vec<twitch_api::helix::moderation::ModeratedChannel> =
        twitch_api::helix::make_stream(
            request,
            token,
            &transport_client,
            std::collections::VecDeque::from,
        )
        .try_collect()
        .await
        .map_err(ModerationLookupError::from_helix)?;

    Ok(channels
        .into_iter()
        .map(|channel| channel.broadcaster_id.to_string())
        .collect())
}

async fn sync_moderated_channels_once(
    app: &AppHandle,
    engine: &Arc<ChatEngine>,
    expected_account_id: &str,
) -> bool {
    if !engine.active() {
        return false;
    }
    let token_manager = app.state::<TokenManager>().inner().clone();
    let Some(public_token) = token_manager.active_public_token().await else {
        return false;
    };
    if public_token.user_id != expected_account_id {
        return false;
    }
    let grants = ModerationScopeGrants::from_scopes(public_token.scopes.as_deref());
    engine.configure_dynamic_moderation(TWITCH, expected_account_id.to_owned(), grants.clone());

    if !grants.scopes_known || !grants.read_moderated_channels {
        return true;
    }

    let Some(snapshot) = token_manager.active_snapshot().await else {
        return false;
    };
    if snapshot.identity.user_id != expected_account_id {
        return false;
    }

    let client = app
        .state::<HelixClient<'static, reqwest::Client>>()
        .inner()
        .clone();
    let timeout = Duration::from_secs(
        app_settings(app.state::<StateSyncer>().inner())
            .network
            .request_timeout_secs,
    );

    let result = fetch_moderated_channels(&client, &snapshot.token, timeout).await;
    handle_moderated_channels_result(app, engine, &token_manager, &snapshot.identity, result).await
}

async fn handle_moderated_channels_result(
    app: &AppHandle,
    engine: &Arc<ChatEngine>,
    token_manager: &TokenManager,
    identity: &TokenIdentity,
    result: Result<HashSet<String>, ModerationLookupError>,
) -> bool {
    if !engine.active() {
        return false;
    }
    match result {
        Ok(broadcaster_ids) => {
            if token_manager.guard_active_session(identity).await.is_none() {
                return false;
            }
            debug!(
                count = broadcaster_ids.len(),
                "updated Twitch moderated channel capabilities"
            );
            engine.replace_moderated_channels(TWITCH, broadcaster_ids);
            true
        }
        Err(ModerationLookupError::Forbidden) => {
            // 403 means missing scope or revoked grant; NEVER clear account credentials or basic chat.
            warn!("Twitch moderated channels lookup returned 403; marking scope unavailable");
            engine.set_moderated_channels_status(TWITCH, ModeratedChannelsSyncStatus::MissingScope);
            let manager = token_manager.clone();
            tauri::async_runtime::spawn(async move {
                let _ = manager.validate_active_token_now().await;
            });
            true
        }
        Err(ModerationLookupError::Unauthorized) => {
            match token_manager.recover_rejected_token(identity).await {
                Ok(_) => true,
                Err(RecoveryError::ReauthenticationRequired(failure)) => {
                    clear_auth_for_engine(app, Some(&failure.identity), Some(engine)).await;
                    false
                }
                Err(RecoveryError::SessionChanged) => false,
                Err(error) => {
                    warn!(operation = "moderated_channels_recovery", "{error}");
                    true
                }
            }
        }
        Err(ModerationLookupError::Transient { category, status }) => {
            warn!(
                category,
                status, "Twitch moderated channels lookup failed transiently"
            );
            // Keep previously loaded moderated channels intact; only report Error if never ready.
            engine.mark_moderated_channels_error_if_unready(TWITCH);
            true
        }
    }
}

pub(super) async fn run_twitch_moderation_coordinator(
    app: AppHandle,
    engine: Arc<ChatEngine>,
    account_id: String,
    wake: Arc<Notify>,
) {
    let token_manager = app.state::<TokenManager>().inner().clone();
    let mut token_changes = token_manager.subscribe_changes();

    if !sync_moderated_channels_once(&app, &engine, &account_id).await {
        return;
    }

    loop {
        if !engine.active() {
            break;
        }
        tokio::select! {
            changed = token_changes.changed() => {
                if changed.is_err() {
                    break;
                }
                if !sync_moderated_channels_once(&app, &engine, &account_id).await {
                    break;
                }
            }
            _ = wake.notified() => {
                if !sync_moderated_channels_once(&app, &engine, &account_id).await {
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use httpmock::{Method::GET, MockServer};
    use serde_json::json;
    use twitch_oauth2::{Scope, UserToken};

    #[derive(Clone)]
    struct MockClient {
        base: String,
        client: reqwest::Client,
    }

    impl twitch_api::client::Client for MockClient {
        type Error = reqwest::Error;

        fn req(
            &self,
            request: twitch_api::client::Request,
        ) -> impl std::future::Future<Output = Result<twitch_api::client::Response, Self::Error>>
               + Send
               + use<> {
            let base = self.base.clone();
            let client = self.client.clone();
            async move {
                let (parts, body) = request.into_parts();
                let url = format!("{base}{}", parts.uri.path_and_query().unwrap());
                let received = client
                    .request(parts.method, url)
                    .headers(parts.headers)
                    .body(body)
                    .send()
                    .await?;
                let status = received.status();
                let headers = received.headers().clone();
                let mut response = twitch_api::client::Response::new(received.bytes().await?);
                *response.status_mut() = status;
                *response.headers_mut() = headers;
                Ok(response)
            }
        }
    }

    fn mock_token() -> UserToken {
        UserToken::from_existing_unchecked(
            "access",
            Some("refresh".into()),
            "client",
            None,
            "moduser".into(),
            "100".into(),
            Some(vec![Scope::UserReadModeratedChannels]),
            Some(Duration::from_secs(3600)),
        )
    }

    #[tokio::test]
    async fn fetch_moderated_channels_collects_all_pages() {
        let server = MockServer::start();
        let page2 = server.mock(|when, then| {
            when.method(GET)
                .path("/helix/moderation/channels")
                .query_param("user_id", "100")
                .query_param("after", "cursor-page-2");
            then.status(200).json_body(json!({
                "data": [
                    {"broadcaster_id": "203", "broadcaster_login": "gamma", "broadcaster_name": "Gamma"}
                ],
                "pagination": {}
            }));
        });
        let page1 = server.mock(|when, then| {
            when.method(GET)
                .path("/helix/moderation/channels")
                .query_param("user_id", "100")
                .query_param("first", "100");
            then.status(200).json_body(json!({
                "data": [
                    {"broadcaster_id": "201", "broadcaster_login": "alpha", "broadcaster_name": "Alpha"},
                    {"broadcaster_id": "202", "broadcaster_login": "beta", "broadcaster_name": "Beta"}
                ],
                "pagination": {"cursor": "cursor-page-2"}
            }));
        });

        let client = HelixClient::with_client(MockClient {
            base: server.base_url(),
            client: reqwest::Client::new(),
        });
        let result = fetch_moderated_channels(&client, &mock_token(), Duration::from_secs(5))
            .await
            .unwrap();
        assert_eq!(
            result,
            HashSet::from(["201".to_owned(), "202".to_owned(), "203".to_owned()])
        );
        page1.assert_calls(1);
        page2.assert_calls(1);
    }

    #[tokio::test]
    async fn fetch_moderated_channels_classifies_403_401_and_transient_errors() {
        for (status, expected) in [
            (403, ModerationLookupError::Forbidden),
            (401, ModerationLookupError::Unauthorized),
            (
                429,
                ModerationLookupError::Transient {
                    category: "http",
                    status: Some(429),
                },
            ),
            (
                503,
                ModerationLookupError::Transient {
                    category: "http",
                    status: Some(503),
                },
            ),
        ] {
            let server = MockServer::start();
            server.mock(|when, then| {
                when.method(GET).path("/helix/moderation/channels");
                then.status(status).json_body(json!({
                    "error": "Error",
                    "status": status,
                    "message": "failed"
                }));
            });
            let client = HelixClient::with_client(MockClient {
                base: server.base_url(),
                client: reqwest::Client::new(),
            });
            let error = fetch_moderated_channels(&client, &mock_token(), Duration::from_secs(5))
                .await
                .unwrap_err();
            assert_eq!(error, expected, "status={status}");
        }
    }
}
