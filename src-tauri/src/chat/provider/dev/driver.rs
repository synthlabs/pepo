use super::types::{
    format_utc_rfc3339, DevChannelCapabilities, DevChannelDescriptor, DevMessageInput,
    DevViewerIdentity,
};
use super::DEV_PROVIDER_ID;
use crate::chat::ingress::{
    ChatIngress, IncomingBadge, IncomingChatEvent, IncomingMessage, IngestOutcome,
};
use crate::chat::moderation::ModerationEvent;
use crate::chat::notices::{NoticeAction, NoticeEvent};
use crate::chat::timeline::SystemMessageInput;
use crate::chat::users::{UserProfile, UserState};
use crate::chat::ChatEngine;
use crate::chat_send::{ChatSendError, ChatSendErrorKind};
use crate::mock_gen::ChatterPool;
use crate::types::{ChannelMessageType, ChatRoomInfo};
use futures::future::BoxFuture;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use tauri::{async_runtime::JoinHandle, AppHandle};
use time::OffsetDateTime;

pub(crate) type ModerationNoticesReader = Arc<dyn Fn() -> bool + Send + Sync>;
pub(crate) type EmoteNamesReader = Arc<dyn Fn(&ChatRoomInfo) -> Vec<String> + Send + Sync>;

static NEXT_DEV_EVENT_ID: AtomicU64 = AtomicU64::new(1);

fn next_dev_id(prefix: &str) -> String {
    let seq = NEXT_DEV_EVENT_ID.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}-{seq}")
}

#[derive(Clone)]
pub struct DevChannelSink {
    ingress: ChatIngress,
    engine: Weak<ChatEngine>,
    app: Option<AppHandle>,
    moderation_notices_enabled: ModerationNoticesReader,
    emote_names: EmoteNamesReader,
    room: ChatRoomInfo,
}

impl DevChannelSink {
    pub(crate) fn new(
        ingress: ChatIngress,
        engine: Weak<ChatEngine>,
        app: Option<AppHandle>,
        moderation_notices_enabled: ModerationNoticesReader,
        emote_names: EmoteNamesReader,
        room: ChatRoomInfo,
    ) -> Self {
        Self {
            ingress,
            engine,
            app,
            moderation_notices_enabled,
            emote_names,
            room,
        }
    }

    pub fn emit_message(&self, input: DevMessageInput) -> bool {
        let id = input
            .message_id
            .unwrap_or_else(|| next_dev_id("pepo-dev-msg"));
        let timestamp = input
            .ts
            .unwrap_or_else(|| format_utc_rfc3339(OffsetDateTime::now_utc()));
        let badges = input
            .badges
            .into_iter()
            .map(|badge| IncomingBadge {
                set_id: badge.set_id,
                id: badge.id,
                info: badge.info,
            })
            .collect();
        let outcome = self
            .ingress
            .submit(IncomingChatEvent::Message(IncomingMessage {
                room: self.room.clone(),
                id,
                timestamp,
                author_id: input.chatter_user_id,
                author_login: input.chatter_user_login,
                author_name: input.chatter_user_name,
                text: input.text,
                parts: input.parts,
                message_type: input.message_type,
                badges,
                color: input.color,
            }));
        match outcome {
            IngestOutcome::Rejected => false,
            IngestOutcome::Accepted(alert) => {
                if let (Some(alert), Some(app), Some(engine)) = (
                    alert,
                    self.app.as_ref(),
                    self.engine.upgrade().filter(|engine| engine.active()),
                ) {
                    alert.show(app, &engine);
                }
                true
            }
        }
    }

    pub fn emit_moderation(&self, event: ModerationEvent) -> bool {
        matches!(
            self.ingress.submit(IncomingChatEvent::Moderation(event)),
            IngestOutcome::Accepted(_)
        )
    }

    pub fn emit_notice(&self, action: NoticeAction) -> bool {
        if !(self.moderation_notices_enabled)() {
            return false;
        }
        let event = NoticeEvent {
            id: next_dev_id("pepo-dev-notice"),
            timestamp: format_utc_rfc3339(OffsetDateTime::now_utc()),
            room: self.room.clone(),
            subscription_generation: None,
            action,
        };
        matches!(
            self.ingress.submit(IncomingChatEvent::Notice(event)),
            IngestOutcome::Accepted(_)
        )
    }

    pub fn available_emote_names(&self) -> Vec<String> {
        (self.emote_names)(&self.room)
    }

    pub fn has_history(&self) -> bool {
        self.engine
            .upgrade()
            .filter(|engine| engine.active())
            .is_some_and(|engine| {
                engine.has_history_for(DEV_PROVIDER_ID, &self.room.broadcaster_login)
            })
    }

    pub fn is_active(&self) -> bool {
        self.engine.upgrade().is_some_and(|engine| engine.active())
    }

    #[allow(
        dead_code,
        reason = "extension surface for follow-up dev channel drivers"
    )]
    pub fn emit_system(&self, input: SystemMessageInput) -> Result<bool, String> {
        let Some(engine) = self.engine.upgrade().filter(|engine| engine.active()) else {
            return Err("chat engine is not running".into());
        };
        engine.insert_system_for(DEV_PROVIDER_ID, self.room.clone(), input)
    }

    pub fn cached_user(&self, user_id: Option<&str>, login: &str) -> Option<UserState> {
        let engine = self.engine.upgrade().filter(|engine| engine.active())?;
        engine.cached_user_for(DEV_PROVIDER_ID, user_id, login)
    }
}

