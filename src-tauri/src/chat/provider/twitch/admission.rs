use super::directory::set_channel_cache_joined;
use super::TWITCH;
use crate::chat::admission::{AdmissionAction, AdmissionCoordinator};
use crate::chat::membership::STEADY_ROOMS;
use crate::chat::runtime::ProviderEngineStatus;
use crate::chat::{ChatEngine, EngineStatus};
use crate::eventsub::{subscription_error_status, JoinOutcome};
use crate::token::{AuthFailure, RecoveryError, TokenIdentity};
use crate::{app_settings, SharedBadgeManager, SharedEmoteManager, SharedEventSubManager};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{async_runtime::JoinHandle, AppHandle, Emitter, Manager};

async fn stop_for_admission_auth_failure(
    engine: &ChatEngine,
    error: &str,
    recovery: impl std::future::Future<Output = Result<(), RecoveryError>>,
    clear_auth: impl FnOnce(AuthFailure),
) -> bool {
    if !engine.active() {
        return true;
    }
    if !crate::is_auth_failure_error(error) && !error.contains("AUTH_EXPIRED") {
        return false;
    }
    let result = recovery.await;
    if !engine.active() {
        return true;
    }
    match result {
        Ok(()) => false,
        Err(RecoveryError::SessionChanged) => true,
        Err(RecoveryError::ReauthenticationRequired(failure)) => {
            clear_auth(failure);
            true
        }
        Err(error) => {
            tracing::warn!(operation = "chat_admission_recovery", "{error}");
            false
        }
    }
}

async fn recover_failed_auth(
    app: &AppHandle,
    engine: &Arc<ChatEngine>,
    identity: &TokenIdentity,
    error: &str,
) -> bool {
    let token_manager = app.state::<crate::token::TokenManager>();
    stop_for_admission_auth_failure(
        engine,
        error,
        async {
            token_manager
                .recover_rejected_token(identity)
                .await
                .map(|_| ())
        },
        |failure| {
            let clear_app = app.clone();
            let engine = engine.clone();
            tauri::async_runtime::spawn(async move {
                crate::clear_auth_for_engine(&clear_app, Some(&failure.identity), Some(&engine))
                    .await;
            });
        },
    )
    .await
}

pub(in crate::chat) fn admission_action(
    engine: &ChatEngine,
    manager: &crate::eventsub::EventSubManager,
    coordinator: &mut AdmissionCoordinator,
    now: Instant,
) -> (Option<AdmissionAction>, usize, usize) {
    let desired: Vec<_> = manager
        .desired_channels_snapshot()
        .into_iter()
        .map(|(login, _)| login)
        .collect();
    let physical = manager.channels_with_subscriptions();
    let complete: HashSet<_> = physical
        .iter()
        .filter(|login| manager.channel_complete(login))
        .cloned()
        .collect();
    let mut state = engine.state.lock().unwrap();
    let policy = state.settings.collection_policy();
    let rooms = state.rooms_for_mut(TWITCH);
    let intended = rooms.membership.intended(policy);
    rooms
        .failures
        .retain(|login, _| intended.contains(login) || physical.contains(login));
    rooms.membership.unavailable = rooms
        .failures
        .iter()
        .filter(|(_, failure)| failure.retry_at > now)
        .map(|(login, _)| login.clone())
        .collect();
    rooms
        .membership
        .selected
        .retain(|login| complete.contains(login));
    let ranked = rooms.membership.ranked(policy);
    let eligible = ranked.len();
    let pending = ranked
        .iter()
        .take(STEADY_ROOMS)
        .filter(|login| !complete.contains(*login))
        .count();
    let action = coordinator.next_action(
        &rooms.membership,
        policy,
        &desired,
        &physical,
        &complete,
        now,
    );
    state.refresh_notice_roster_for(TWITCH);
    (action, eligible, pending)
}

