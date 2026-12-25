use crate::chat::runtime::ChatRuntime;
use crate::token::{
    desired_scope_names, DeviceLoginSession, DeviceLoginStep, LoginAttemptCoordinator,
    TokenIdentity, TokenManager,
};
use crate::types::{self, AuthPhase, AuthState};
use crate::{app_settings, StateSyncer};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::sync::Arc;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_opener::OpenerExt;
use tokio::sync::Mutex;
use tracing::{debug, info, warn};
use twitch_api::HelixClient;

pub const AUTH_PERMISSIONS_KEY: &str = "auth_permissions";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ScopeSyncStatus {
    #[default]
    Unknown,
    UpToDate,
    UpdateAvailable,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TokenUpgradeState {
    #[default]
    Idle,
    Starting {
        attempt_id: u64,
    },
    ShowingDeviceCode {
        attempt_id: u64,
        device_code: String,
        verification_uri: String,
    },
    WaitingForAuth {
        attempt_id: u64,
        device_code: String,
        verification_uri: String,
    },
    AccountMismatch {
        attempt_id: u64,
        expected_user_id: String,
        expected_login: String,
        received_user_id: String,
        received_login: String,
    },
    Completed {
        attempt_id: u64,
        login: String,
        switched_account: bool,
    },
    Failed {
        attempt_id: u64,
        error: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(default)]
pub struct AuthPermissionsState {
    pub account_user_id: Option<String>,
    pub account_login: Option<String>,
    pub scope_status: ScopeSyncStatus,
    pub desired_scopes: Vec<String>,
    pub granted_scopes: Option<Vec<String>>,
    pub missing_scopes: Vec<String>,
    pub extra_scopes: Vec<String>,
    pub upgrade: TokenUpgradeState,
}

pub(crate) fn compute_scope_diff(
    desired: &[String],
    granted: Option<&[String]>,
) -> (ScopeSyncStatus, Vec<String>, Vec<String>) {
    let Some(granted) = granted else {
        return (ScopeSyncStatus::Unknown, Vec::new(), Vec::new());
    };
    let desired_set: BTreeSet<String> = types::normalize_scope_strings(desired)
        .into_iter()
        .collect();
    let granted_set: BTreeSet<String> = types::normalize_scope_strings(granted)
        .into_iter()
        .collect();

    let missing_scopes: Vec<String> = desired_set.difference(&granted_set).cloned().collect();
    let extra_scopes: Vec<String> = granted_set.difference(&desired_set).cloned().collect();
    let status = if missing_scopes.is_empty() && extra_scopes.is_empty() {
        ScopeSyncStatus::UpToDate
    } else {
        ScopeSyncStatus::UpdateAvailable
    };
    (status, missing_scopes, extra_scopes)
}

pub(crate) fn build_permissions_state(
    token: Option<&types::UserToken>,
    upgrade: TokenUpgradeState,
) -> AuthPermissionsState {
    let desired_scopes = desired_scope_names();
    let Some(token) = token else {
        return AuthPermissionsState {
            account_user_id: None,
            account_login: None,
            scope_status: ScopeSyncStatus::Unknown,
            desired_scopes,
            granted_scopes: None,
            missing_scopes: Vec::new(),
            extra_scopes: Vec::new(),
            upgrade,
        };
    };
    let granted_scopes = token
        .scopes
        .as_ref()
        .map(|scopes| types::normalize_scope_strings(scopes));
    let (scope_status, missing_scopes, extra_scopes) =
        compute_scope_diff(&desired_scopes, granted_scopes.as_deref());
    AuthPermissionsState {
        account_user_id: Some(token.user_id.clone()),
        account_login: Some(token.login.clone()),
        scope_status,
        desired_scopes,
        granted_scopes,
        missing_scopes,
        extra_scopes,
        upgrade,
    }
}

struct PendingAccountSwitch {
    attempt_id: u64,
    expected_identity: TokenIdentity,
    token: twitch_oauth2::UserToken,
}

#[derive(Default)]
struct UpgradeCoordinatorState {
    attempt_counter: u64,
    upgrade: TokenUpgradeState,
    pending_mismatch: Option<PendingAccountSwitch>,
}

impl UpgradeCoordinatorState {
    fn next_attempt(&mut self) -> u64 {
        self.attempt_counter += 1;
        self.pending_mismatch = None;
        self.upgrade = TokenUpgradeState::Starting {
            attempt_id: self.attempt_counter,
        };
        self.attempt_counter
    }

    fn set_mismatch(
        &mut self,
        attempt_id: u64,
        expected_identity: TokenIdentity,
        expected_login: String,
        token: twitch_oauth2::UserToken,
    ) -> bool {
        if self.attempt_counter != attempt_id {
            return false;
        }
        let received_user_id = token.user_id.to_string();
        let received_login = token.login.to_string();
        self.pending_mismatch = Some(PendingAccountSwitch {
            attempt_id,
            expected_identity,
            token,
        });
        self.upgrade = TokenUpgradeState::AccountMismatch {
            attempt_id,
            expected_user_id: self
                .pending_mismatch
                .as_ref()
                .unwrap()
                .expected_identity
                .user_id
                .clone(),
            expected_login,
            received_user_id,
            received_login,
        };
        true
    }

    fn take_pending_mismatch(&mut self, attempt_id: u64) -> Option<PendingAccountSwitch> {
        let matches = self
            .pending_mismatch
            .as_ref()
            .is_some_and(|pending| pending.attempt_id == attempt_id);
        if !matches {
            return None;
        }
        self.pending_mismatch.take()
    }

    fn cancel(&mut self) -> bool {
        let had_state =
            !matches!(self.upgrade, TokenUpgradeState::Idle) || self.pending_mismatch.is_some();
        self.pending_mismatch = None;
        self.upgrade = TokenUpgradeState::Idle;
        had_state
    }

    fn dismiss(&mut self) -> bool {
        if matches!(
            self.upgrade,
            TokenUpgradeState::Completed { .. } | TokenUpgradeState::Failed { .. }
        ) {
            self.pending_mismatch = None;
            self.upgrade = TokenUpgradeState::Idle;
            true
        } else {
            false
        }
    }
}

#[derive(Clone, Default)]
pub struct TokenUpgradeRuntime {
    attempts: Arc<Mutex<LoginAttemptCoordinator>>,
    inner: Arc<Mutex<UpgradeCoordinatorState>>,
}

impl TokenUpgradeRuntime {
    pub async fn sync_from_token_manager(&self, app: &AppHandle) {
        let token = app.state::<TokenManager>().active_public_token().await;
        self.publish_with_token(app, token.as_ref()).await;
    }

    async fn publish_with_token(&self, app: &AppHandle, token: Option<&types::UserToken>) {
        let upgrade = self.inner.lock().await.upgrade.clone();
        let state = build_permissions_state(token, upgrade);
        app.state::<StateSyncer>()
            .update(AUTH_PERMISSIONS_KEY, state, true);
    }

    pub async fn on_auth_cleared(&self, app: &AppHandle) {
        self.attempts.lock().await.cancel();
        self.inner.lock().await.cancel();
        self.publish_with_token(app, None).await;
    }

    async fn begin_session(&self) -> (u64, DeviceLoginSession) {
        let (generation, cancel) = self.attempts.lock().await.begin();
        let attempt_id = self.inner.lock().await.next_attempt();
        let session = DeviceLoginSession::new(generation, cancel, self.attempts.clone());
        (attempt_id, session)
    }

    pub async fn start_upgrade(&self, app: AppHandle) -> Result<(), String> {
        let token_manager = app.state::<TokenManager>().inner().clone();
        let auth_snapshot = app
            .state::<StateSyncer>()
            .snapshot::<AuthState>("auth_state");
        token_manager
            .ensure_loaded(auth_snapshot.token.clone())
            .await?;

        let Some(expected_snapshot) = token_manager.active_snapshot().await else {
            return Err("Sign in to update Twitch permissions.".to_owned());
        };
        let expected_identity = expected_snapshot.identity.clone();
        let expected_login = expected_snapshot.token.login.to_string();

        let (attempt_id, mut session) = self.begin_session().await;
        self.sync_from_token_manager(&app).await;

        let runtime = self.clone();
        let client = app
            .state::<HelixClient<'static, reqwest::Client>>()
            .inner()
            .clone();
        tauri::async_runtime::spawn(async move {
            runtime
                .run_upgrade_attempt(
                    app,
                    client,
                    token_manager,
                    expected_identity,
                    expected_login,
                    attempt_id,
                    &mut session,
                )
                .await;
        });

        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_upgrade_attempt(
        &self,
        app: AppHandle,
        client: HelixClient<'static, reqwest::Client>,
        token_manager: TokenManager,
        expected_identity: TokenIdentity,
        expected_login: String,
        attempt_id: u64,
        session: &mut DeviceLoginSession,
    ) {
        let device_code = match session.start(&client).await {
            Ok(DeviceLoginStep::Ready(code)) => code,
            Ok(DeviceLoginStep::Cancelled) => return,
            Err(err) => {
                self.finish_failed(&app, attempt_id, err).await;
                return;
            }
        };

        if !session.is_active().await {
            return;
        }
        self.set_upgrade_if_current(
            &app,
            attempt_id,
            TokenUpgradeState::ShowingDeviceCode {
                attempt_id,
                device_code: device_code.user_code.clone(),
                verification_uri: device_code.verification_uri.clone(),
            },
        )
        .await;

        let activation_delay = app_settings(app.state::<StateSyncer>().inner())
            .auth
            .login_activation_delay();
        if matches!(
            session.wait_delay(activation_delay).await,
            DeviceLoginStep::Cancelled
        ) {
            return;
        }
        if !session.is_active().await {
            return;
        }

        info!("token upgrade {}", device_code.verification_uri);
        if let Err(err) = app
            .opener()
            .open_url(device_code.verification_uri.clone(), None::<&str>)
        {
            warn!(
                "could not open browser for Twitch permission upgrade: {}",
                err
            );
        }

        if !session.is_active().await {
            return;
        }
        self.set_upgrade_if_current(
            &app,
            attempt_id,
            TokenUpgradeState::WaitingForAuth {
                attempt_id,
                device_code: device_code.user_code.clone(),
                verification_uri: device_code.verification_uri.clone(),
            },
        )
        .await;

        let new_token = match session.wait_for_token(&client).await {
            Ok(DeviceLoginStep::Ready(token)) => token,
            Ok(DeviceLoginStep::Cancelled) => return,
            Err(err) => {
                self.finish_failed(&app, attempt_id, err).await;
                return;
            }
        };

        if !session.is_active().await {
            return;
        }

        let still_same_session = token_manager
            .active_snapshot()
            .await
            .is_some_and(|snapshot| {
                snapshot.identity.user_id == expected_identity.user_id
                    && snapshot.identity.session == expected_identity.session
            });
        if !still_same_session {
            self.attempts.lock().await.cancel();
            self.inner.lock().await.cancel();
            self.sync_from_token_manager(&app).await;
            return;
        }

        if new_token.user_id.as_str() != expected_identity.user_id {
            debug!(
                expected_login = %expected_login,
                received_login = %new_token.login,
                "token upgrade authorized a different Twitch account; awaiting user confirmation"
            );
            let stored = self.inner.lock().await.set_mismatch(
                attempt_id,
                expected_identity,
                expected_login,
                new_token,
            );
            if stored {
                self.sync_from_token_manager(&app).await;
            }
            return;
        }

        match token_manager
            .replace_active_twitch_token_in_place(&expected_identity, new_token)
            .await
        {
            Ok(updated) => {
                self.set_upgrade_if_current(
                    &app,
                    attempt_id,
                    TokenUpgradeState::Completed {
                        attempt_id,
                        login: updated.login.clone(),
                        switched_account: false,
                    },
                )
                .await;
            }
            Err(err) => {
                self.finish_failed(&app, attempt_id, err).await;
            }
        }
    }

    async fn set_upgrade_if_current(
        &self,
        app: &AppHandle,
        attempt_id: u64,
        next: TokenUpgradeState,
    ) {
        {
            let mut inner = self.inner.lock().await;
            if inner.attempt_counter != attempt_id {
                return;
            }
            inner.upgrade = next;
        }
        self.sync_from_token_manager(app).await;
    }

    async fn finish_failed(&self, app: &AppHandle, attempt_id: u64, error: String) {
        self.set_upgrade_if_current(
            app,
            attempt_id,
            TokenUpgradeState::Failed { attempt_id, error },
        )
        .await;
    }

    pub async fn cancel(&self, app: &AppHandle) {
        self.attempts.lock().await.cancel();
        self.inner.lock().await.cancel();
        self.sync_from_token_manager(app).await;
    }

    pub async fn dismiss(&self, app: &AppHandle) {
        if self.inner.lock().await.dismiss() {
            self.sync_from_token_manager(app).await;
        }
    }

    pub async fn confirm_account_switch(
        &self,
        app: &AppHandle,
        attempt_id: u64,
    ) -> Result<(), String> {
        let pending = self
            .inner
            .lock()
            .await
            .take_pending_mismatch(attempt_id)
            .ok_or_else(|| "This authorization request is no longer active.".to_owned())?;

        let token_manager = app.state::<TokenManager>().inner().clone();
        let still_same_session = token_manager
            .active_snapshot()
            .await
            .is_some_and(|snapshot| {
                snapshot.identity.user_id == pending.expected_identity.user_id
                    && snapshot.identity.session == pending.expected_identity.session
            });
        if !still_same_session {
            self.cancel(app).await;
            return Err("Your active Twitch session changed. Try again.".to_owned());
        }

        let switched_public = token_manager
            .set_active_twitch_token(pending.token, None)
            .await?;

        let state_syncer = app.state::<StateSyncer>();
        let settings = app_settings(state_syncer.inner());
        app.state::<ChatRuntime>()
            .activate_default(app, settings, &switched_public)
            .await?;

        let current_public = token_manager
            .active_public_token()
            .await
            .unwrap_or(switched_public);
        state_syncer.update::<AuthState>(
            "auth_state",
            AuthState {
                phase: AuthPhase::Authorized,
                device_code: String::new(),
                verification_uri: String::new(),
                token: Some(current_public.clone()),
            },
            true,
        );

        self.set_upgrade_if_current(
            app,
            attempt_id,
            TokenUpgradeState::Completed {
                attempt_id,
                login: current_public.login,
                switched_account: true,
            },
        )
        .await;
        Ok(())
    }
}

pub(crate) fn scrub_auth_permissions_json(value: &mut serde_json::Value) {
    let Some(upgrade) = value
        .get_mut("auth_permissions")
        .and_then(|v| v.get_mut("upgrade"))
        .and_then(|v| v.as_object_mut())
    else {
        return;
    };
    for field in ["device_code", "verification_uri"] {
        if upgrade
            .get(field)
            .and_then(|v| v.as_str())
            .is_some_and(|v| !v.is_empty())
        {
            upgrade.insert(
                field.to_owned(),
                serde_json::Value::String("[redacted]".to_owned()),
            );
        }
    }
}

#[tauri::command]
pub async fn start_token_upgrade(
    app: AppHandle,
    runtime: State<'_, TokenUpgradeRuntime>,
) -> Result<(), String> {
    runtime.start_upgrade(app).await
}

#[tauri::command]
pub async fn cancel_token_upgrade(
    app: AppHandle,
    runtime: State<'_, TokenUpgradeRuntime>,
) -> Result<(), String> {
    runtime.cancel(&app).await;
    Ok(())
}

#[tauri::command]
pub async fn restart_token_upgrade(
    app: AppHandle,
    runtime: State<'_, TokenUpgradeRuntime>,
) -> Result<(), String> {
    runtime.start_upgrade(app).await
}

#[tauri::command]
pub async fn confirm_token_upgrade_account_switch(
    attempt_id: u64,
    app: AppHandle,
    runtime: State<'_, TokenUpgradeRuntime>,
) -> Result<(), String> {
    runtime.confirm_account_switch(&app, attempt_id).await
}

#[tauri::command]
pub async fn dismiss_token_upgrade(
    app: AppHandle,
    runtime: State<'_, TokenUpgradeRuntime>,
) -> Result<(), String> {
    runtime.dismiss(&app).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use twitch_oauth2::{Scope, UserToken};

    fn sample_twitch_token(user_id: &str, login: &str) -> UserToken {
        UserToken::from_existing_unchecked(
            "access",
            Some("refresh".into()),
            "client",
            None,
            login.to_owned().into(),
            user_id.to_owned().into(),
            Some(vec![Scope::UserReadChat]),
            Some(Duration::from_secs(3600)),
        )
    }

    #[test]
    fn scope_diff_detects_unknown_up_to_date_missing_and_extra() {
        let desired = vec![
            "moderator:manage:banned_users".to_owned(),
            "user:read:chat".to_owned(),
        ];

        assert_eq!(
            compute_scope_diff(&desired, None),
            (ScopeSyncStatus::Unknown, Vec::new(), Vec::new())
        );

        let same_other_order = vec![
            "user:read:chat".to_owned(),
            "MODERATOR:MANAGE:BANNED_USERS".to_owned(),
        ];
        assert_eq!(
            compute_scope_diff(&desired, Some(&same_other_order)),
            (ScopeSyncStatus::UpToDate, Vec::new(), Vec::new())
        );

        let missing_only = vec!["user:read:chat".to_owned()];
        assert_eq!(
            compute_scope_diff(&desired, Some(&missing_only)),
            (
                ScopeSyncStatus::UpdateAvailable,
                vec!["moderator:manage:banned_users".to_owned()],
                Vec::new(),
            )
        );

        let missing_and_extra = vec!["user:read:chat".to_owned(), "bits:read".to_owned()];
        assert_eq!(
            compute_scope_diff(&desired, Some(&missing_and_extra)),
            (
                ScopeSyncStatus::UpdateAvailable,
                vec!["moderator:manage:banned_users".to_owned()],
                vec!["bits:read".to_owned()],
            )
        );
    }

    #[test]
    fn mismatch_state_holds_pending_token_until_confirmed_restarted_or_cancelled() {
        let mut state = UpgradeCoordinatorState::default();
        let attempt_1 = state.next_attempt();
        let identity = TokenIdentity {
            user_id: "1".to_owned(),
            session: 1,
            generation: 1,
        };
        assert!(state.set_mismatch(
            attempt_1,
            identity.clone(),
            "alice".to_owned(),
            sample_twitch_token("2", "bob"),
        ));
        assert_eq!(
            state.upgrade,
            TokenUpgradeState::AccountMismatch {
                attempt_id: attempt_1,
                expected_user_id: "1".to_owned(),
                expected_login: "alice".to_owned(),
                received_user_id: "2".to_owned(),
                received_login: "bob".to_owned(),
            }
        );

        // Wrong attempt ID is rejected and preserves pending mismatch.
        assert!(state.take_pending_mismatch(attempt_1 + 1).is_none());
        assert!(state.pending_mismatch.is_some());

        // Restarting drops pending mismatch and starts a fresh attempt.
        let attempt_2 = state.next_attempt();
        assert_eq!(attempt_2, attempt_1 + 1);
        assert!(state.pending_mismatch.is_none());
        assert_eq!(
            state.upgrade,
            TokenUpgradeState::Starting {
                attempt_id: attempt_2
            }
        );

        // Confirming current mismatch consumes pending token once.
        assert!(state.set_mismatch(
            attempt_2,
            identity,
            "alice".to_owned(),
            sample_twitch_token("3", "charlie"),
        ));
        let confirmed = state.take_pending_mismatch(attempt_2).unwrap();
        assert_eq!(confirmed.token.user_id.as_str(), "3");
        assert!(state.take_pending_mismatch(attempt_2).is_none());

        // Cancel returns to idle.
        assert!(state.cancel());
        assert_eq!(state.upgrade, TokenUpgradeState::Idle);
    }

    #[test]
    fn dismiss_clears_completed_and_failed_but_not_active_attempts() {
        let mut state = UpgradeCoordinatorState::default();
        let attempt = state.next_attempt();
        assert!(!state.dismiss());
        assert_eq!(
            state.upgrade,
            TokenUpgradeState::Starting {
                attempt_id: attempt
            }
        );

        state.upgrade = TokenUpgradeState::Completed {
            attempt_id: attempt,
            login: "alice".to_owned(),
            switched_account: false,
        };
        assert!(state.dismiss());
        assert_eq!(state.upgrade, TokenUpgradeState::Idle);

        state.upgrade = TokenUpgradeState::Failed {
            attempt_id: attempt,
            error: "network".to_owned(),
        };
        assert!(state.dismiss());
        assert_eq!(state.upgrade, TokenUpgradeState::Idle);
    }

    #[test]
    fn scrub_auth_permissions_redacts_device_code_and_uri_while_keeping_scopes() {
        let mut payload = serde_json::json!({
            "auth_permissions": {
                "scope_status": "update_available",
                "missing_scopes": ["moderator:manage:banned_users"],
                "upgrade": {
                    "kind": "waiting_for_auth",
                    "attempt_id": 1,
                    "device_code": "ABCD1234",
                    "verification_uri": "https://www.twitch.tv/activate?device-code=ABCD1234"
                }
            }
        });
        scrub_auth_permissions_json(&mut payload);
        assert_eq!(
            payload["auth_permissions"]["upgrade"]["device_code"],
            "[redacted]"
        );
        assert_eq!(
            payload["auth_permissions"]["upgrade"]["verification_uri"],
            "[redacted]"
        );
        assert_eq!(
            payload["auth_permissions"]["missing_scopes"][0],
            "moderator:manage:banned_users"
        );
    }
}