#[derive(Clone)]
pub struct DevChannelContext {
    pub descriptor: DevChannelDescriptor,
    pub viewer: DevViewerIdentity,
    pub capabilities: DevChannelCapabilities,
    pub sink: DevChannelSink,
    pub(crate) chatter_pool: Arc<ChatterPool>,
}

pub trait DevChannelDriver: Send + Sync + 'static {
    /// Spawn background work when admission activates this channel under `ChatCollectionPolicy`.
    /// Returned handle is aborted automatically on leave or session shutdown.
    fn on_join(&self, _ctx: DevChannelContext) -> Option<JoinHandle<()>> {
        None
    }

    /// Optional synchronous cleanup hook when admission deactivates this channel.
    fn on_leave(&self, _broadcaster_id: &str) {}

    /// Optional synchronous cleanup hook when the dev session ends (e.g., logout or restart).
    fn on_session_stop(&self) {}

    /// Handle user-submitted messages. Defaults to echoing into `ChatEngine` via
    /// `DevChannelSink::emit_message` authored by the logged-in user with
    /// `ctx.capabilities.viewer_badges`.
    fn on_send_message<'a>(
        &'a self,
        ctx: &'a DevChannelContext,
        message: String,
    ) -> BoxFuture<'a, Result<(), ChatSendError>> {
        Box::pin(default_echo_send(ctx, message))
    }

    /// Handle User Card profile lookups. Defaults to resolving the logged-in viewer,
    /// dev broadcaster, observed dev chatter in `ChatEngine`, or `Ok(None)`.
    fn lookup_user<'a>(
        &'a self,
        ctx: &'a DevChannelContext,
        user_id: Option<&'a str>,
        login: &'a str,
    ) -> BoxFuture<'a, Result<Option<UserProfile>, String>> {
        Box::pin(default_lookup_user(ctx, user_id, login))
    }
}

pub struct NoopDevChannelDriver;

impl DevChannelDriver for NoopDevChannelDriver {}

async fn default_echo_send(ctx: &DevChannelContext, message: String) -> Result<(), ChatSendError> {
    if !ctx.capabilities.can_send_messages {
        return Err(ChatSendError {
            kind: ChatSendErrorKind::PermissionDenied,
            message: "You cannot send messages in this dev channel.".into(),
            details: format!(
                "dev channel {} disabled sending via capabilities",
                ctx.descriptor.login
            ),
            attempt_id: None,
            retry_after_ms: None,
        });
    }
    let accepted = ctx.sink.emit_message(DevMessageInput {
        message_id: None,
        ts: None,
        chatter_user_id: ctx.viewer.user_id.clone(),
        chatter_user_login: ctx.viewer.login.clone(),
        chatter_user_name: ctx.viewer.display_name.clone(),
        text: message,
        parts: Vec::new(),
        message_type: ChannelMessageType::Text,
        badges: ctx.capabilities.viewer_badges.clone(),
        color: String::new(),
    });
    if !accepted {
        return Err(ChatSendError {
            kind: ChatSendErrorKind::Unexpected,
            message: "Could not deliver dev message to chat.".into(),
            details: "dev chat ingress rejected message".into(),
            attempt_id: None,
            retry_after_ms: None,
        });
    }
    Ok(())
}

async fn default_lookup_user(
    ctx: &DevChannelContext,
    user_id: Option<&str>,
    login: &str,
) -> Result<Option<UserProfile>, String> {
    if user_id.is_some_and(|id| id == ctx.viewer.user_id)
        || login.eq_ignore_ascii_case(&ctx.viewer.login)
    {
        return Ok(Some(viewer_profile(&ctx.viewer)));
    }
    if user_id.is_some_and(|id| id == ctx.descriptor.broadcaster_id)
        || login.eq_ignore_ascii_case(&ctx.descriptor.login)
    {
        return Ok(Some(broadcaster_profile(&ctx.descriptor)));
    }
    Ok(ctx
        .sink
        .cached_user(user_id, login)
        .map(user_state_to_profile))
}

pub(crate) fn viewer_profile(viewer: &DevViewerIdentity) -> UserProfile {
    UserProfile {
        user_id: viewer.user_id.clone(),
        login: viewer.login.clone(),
        display_name: viewer.display_name.clone(),
        profile_image_url: (!viewer.profile_image_url.is_empty())
            .then(|| viewer.profile_image_url.clone()),
    }
}

pub(crate) fn broadcaster_profile(descriptor: &DevChannelDescriptor) -> UserProfile {
    UserProfile {
        user_id: descriptor.broadcaster_id.clone(),
        login: descriptor.login.clone(),
        display_name: descriptor.display_name.clone(),
        profile_image_url: (!descriptor.profile_image_url.is_empty())
            .then(|| descriptor.profile_image_url.clone()),
    }
}

pub(crate) fn user_state_to_profile(user: UserState) -> UserProfile {
    UserProfile {
        user_id: user.user_id,
        login: user.login,
        display_name: user.display_name,
        profile_image_url: user.profile_image_url,
    }
}