pub(super) fn reconcile(app: AppHandle, engine: Arc<ChatEngine>) -> JoinHandle<()> {
    tauri::async_runtime::spawn(async move {
        let manager = app.state::<SharedEventSubManager>().lock().await.clone();
        let badges = app.state::<SharedBadgeManager>().lock().await.clone();
        let emotes = app.state::<SharedEmoteManager>().lock().await.clone();
        let client = app
            .state::<twitch_api::HelixClient<'static, reqwest::Client>>()
            .inner()
            .clone();
        let mut coordinator = AdmissionCoordinator::default();
        let mut hydrated = HashSet::new();
        let mut last_eviction_generation = engine.eviction_generation();
        while engine.active() {
            let current_eviction_generation = engine.eviction_generation();
            if current_eviction_generation != last_eviction_generation {
                hydrated.clear();
                last_eviction_generation = current_eviction_generation;
            }
            for (login, reason) in manager.take_room_failures() {
                let mut state = engine.state.lock().unwrap();
                if state
                    .rooms_for_mut(TWITCH)
                    .failures
                    .get(&login)
                    .is_none_or(|failure| failure.reason != reason)
                {
                    state.fail_room_for(TWITCH, &login, reason, Instant::now());
                }
                drop(state);
                coordinator.require_cleanup(&login);
                engine.wake();
            }
            let Some(snapshot) = app
                .state::<crate::token::TokenManager>()
                .active_snapshot()
                .await
            else {
                break;
            };
            if !engine.active() {
                break;
            }
            let token = snapshot.token;
            let (action, _, _) =
                admission_action(&engine, &manager, &mut coordinator, Instant::now());
            match action {
                Some(AdmissionAction::Leave { login, displaced }) => {
                    match manager
                        .clone()
                        .leave_chat(login.clone(), &client, token.clone())
                        .await
                    {
                        Ok(()) => {
                            coordinator.cleanup_succeeded(&login);
                            hydrated.remove(&login);
                            let still_foreground = {
                                let mut state = engine.state.lock().unwrap();
                                let rooms = state.rooms_for_mut(TWITCH);
                                rooms.membership.selected.remove(&login);
                                if displaced {
                                    rooms.membership.displaced(&login);
                                }
                                let foreground = rooms.membership.foreground.contains(&login);
                                state.refresh_notice_roster_for(TWITCH);
                                foreground
                            };
                            if !still_foreground {
                                set_channel_cache_joined(&app, &engine, &login, false);
                            }
                            engine.wake();
                        }
                        Err(error) => {
                            if recover_failed_auth(
                                &app,
                                &engine,
                                &snapshot.identity,
                                &error.to_string(),
                            )
                            .await
                            {
                                return;
                            }
                            let now = Instant::now();
                            if subscription_error_status::<reqwest::Client>(&error) == Some(429) {
                                coordinator.throttle(now);
                            }
                            coordinator.cleanup_failed(&login, error.to_string(), now);
                        }
                    }
                }
                Some(AdmissionAction::Join(login)) if manager.is_connected() => {
                    let info = engine
                        .state
                        .lock()
                        .unwrap()
                        .rooms_for_mut(TWITCH)
                        .directory
                        .get(&login)
                        .cloned();
                    if let Some(info) = info {
                        let settings = app_settings(
                            app.state::<tauri_svelte_synced_store::StateSyncer>()
                                .inner(),
                        );
                        if hydrated.insert(login.clone()) {
                            badges.hydrate_global(&settings.providers);
                            badges.hydrate_channel(&info.broadcaster_id, &settings.providers);
                            emotes.preload(
                                &info.broadcaster_id,
                                &settings.emotes,
                                &settings.providers,
                            );
                        }
                        let (current, _, _) =
                            admission_action(&engine, &manager, &mut coordinator, Instant::now());
                        if engine.active()
                            && current == Some(AdmissionAction::Join(login.clone()))
                            && coordinator.acquire_join(Instant::now())
                        {
                            match manager
                                .clone()
                                .join_chat(
                                    info.broadcaster_id.clone().into(),
                                    login.clone(),
                                    &client,
                                    token.clone(),
                                )
                                .await
                            {
                                Ok(JoinOutcome::Joined) if manager.channel_complete(&login) => {
                                    let wanted = {
                                        let mut state = engine.state.lock().unwrap();
                                        let policy = state.settings.collection_policy();
                                        let rooms = state.rooms_for_mut(TWITCH);
                                        rooms.failures.remove(&login);
                                        let wanted = rooms.membership.would_admit(
                                            &login,
                                            policy,
                                            STEADY_ROOMS,
                                        );
                                        if wanted {
                                            rooms.membership.selected.insert(login.clone());
                                        }
                                        state.refresh_notice_roster_for(TWITCH);
                                        wanted
                                    };
                                    engine.wake();
                                    if !wanted {
                                        coordinator.require_cleanup(&login);
                                    } else {
                                        set_channel_cache_joined(&app, &engine, &login, true);
                                        let channel = Some((login.clone(), info.broadcaster_id));
                                        badges.schedule(&app, &engine, channel.clone());
                                        emotes.schedule(&app, &engine, channel);
                                    }
                                }
                                Ok(_) => {}
                                Err(error) => {
                                    if recover_failed_auth(
                                        &app,
                                        &engine,
                                        &snapshot.identity,
                                        &error.to_string(),
                                    )
                                    .await
                                    {
                                        return;
                                    }
                                    let now = Instant::now();
                                    if subscription_error_status::<reqwest::Client>(&error)
                                        == Some(429)
                                    {
                                        coordinator.throttle(now);
                                    }
                                    engine.state.lock().unwrap().fail_room_for(
                                        TWITCH,
                                        &login,
                                        error.to_string(),
                                        now,
                                    );
                                    engine.wake();
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
            let (_, eligible, pending) =
                admission_action(&engine, &manager, &mut coordinator, Instant::now());
            let (status, status_changed) = {
                let mut state = engine.state.lock().unwrap();
                if !state.active {
                    break;
                }
                let policy = state.settings.collection_policy();
                let rooms = state.rooms_for_mut(TWITCH);
                let mut failures: Vec<_> = rooms
                    .failures
                    .iter()
                    .map(|(login, failure)| format!("{login}: {}", failure.reason))
                    .collect();
                failures.extend(
                    coordinator
                        .cleanup_errors()
                        .map(|(login, failure)| format!("{login}: cleanup: {}", failure.reason)),
                );
                failures.sort();
                let status = EngineStatus {
                    connected: manager.is_connected(),
                    joined: manager.joined_channels().len(),
                    eligible,
                    lingering: if policy.recent {
                        rooms.membership.lingering.len()
                    } else {
                        0
                    },
                    pending,
                    limited: eligible.saturating_sub(STEADY_ROOMS),
                    failures,
                };
                let status_changed = rooms.status != status;
                rooms.status = status.clone();
                (status, status_changed)
            };
            if status_changed {
                let network = app.state::<crate::network::NetworkRuntime>();
                if status.connected {
                    network.recovered(&app, "chat.connect");
                } else {
                    network.failed(
                        &app,
                        "chat.connect",
                        "Chat",
                        &crate::network::Failure::new("connection", "Reconnecting to chat.", true),
                        false,
                        true,
                        None,
                    );
                }
                let _ = app.emit(
                    "chat_engine_status",
                    ProviderEngineStatus {
                        provider: TWITCH.as_str(),
                        status,
                    },
                );
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::token::AuthIssue;
    use crate::types::ChatSettings;

    fn terminal_failure() -> AuthFailure {
        AuthFailure {
            identity: TokenIdentity {
                user_id: "user".into(),
                session: 2,
                generation: 3,
            },
            issue: AuthIssue::permanent("refresh_token_rejected"),
        }
    }

    #[tokio::test]
    async fn admission_access_rejection_recovers_without_stopping_engine() {
        let engine = ChatEngine::new(ChatSettings::default());
        let mut recovered = false;
        let stop = stop_for_admission_auth_failure(
            &engine,
            "AUTH_EXPIRED: subscription rejected with 401",
            async {
                recovered = true;
                Ok(())
            },
            |_| panic!("a recovered access token must not clear auth"),
        )
        .await;
        assert!(recovered);
        assert!(!stop);
        assert!(engine.active());
    }

    #[tokio::test]
    async fn admission_retryable_recovery_preserves_engine_and_auth() {
        let engine = ChatEngine::new(ChatSettings::default());
        let stop = stop_for_admission_auth_failure(
            &engine,
            "401 Unauthorized",
            async { Err(RecoveryError::RetryLater(AuthIssue::retry("network"))) },
            |_| panic!("a transient recovery failure must not clear auth"),
        )
        .await;
        assert!(!stop);
        assert!(engine.active());
    }

    #[tokio::test]
    async fn admission_terminal_recovery_passes_identity_to_guarded_cleanup() {
        let engine = ChatEngine::new(ChatSettings::default());
        let failure = terminal_failure();
        let mut cleared = None;
        let stop = stop_for_admission_auth_failure(
            &engine,
            "401 Unauthorized",
            async { Err(RecoveryError::ReauthenticationRequired(failure.clone())) },
            |failure| cleared = Some(failure),
        )
        .await;
        assert!(stop);
        assert_eq!(cleared, Some(failure));
    }

    #[tokio::test]
    async fn admission_session_change_stops_old_work_without_clearing_auth() {
        let engine = ChatEngine::new(ChatSettings::default());
        let stop = stop_for_admission_auth_failure(
            &engine,
            "401 Unauthorized",
            async { Err(RecoveryError::SessionChanged) },
            |_| panic!("a different session must not be cleared"),
        )
        .await;
        assert!(stop);
    }

    #[tokio::test]
    async fn admission_late_recovery_cannot_clear_replacement_engine() {
        let engine = ChatEngine::new(ChatSettings::default());
        let replacement = ChatEngine::new(ChatSettings::default());
        let stop = stop_for_admission_auth_failure(
            &engine,
            "401 Unauthorized",
            async {
                tokio::task::yield_now().await;
                engine.shutdown();
                Err(RecoveryError::ReauthenticationRequired(terminal_failure()))
            },
            |_| panic!("a stopped engine must not clear the replacement session"),
        )
        .await;
        assert!(stop);
        assert!(replacement.active());
    }

    #[tokio::test]
    async fn admission_room_failure_does_not_attempt_token_recovery() {
        let engine = ChatEngine::new(ChatSettings::default());
        let stop = stop_for_admission_auth_failure(
            &engine,
            "403 subscription missing proper authorization",
            async { panic!("a room failure must not refresh account credentials") },
            |_| panic!("a room failure must not clear auth"),
        )
        .await;
        assert!(!stop);
        assert!(engine.active());
    }
}
