use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::future::Future;
use std::hash::{BuildHasher, RandomState};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tracing::{info, warn};
use twitch_api::client::{Request, Response};
use twitch_api::helix::{
    chat::{send_chat_message::ChatMessageDropCode, SendChatMessageResponse},
    ClientRequestError, HelixRequestPostError,
};
use twitch_api::{HelixClient, HttpClient};

const RETRY_DELAY: Duration = Duration::from_secs(1);
const COMPARISON_WINDOW: Duration = Duration::from_secs(120);
const RECENT_SEND_LIMIT: usize = 256;
pub const DUPLICATE_WINDOW: Duration = Duration::from_secs(30);
static RECENT_SENDS: LazyLock<Mutex<RecentSends>> = LazyLock::new(Mutex::default);

#[derive(Clone, Debug, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ChatSendErrorKind {
    Authentication,
    PermissionDenied,
    Duplicate,
    SlowMode,
    RateLimited,
    Rejected,
    Connection,
    Timeout,
    Unexpected,
}

impl ChatSendErrorKind {
    pub fn is_soft_cooldown(&self) -> bool {
        matches!(self, Self::Duplicate | Self::SlowMode | Self::RateLimited)
    }
}

#[derive(Clone, Debug, Serialize, specta::Type)]
pub struct ChatSendError {
    pub kind: ChatSendErrorKind,
    pub message: String,
    pub details: String,
    pub attempt_id: Option<String>,
    pub retry_after_ms: Option<u32>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, specta::Type)]
pub struct ChatSendDiagnostics {
    pub attempt_id: String,
    pub channel_login: String,
    pub last_completion: Option<EmoteCompletionDiagnostics>,
    pub key_events: Vec<ChatSendKeyEvent>,
}

#[derive(Clone, Debug, Deserialize, Serialize, specta::Type)]
pub struct EmoteCompletionDiagnostics {
    pub mode: String,
    pub method: String,
    pub emote_id: String,
    pub emote_name: String,
    pub provider: String,
    pub scope: String,
    pub edited_since_selection: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, specta::Type)]
pub struct ChatSendKeyEvent {
    pub key: String,
    pub shift: bool,
    pub repeat: bool,
    pub is_composing: bool,
    pub picker_visible: bool,
    pub result_count: usize,
    pub selected_index: Option<usize>,
    #[specta(type = specta_typescript::Number)]
    pub age_ms: f64,
}

#[derive(Serialize)]
struct SendResponseMetadata {
    status: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    ratelimit_limit: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ratelimit_remaining: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ratelimit_reset: Option<u64>,
}

struct SendTransport<'a, C> {
    inner: &'a C,
    metadata: &'a OnceLock<SendResponseMetadata>,
}

impl<'a, C: HttpClient> HttpClient for SendTransport<'a, C> {
    type Error = C::Error;

    fn req(
        &self,
        request: Request,
    ) -> impl Future<Output = Result<Response, Self::Error>> + Send + use<'a, C> {
        let response = self.inner.req(request);
        let metadata = self.metadata;
        async move {
            let response = response.await?;
            metadata.get_or_init(|| {
                let number = |name| response.headers().get(name)?.to_str().ok()?.parse().ok();
                SendResponseMetadata {
                    status: response.status().as_u16(),
                    ratelimit_limit: number("ratelimit-limit"),
                    ratelimit_remaining: number("ratelimit-remaining"),
                    ratelimit_reset: number("ratelimit-reset"),
                }
            });
            Ok(response)
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SendOutcome {
    Accepted,
    Rejected,
}

impl SendOutcome {
    fn from_response(response: &SendChatMessageResponse) -> Option<Self> {
        if response.is_sent {
            return Some(Self::Accepted);
        }
        match response.drop_reason.as_ref()?.code {
            ChatMessageDropCode::MsgRejected => Some(Self::Rejected),
            _ => None,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum MatchKind {
    Exact,
    TrailingAsciiSpaces,
}

#[derive(Serialize)]
struct SendComparison {
    rejected_attempt_id: String,
    accepted_attempt_id: String,
    accepted_delta_ms: i64,
    match_kind: MatchKind,
}

struct RecentSend {
    completed: Instant,
    attempt_id: String,
    broadcaster_id: String,
    sender_id: String,
    outcome: SendOutcome,
    exact: u64,
    without_trailing_spaces: u64,
}

#[derive(Default)]
struct RecentSends {
    hash: RandomState,
    sends: VecDeque<RecentSend>,
}

impl RecentSends {
    fn observe(
        &mut self,
        attempt: &SendAttempt<'_>,
        sender_id: &str,
        outcome: SendOutcome,
        now: Instant,
    ) -> Vec<SendComparison> {
        while self
            .sends
            .front()
            .is_some_and(|send| now.duration_since(send.completed) > COMPARISON_WINDOW)
        {
            self.sends.pop_front();
        }
        let exact = self.hash.hash_one(attempt.message);
        let without_trailing_spaces = self.hash.hash_one(attempt.message.trim_end_matches(' '));
        let attempt_id = &attempt.diagnostics.attempt_id;
        let matches = self
            .sends
            .iter()
            .filter(|send| {
                send.broadcaster_id == attempt.broadcaster_id
                    && send.sender_id == sender_id
                    && send.outcome != outcome
            })
            .filter_map(|send| {
                let match_kind = if send.exact == exact {
                    MatchKind::Exact
                } else if send.without_trailing_spaces == without_trailing_spaces {
                    MatchKind::TrailingAsciiSpaces
                } else {
                    return None;
                };
                let elapsed_ms = now.duration_since(send.completed).as_millis() as i64;
                let (rejected, accepted, delta) = match outcome {
                    SendOutcome::Accepted => (&send.attempt_id, attempt_id, elapsed_ms),
                    SendOutcome::Rejected => (attempt_id, &send.attempt_id, -elapsed_ms),
                };
                Some(SendComparison {
                    rejected_attempt_id: rejected.clone(),
                    accepted_attempt_id: accepted.clone(),
                    accepted_delta_ms: delta,
                    match_kind,
                })
            })
            .collect();

        if self.sends.len() == RECENT_SEND_LIMIT {
            self.sends.pop_front();
        }
        self.sends.push_back(RecentSend {
            completed: now,
            attempt_id: attempt_id.clone(),
            broadcaster_id: attempt.broadcaster_id.to_owned(),
            sender_id: sender_id.to_owned(),
            outcome,
            exact,
            without_trailing_spaces,
        });
        matches
    }
}

struct WireOutcome {
    result: Result<(), ChatSendError>,
    comparison: Option<SendOutcome>,
    can_retry: bool,
}

pub struct SendAttempt<'a> {
    diagnostics: ChatSendDiagnostics,
    broadcaster_id: &'a str,
    message: &'a str,
    started: Instant,
}

impl<'a> SendAttempt<'a> {
    pub fn new(
        broadcaster_id: &'a str,
        message: &'a str,
        diagnostics: Option<ChatSendDiagnostics>,
    ) -> Self {
        static NEXT_ATTEMPT: AtomicU64 = AtomicU64::new(1);
        let mut diagnostics = diagnostics.unwrap_or_default();
        if diagnostics.attempt_id.is_empty() {
            diagnostics.attempt_id = format!(
                "native-{}-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos(),
                NEXT_ATTEMPT.fetch_add(1, Ordering::Relaxed),
            );
        }
        if diagnostics.key_events.len() > 16 {
            diagnostics
                .key_events
                .drain(..diagnostics.key_events.len() - 16);
        }
        let attempt = Self {
            diagnostics,
            broadcaster_id,
            message,
            started: Instant::now(),
        };
        info!(
            "chat.send.native_attempt {}",
            attempt.record(None, None, None)
        );
        attempt
    }

    #[cfg(test)]
    pub async fn send<C: HttpClient<Error = reqwest::Error>>(
        &self,
        client: &C,
        token: &twitch_oauth2::UserToken,
        retry_token: Option<impl Future<Output = Option<twitch_oauth2::UserToken>>>,
    ) -> Result<(), ChatSendError> {
        self.send_with_duplicate_lookup(client, token, retry_token, |_| None)
            .await
    }

    pub async fn send_with_duplicate_lookup<C: HttpClient<Error = reqwest::Error>>(
        &self,
        client: &C,
        token: &twitch_oauth2::UserToken,
        retry_token: Option<impl Future<Output = Option<twitch_oauth2::UserToken>>>,
        lookup_duplicate_retry_after: impl Fn(&str) -> Option<u32>,
    ) -> Result<(), ChatSendError> {
        let mut outcome = self
            .send_once(client, token, 1, &lookup_duplicate_retry_after)
            .await;
        if let Some(retry_token) = retry_token.filter(|_| outcome.can_retry) {
            tokio::time::sleep(RETRY_DELAY).await;
            if let Some(retry_token) = retry_token.await {
                let retry = serde_json::json!({
                    "attempt_id": self.diagnostics.attempt_id,
                    "channel_login": self.diagnostics.channel_login,
                    "broadcaster_id": self.broadcaster_id,
                    "drop_code": "msg_rejected",
                    "request_number": 2,
                });
                warn!("chat.send.native_retry {retry}");
                outcome = self
                    .send_once(client, &retry_token, 2, &lookup_duplicate_retry_after)
                    .await;
            }
        }

        if let Some(comparison) = outcome.comparison {
            self.observe(token.user_id.as_str(), comparison);
        }
        outcome.result
    }

    async fn send_once<C: HttpClient<Error = reqwest::Error>>(
        &self,
        client: &C,
        token: &twitch_oauth2::UserToken,
        request_number: u8,
        lookup_duplicate_retry_after: &impl Fn(&str) -> Option<u32>,
    ) -> WireOutcome {
        let metadata = OnceLock::new();
        let client = HelixClient::with_client(SendTransport {
            inner: client,
            metadata: &metadata,
        });
        let sender_id = token.user_id.as_str();
        let result = client
            .send_chat_message(self.broadcaster_id, sender_id, self.message, token)
            .await;
        let http = metadata.get();
        match result {
            Ok(response) => {
                let duplicate_retry_after_ms = (!response.is_sent
                    && matches!(
                        response.drop_reason.as_ref().map(|reason| &reason.code),
                        Some(ChatMessageDropCode::MsgDuplicate)
                    ))
                .then(|| lookup_duplicate_retry_after(sender_id))
                .flatten();
                self.response(
                    sender_id,
                    response,
                    http,
                    request_number,
                    duplicate_retry_after_ms,
                )
            }
            Err(error) => WireOutcome {
                result: Err(self.request_error(sender_id, error, http, request_number)),
                comparison: None,
                can_retry: false,
            },
        }
    }

    fn record(
        &self,
        sender_id: Option<&str>,
        http: Option<&SendResponseMetadata>,
        request_number: Option<u8>,
    ) -> serde_json::Value {
        let mut record = serde_json::json!({
            "attempt_id": self.diagnostics.attempt_id,
            "channel_login": self.diagnostics.channel_login,
            "broadcaster_id": self.broadcaster_id,
            "sender_id": sender_id,
            "utf8_bytes": self.message.len(),
            "utf16_length": self.message.encode_utf16().count(),
            "scalar_length": self.message.chars().count(),
            "elapsed_ms": self.started.elapsed().as_secs_f64() * 1000.0,
        });
        if let Some(http) = http {
            record["http"] = serde_json::json!(http);
        }
        if let Some(request_number) = request_number {
            record["request_number"] = serde_json::json!(request_number);
        }
        record
    }

    fn failure(
        &self,
        sender_id: Option<&str>,
        mut error: ChatSendError,
        outcome: serde_json::Value,
        http: Option<&SendResponseMetadata>,
        request_number: Option<u8>,
    ) -> ChatSendError {
        error.attempt_id = Some(self.diagnostics.attempt_id.clone());
        let mut record = self.record(sender_id, http, request_number);
        record["kind"] = serde_json::json!(error.kind);
        record["outcome"] = outcome;
        if error.kind.is_soft_cooldown() {
            record["retry_after_ms"] = serde_json::json!(error.retry_after_ms);
            info!("chat.send.native_cooldown {record}");
            return error;
        }
        record["message"] = serde_json::json!(self.message);
        record["unusual_codepoints"] = serde_json::json!(self.message.chars().enumerate()
            .filter(|(_, ch)| !ch.is_ascii_graphic())
            .map(|(index, ch)| serde_json::json!({"index": index, "codepoint": format!("U+{:04X}", ch as u32)}))
            .collect::<Vec<_>>());
        record["composer"] = serde_json::json!(self.diagnostics);
        warn!("chat.send.native_failure {record}");
        error
    }

    pub fn missing_token(&self) -> ChatSendError {
        self.failure(
            None,
            ChatSendError::missing_token(),
            serde_json::json!({"stage": "authentication"}),
            None,
            None,
        )
    }

    #[allow(dead_code, reason = "available to local chat provider adapters")]
    pub fn finish_local(
        &self,
        sender_id: &str,
        provider: &str,
        result: Result<(), ChatSendError>,
    ) -> Result<(), ChatSendError> {
        let outcome = serde_json::json!({
            "stage": "local",
            "provider": provider,
            "is_sent": result.is_ok(),
        });
        match result {
            Ok(()) => {
                let mut record = self.record(Some(sender_id), None, None);
                record["outcome"] = outcome;
                info!("chat.send.native_result {record}");
                Ok(())
            }
            Err(error) => Err(self.failure(Some(sender_id), error, outcome, None, None)),
        }
    }

    fn response(
        &self,
        sender_id: &str,
        response: SendChatMessageResponse,
        http: Option<&SendResponseMetadata>,
        request_number: u8,
        duplicate_retry_after_ms: Option<u32>,
    ) -> WireOutcome {
        let comparison = SendOutcome::from_response(&response);
        let can_retry = comparison == Some(SendOutcome::Rejected) && response.message_id.is_none();
        let outcome = serde_json::json!({
            "is_sent": response.is_sent,
            "message_id": response.message_id,
            "drop_reason": response.drop_reason,
        });
        let result = match check_response(response, duplicate_retry_after_ms) {
            Ok(()) => {
                let mut record = self.record(Some(sender_id), http, Some(request_number));
                record["outcome"] = outcome;
                info!("chat.send.native_result {record}");
                Ok(())
            }
            Err(error) => {
                Err(self.failure(Some(sender_id), error, outcome, http, Some(request_number)))
            }
        };
        WireOutcome {
            result,
            comparison,
            can_retry,
        }
    }

    fn observe(&self, sender_id: &str, outcome: SendOutcome) {
        let matches = RECENT_SENDS
            .lock()
            .map(|mut recent| recent.observe(self, sender_id, outcome, Instant::now()))
            .unwrap_or_default();
        if !matches.is_empty() {
            let record = serde_json::json!({
                "attempt_id": self.diagnostics.attempt_id,
                "matches": matches,
            });
            info!("chat.send.native_comparison {record}");
        }
    }

    fn request_error(
        &self,
        sender_id: &str,
        error: RequestError,
        http: Option<&SendResponseMetadata>,
        request_number: u8,
    ) -> ChatSendError {
        let outcome =
            serde_json::json!({"stage": "request", "http_status": response_status(&error)});
        self.failure(
            Some(sender_id),
            ChatSendError::from_request(error),
            outcome,
            http,
            Some(request_number),
        )
    }
}

const UNEXPECTED_MESSAGE: &str = "Could not send this message.";
const DEFAULT_DUPLICATE_MESSAGE: &str =
    "Your message is identical to the one you sent within the last 30 seconds.";
const DEFAULT_SLOWMODE_MESSAGE: &str = "This room is in slow mode. Wait before sending again.";
const DEFAULT_RATELIMIT_MESSAGE: &str =
    "Your message was not sent because you are sending messages too quickly.";

type RequestError = ClientRequestError<reqwest::Error>;

pub fn normalize_duplicate_key(message: &str) -> &str {
    message.trim()
}

pub fn format_duplicate_wait_message(retry_after_ms: u32) -> String {
    let seconds = retry_after_ms.div_ceil(1000).max(1);
    format!("Wait {seconds}s before sending the same message again.")
}

pub fn parse_slowmode_retry_after_ms(message: &str) -> Option<u32> {
    let tokens: Vec<&str> = message.split_whitespace().collect();
    for pair in tokens.windows(2) {
        let unit = pair[1].trim_end_matches(|c: char| !c.is_ascii_alphabetic());
        if !(unit.eq_ignore_ascii_case("second") || unit.eq_ignore_ascii_case("seconds")) {
            continue;
        }
        let Ok(seconds) = pair[0].parse::<u32>() else {
            continue;
        };
        if seconds > 0 {
            return seconds.checked_mul(1000);
        }
    }
    None
}

impl ChatSendError {
    pub(crate) fn unavailable_provider(
        error: String,
        diagnostics: Option<&ChatSendDiagnostics>,
    ) -> Self {
        Self {
            kind: ChatSendErrorKind::Unexpected,
            message: "Could not send the chat message.".into(),
            details: error,
            attempt_id: diagnostics.map(|value| value.attempt_id.clone()),
            retry_after_ms: None,
        }
    }

    fn new(kind: ChatSendErrorKind, message: impl Into<String>, details: String) -> Self {
        Self {
            kind,
            message: message.into(),
            details,
            attempt_id: None,
            retry_after_ms: None,
        }
    }

    fn with_retry_after_ms(mut self, retry_after_ms: Option<u32>) -> Self {
        self.retry_after_ms = retry_after_ms.filter(|&ms| ms > 0);
        self
    }

    pub fn missing_token() -> Self {
        Self::new(
            ChatSendErrorKind::Authentication,
            "Sign in to send messages.",
            "No active Twitch token".to_owned(),
        )
    }

    pub fn from_request(error: RequestError) -> Self {
        use ChatSendErrorKind::*;
        let (kind, message) = match (response_status(&error), &error) {
            (Some(401), _) => (
                Authentication,
                "Twitch could not authenticate this message. Try signing in again.",
            ),
            (Some(403), _) => (
                PermissionDenied,
                "Twitch denied permission to send messages in this channel.",
            ),
            (Some(429), _) => (
                RateLimited,
                "Twitch is limiting your messages. Wait before sending again.",
            ),
            (_, ClientRequestError::RequestError(source)) if source.is_timeout() => (
                Timeout,
                "Sending timed out. Your message may or may not have been delivered.",
            ),
            (_, ClientRequestError::RequestError(source)) if source.is_connect() => (
                Connection,
                "Could not connect to Twitch. Check your connection and try again.",
            ),
            _ => (Unexpected, UNEXPECTED_MESSAGE),
        };
        Self::new(kind, message, request_details(&error))
    }
}

fn response_status(error: &RequestError) -> Option<u16> {
    match error {
        ClientRequestError::HelixRequestPostError(
            HelixRequestPostError::Error { status, .. }
            | HelixRequestPostError::InvalidResponse { status, .. }
            | HelixRequestPostError::DeserializeError(_, _, _, status),
        ) => Some(status.as_u16()),
        _ => None,
    }
}

// The Error variant carries the request body, which holds the chat text; keep it out of reports.
fn request_details(error: &RequestError) -> String {
    match error {
        ClientRequestError::HelixRequestPostError(HelixRequestPostError::Error {
            error: reason,
            status,
            message,
            uri,
            ..
        }) => format!("{} {reason}: {message} ({uri})", status.as_u16()),
        _ => format!("{error:?}"),
    }
}

pub fn check_response(
    response: SendChatMessageResponse,
    duplicate_retry_after_ms: Option<u32>,
) -> Result<(), ChatSendError> {
    if response.is_sent {
        return Ok(());
    }
    let details = format!("{response:?}");
    if let Some(reason) = response.drop_reason {
        let non_empty_message = (!reason.message.trim().is_empty()).then_some(reason.message);
        match reason.code {
            ChatMessageDropCode::MsgDuplicate => {
                let retry_after_ms = duplicate_retry_after_ms.filter(|&ms| ms > 0);
                let message = retry_after_ms
                    .map(format_duplicate_wait_message)
                    .or(non_empty_message)
                    .unwrap_or_else(|| DEFAULT_DUPLICATE_MESSAGE.to_owned());
                return Err(
                    ChatSendError::new(ChatSendErrorKind::Duplicate, message, details)
                        .with_retry_after_ms(retry_after_ms),
                );
            }
            ChatMessageDropCode::MsgSlowmode => {
                let retry_after_ms = non_empty_message
                    .as_deref()
                    .and_then(parse_slowmode_retry_after_ms);
                let message =
                    non_empty_message.unwrap_or_else(|| DEFAULT_SLOWMODE_MESSAGE.to_owned());
                return Err(
                    ChatSendError::new(ChatSendErrorKind::SlowMode, message, details)
                        .with_retry_after_ms(retry_after_ms),
                );
            }
            ChatMessageDropCode::MsgRatelimit => {
                let message =
                    non_empty_message.unwrap_or_else(|| DEFAULT_RATELIMIT_MESSAGE.to_owned());
                return Err(ChatSendError::new(
                    ChatSendErrorKind::RateLimited,
                    message,
                    details,
                ));
            }
            _ => {
                if let Some(message) = non_empty_message {
                    return Err(ChatSendError::new(
                        ChatSendErrorKind::Rejected,
                        message,
                        details,
                    ));
                }
            }
        }
    }
    Err(ChatSendError::new(
        ChatSendErrorKind::Unexpected,
        UNEXPECTED_MESSAGE,
        details,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::time::Duration;

    fn response(is_sent: bool, reason: serde_json::Value) -> SendChatMessageResponse {
        serde_json::from_value(serde_json::json!({
            "message_id": "", "is_sent": is_sent, "drop_reason": reason,
        }))
        .unwrap()
    }

    fn request_error(status: u16) -> RequestError {
        HelixRequestPostError::Error {
            error: "Failure".to_owned(),
            status: status.try_into().unwrap(),
            message: "private diagnostic".to_owned(),
            uri: "https://api.twitch.tv/helix/chat/messages".parse().unwrap(),
            body: "secret request body".into(),
        }
        .into()
    }

    fn attempt<'a>(id: &str, broadcaster: &'a str, message: &'a str) -> SendAttempt<'a> {
        SendAttempt::new(
            broadcaster,
            message,
            Some(ChatSendDiagnostics {
                attempt_id: id.into(),
                ..Default::default()
            }),
        )
    }

    const NO_RETRY: Option<std::future::Ready<Option<twitch_oauth2::UserToken>>> = None;

    struct MockTransport<'a> {
        expected_message: &'a str,
        replies: Mutex<VecDeque<Result<Response, reqwest::Error>>>,
    }

    impl<'a> MockTransport<'a> {
        fn new(message: &'a str, reply: Result<Response, reqwest::Error>) -> Self {
            Self::with_replies(message, [reply])
        }

        fn with_replies(
            message: &'a str,
            replies: impl IntoIterator<Item = Result<Response, reqwest::Error>>,
        ) -> Self {
            Self {
                expected_message: message,
                replies: Mutex::new(replies.into_iter().collect()),
            }
        }
    }

    impl<'a> HttpClient for MockTransport<'a> {
        type Error = reqwest::Error;

        fn req(
            &self,
            request: Request,
        ) -> impl Future<Output = Result<Response, Self::Error>> + Send + use<'a> {
            assert_eq!(request.uri().path(), "/helix/chat/messages");
            assert_eq!(request.method(), "POST");
            let payload: serde_json::Value = serde_json::from_slice(request.body()).unwrap();
            assert_eq!(
                payload,
                serde_json::json!({
                    "broadcaster_id": "1", "sender_id": "2", "message": self.expected_message,
                })
            );
            std::future::ready(self.replies.lock().unwrap().pop_front().unwrap())
        }
    }

    fn mock_token() -> twitch_oauth2::UserToken {
        twitch_oauth2::UserToken::from_existing_unchecked(
            "secret-access",
            None,
            "client",
            None,
            "viewer".into(),
            "2".into(),
            Some(vec![twitch_oauth2::Scope::UserWriteChat]),
            None,
        )
    }

    #[test]
    fn confirms_delivery_and_preserves_known_or_unknown_refusals() {
        assert!(check_response(response(true, serde_json::Value::Null), None).is_ok());
        for code in ["msg_rejected", "future_code"] {
            let error = check_response(
                response(
                    false,
                    serde_json::json!({
                        "code": code, "message": "Your message is being checked by mods.",
                    }),
                ),
                None,
            )
            .unwrap_err();
            assert_eq!(error.kind, ChatSendErrorKind::Rejected);
            assert_eq!(error.message, "Your message is being checked by mods.");
            assert_eq!(error.retry_after_ms, None);
            assert!(error.details.contains("code"));
        }
    }

    #[test]
    fn duplicate_helix_refusal_preserves_inline_feedback() {
        let message = "Your message was not sent because it is identical to the previous one you sent, less than 30 seconds ago.";
        let error = SendAttempt::new(
            "1",
            "repeated message",
            Some(ChatSendDiagnostics {
                attempt_id: "duplicate-attempt".into(),
                ..Default::default()
            }),
        )
        .response(
            "2",
            response(
                false,
                serde_json::json!({"code": "msg_duplicate", "message": message}),
            ),
            None,
            1,
            None,
        )
        .result
        .unwrap_err();

        assert_eq!(error.kind, ChatSendErrorKind::Duplicate);
        assert_eq!(error.message, message);
        assert_eq!(error.retry_after_ms, None);
        assert_eq!(error.attempt_id.as_deref(), Some("duplicate-attempt"));
        assert!(error.details.contains("MsgDuplicate"));
    }

    #[test]
    fn classifies_soft_cooldowns_and_parses_retry_durations() {
        let duplicate_timed = check_response(
            response(
                false,
                serde_json::json!({
                    "code": "msg_duplicate",
                    "message": "Your message is identical to the one you sent within the last 30 seconds.",
                }),
            ),
            Some(17_200),
        )
        .unwrap_err();
        assert_eq!(duplicate_timed.kind, ChatSendErrorKind::Duplicate);
        assert!(duplicate_timed.kind.is_soft_cooldown());
        assert_eq!(duplicate_timed.retry_after_ms, Some(17_200));
        assert_eq!(
            duplicate_timed.message,
            "Wait 18s before sending the same message again."
        );

        let duplicate_unknown = check_response(
            response(
                false,
                serde_json::json!({
                    "code": "msg_duplicate",
                    "message": "Your message is identical to the one you sent within the last 30 seconds.",
                }),
            ),
            None,
        )
        .unwrap_err();
        assert_eq!(duplicate_unknown.kind, ChatSendErrorKind::Duplicate);
        assert_eq!(duplicate_unknown.retry_after_ms, None);
        assert_eq!(
            duplicate_unknown.message,
            "Your message is identical to the one you sent within the last 30 seconds."
        );

        let duplicate_zero = check_response(
            response(
                false,
                serde_json::json!({"code": "msg_duplicate", "message": "  "}),
            ),
            Some(0),
        )
        .unwrap_err();
        assert_eq!(duplicate_zero.kind, ChatSendErrorKind::Duplicate);
        assert_eq!(duplicate_zero.retry_after_ms, None);
        assert_eq!(duplicate_zero.message, DEFAULT_DUPLICATE_MESSAGE);

        let slowmode_plural = check_response(
            response(
                false,
                serde_json::json!({
                    "code": "msg_slowmode",
                    "message": "This room is in slow mode and you are sending messages too quickly. You will be able to talk again in 15 seconds.",
                }),
            ),
            None,
        )
        .unwrap_err();
        assert_eq!(slowmode_plural.kind, ChatSendErrorKind::SlowMode);
        assert!(slowmode_plural.kind.is_soft_cooldown());
        assert_eq!(slowmode_plural.retry_after_ms, Some(15_000));

        assert_eq!(
            parse_slowmode_retry_after_ms("You will be able to talk again in 1 second."),
            Some(1_000)
        );
        assert_eq!(
            parse_slowmode_retry_after_ms("You will be able to talk again in 0 seconds."),
            None
        );
        assert_eq!(parse_slowmode_retry_after_ms("Slow mode active."), None);

        let ratelimit = check_response(
            response(
                false,
                serde_json::json!({
                    "code": "msg_ratelimit",
                    "message": "Your message was not sent because you are sending messages too quickly.",
                }),
            ),
            None,
        )
        .unwrap_err();
        assert_eq!(ratelimit.kind, ChatSendErrorKind::RateLimited);
        assert!(ratelimit.kind.is_soft_cooldown());
        assert_eq!(ratelimit.retry_after_ms, None);
    }

    #[test]
    fn unexplained_refusals_are_technical_failures() {
        for reason in [
            serde_json::Value::Null,
            serde_json::json!({"code":"future_code", "message":"  "}),
        ] {
            assert_eq!(
                check_response(response(false, reason), None)
                    .unwrap_err()
                    .kind,
                ChatSendErrorKind::Unexpected
            );
        }
    }

    #[test]
    fn classifies_only_supported_statuses_and_keeps_diagnostics_separate() {
        for (status, expected) in [
            (401, ChatSendErrorKind::Authentication),
            (403, ChatSendErrorKind::PermissionDenied),
            (429, ChatSendErrorKind::RateLimited),
            (400, ChatSendErrorKind::Unexpected),
            (422, ChatSendErrorKind::Unexpected),
            (500, ChatSendErrorKind::Unexpected),
        ] {
            let error = ChatSendError::from_request(request_error(status));
            assert_eq!(error.kind, expected);
            assert!(!error.message.contains("private diagnostic"));
            assert!(error.details.contains("private diagnostic"));
            assert!(error.details.contains(&status.to_string()));
            assert!(error.details.contains("helix/chat/messages"));
            assert!(!error.details.contains("secret request body"));
        }
        assert_eq!(
            ChatSendError::missing_token().kind,
            ChatSendErrorKind::Authentication
        );
        let error = ChatSendError::from_request(ClientRequestError::Custom("401 timeout".into()));
        assert_eq!(error.kind, ChatSendErrorKind::Unexpected);
        assert!(error.details.contains("401 timeout"));
    }

    #[test]
    fn compares_accepted_and_rejected_payloads_by_account_room_and_time() {
        use SendOutcome::{Accepted, Rejected};

        let mut history = RecentSends::default();
        let start = Instant::now();
        for (id, broadcaster, sender, text) in [
            ("exact", "1", "2", "Kappa "),
            ("trimmed", "1", "2", "Kappa"),
            ("other-room", "3", "2", "Kappa "),
            ("other-sender", "1", "3", "Kappa "),
            ("trailing-tab", "1", "2", "Kappa\t"),
            ("leading-space", "1", "2", " Kappa "),
            ("trailing-nbsp", "1", "2", "Kappa\u{a0}"),
            ("different-case", "1", "2", "kappa "),
        ] {
            let send = attempt(id, broadcaster, text);
            assert!(history.observe(&send, sender, Accepted, start).is_empty());
        }

        let rejected_at = start + COMPARISON_WINDOW;
        let rejection = attempt("rejected", "1", "Kappa ");
        let preceding = history.observe(&rejection, "2", Rejected, rejected_at);
        assert_eq!(
            serde_json::to_value(preceding).unwrap(),
            serde_json::json!([
                {"rejected_attempt_id": "rejected", "accepted_attempt_id": "exact",
                 "accepted_delta_ms": -120000, "match_kind": "exact"},
                {"rejected_attempt_id": "rejected", "accepted_attempt_id": "trimmed",
                 "accepted_delta_ms": -120000, "match_kind": "trailing_ascii_spaces"},
            ]),
        );

        let repeat = attempt("repeat", "1", "Kappa");
        assert!(history
            .observe(&repeat, "2", Rejected, rejected_at + Duration::from_secs(1))
            .is_empty());
        let later = attempt("later", "1", "Kappa ");
        let following = history.observe(&later, "2", Accepted, rejected_at + COMPARISON_WINDOW);
        assert_eq!(following.len(), 2);
        assert_eq!(following[0].rejected_attempt_id, "rejected");
        assert_eq!(following[0].accepted_attempt_id, "later");
        assert_eq!(following[0].accepted_delta_ms, 120000);
        assert!(matches!(following[0].match_kind, MatchKind::Exact));
        assert_eq!(following[1].rejected_attempt_id, "repeat");
        assert_eq!(following[1].accepted_delta_ms, 119000);
        assert!(matches!(
            following[1].match_kind,
            MatchKind::TrailingAsciiSpaces
        ));
        assert!(history
            .observe(
                &later,
                "2",
                Accepted,
                rejected_at + COMPARISON_WINDOW + Duration::from_secs(2)
            )
            .is_empty());

        let duplicate = response(
            false,
            serde_json::json!({"code": "msg_duplicate", "message": "Duplicate"}),
        );
        assert!(SendOutcome::from_response(&duplicate).is_none());
    }

    #[test]
    fn evicts_oldest_send_at_the_comparison_capacity() {
        let mut history = RecentSends::default();
        let now = Instant::now();
        let evicted = attempt("first", "1", "Kappa");
        history.observe(&evicted, "2", SendOutcome::Accepted, now);
        for _ in 0..RECENT_SEND_LIMIT {
            let send = attempt("other", "1", "unrelated");
            history.observe(&send, "2", SendOutcome::Accepted, now);
        }
        assert_eq!(history.sends.len(), RECENT_SEND_LIMIT);
        let rejection = attempt("rejected", "1", "Kappa");
        assert!(history
            .observe(&rejection, "2", SendOutcome::Rejected, now)
            .is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn send_diagnostics_are_correlated_lossless_and_visible_at_info() {
        if crate::logging::run_log_test_in_child(
            "chat_send::tests::send_diagnostics_are_correlated_lossless_and_visible_at_info",
        ) {
            return;
        }
        use std::sync::{Arc, Mutex};
        use tracing::instrument::WithSubscriber;
        #[derive(Clone)]
        struct Output(Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for Output {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let output = Arc::new(Mutex::new(Vec::new()));
        let captured = output.clone();
        let subscriber = tracing_subscriber::fmt()
            .without_time()
            .with_ansi(false)
            .with_max_level(tracing::Level::INFO)
            .with_writer(move || Output(captured.clone()))
            .finish();
        let payload = "Kappa \u{200b}\n🥳";
        async {
            let token = mock_token();
            let accepted = || {
                Response::new(
                    r#"{"data":[{"message_id":"abc-123","is_sent":true,"drop_reason":null}]}"#
                        .into(),
                )
            };
            let completion = EmoteCompletionDiagnostics {
                mode: "colon".into(),
                method: "keyboard".into(),
                emote_id: "25".into(),
                emote_name: "private-success-emote".into(),
                provider: "Twitch".into(),
                scope: "Global".into(),
                edited_since_selection: false,
            };
            let success = SendAttempt::new(
                "1",
                "private-success-message",
                Some(ChatSendDiagnostics {
                    attempt_id: "success-id".into(),
                    channel_login: "maya".into(),
                    last_completion: Some(completion.clone()),
                    key_events: Vec::new(),
                }),
            );
            success
                .send(
                    &MockTransport::new("private-success-message", Ok(accepted())),
                    &token,
                    NO_RETRY,
                )
                .await
                .unwrap();
            for (id, message) in [("typed-emote", "Kappa"), ("completed-emote", "Kappa ")] {
                attempt(id, "1", message)
                    .send(
                        &MockTransport::new(message, Ok(accepted())),
                        &token,
                        NO_RETRY,
                    )
                    .await
                    .unwrap();
            }
            let duplicate = SendAttempt::new(
                "1",
                "private-duplicate-message",
                Some(ChatSendDiagnostics {
                    attempt_id: "duplicate-id".into(),
                    channel_login: "maya".into(),
                    last_completion: Some(completion.clone()),
                    key_events: Vec::new(),
                }),
            );
            let duplicate_error = duplicate
                .send_with_duplicate_lookup(
                    &MockTransport::new(
                        "private-duplicate-message",
                        Ok(refused_reply(
                            "msg_duplicate",
                            "",
                            "Your message is identical to the one you sent within the last 30 seconds.",
                        )),
                    ),
                    &token,
                    NO_RETRY,
                    |_| Some(12_300),
                )
                .await
                .unwrap_err();
            assert_eq!(duplicate_error.kind, ChatSendErrorKind::Duplicate);
            assert_eq!(duplicate_error.retry_after_ms, Some(12_300));
            let rate_limited_response = tauri::http::Response::builder()
                .status(429)
                .body(
                    r#"{"error":"Too Many Requests","status":429,"message":"private diagnostic"}"#
                        .into(),
                )
                .unwrap();
            let rate_limited = SendAttempt::new(
                "1",
                "private-ratelimit-message",
                Some(ChatSendDiagnostics {
                    attempt_id: "ratelimit-id".into(),
                    ..Default::default()
                }),
            );
            assert_eq!(
                rate_limited
                    .send(
                        &MockTransport::new(
                            "private-ratelimit-message",
                            Ok(rate_limited_response),
                        ),
                        &token,
                        NO_RETRY,
                    )
                    .await
                    .unwrap_err()
                    .kind,
                ChatSendErrorKind::RateLimited
            );
            let rejection = SendAttempt::new(
                "1",
                payload,
                Some(ChatSendDiagnostics {
                    attempt_id: "rejection-id".into(),
                    channel_login: "maya".into(),
                    last_completion: Some(EmoteCompletionDiagnostics {
                        emote_name: "Kappa".into(),
                        ..completion
                    }),
                    key_events: Vec::new(),
                }),
            );
            let refusal_body = serde_json::json!({
                "data": [{"message_id": "", "is_sent": false, "drop_reason": {
                    "code": "msg_rejected", "message": "Please try again later.",
                }}],
            });
            let refused = tauri::http::Response::builder()
                .header("Ratelimit-Limit", "800")
                .header("Ratelimit-Remaining", "7")
                .header("Ratelimit-Reset", "1781653392")
                .header("set-cookie", "secret-cookie")
                .body(refusal_body.to_string().into())
                .unwrap();
            let error = rejection
                .send(&MockTransport::new(payload, Ok(refused)), &token, NO_RETRY)
                .await
                .unwrap_err();
            assert_eq!(error.attempt_id.as_deref(), Some("rejection-id"));
            assert_eq!(error.kind, ChatSendErrorKind::Rejected);
            assert!(!error.details.contains(payload));
            attempt("accepted-after", "1", payload)
                .send(
                    &MockTransport::new(payload, Ok(accepted())),
                    &token,
                    NO_RETRY,
                )
                .await
                .unwrap();

            let unauthorized = tauri::http::Response::builder()
                .status(403)
                .header("ratelimit-remaining", "secret-invalid-header")
                .body(
                    r#"{"error":"Unauthorized","status":401,"message":"private diagnostic"}"#
                        .into(),
                )
                .unwrap();
            let error = attempt("request-id", "1", "failed request")
                .send(
                    &MockTransport::new("failed request", Ok(unauthorized)),
                    &token,
                    Some(async { panic!("HTTP errors must not retry") }),
                )
                .await
                .unwrap_err();
            assert_eq!(error.attempt_id.as_deref(), Some("request-id"));
            assert_eq!(error.kind, ChatSendErrorKind::Authentication);

            let transport_error = reqwest::Client::new()
                .get("invalid URL")
                .build()
                .unwrap_err();
            let error = attempt("transport-id", "1", "transport failure")
                .send(
                    &MockTransport::new("transport failure", Err(transport_error)),
                    &token,
                    Some(async { panic!("Transport errors must not retry") }),
                )
                .await
                .unwrap_err();
            assert_eq!(error.attempt_id.as_deref(), Some("transport-id"));
            assert_eq!(error.kind, ChatSendErrorKind::Unexpected);
            let message = "retry diagnostics payload";
            let retry_transport = MockTransport::with_replies(
                message,
                [
                    Ok(refused_reply("msg_rejected", "", "Try again later")),
                    Ok(accepted()),
                ],
            );
            let started = tokio::time::Instant::now();
            attempt("retried-id", "1", message)
                .send(
                    &retry_transport,
                    &token,
                    Some(std::future::ready(Some(mock_token()))),
                )
                .await
                .unwrap();
            assert_eq!(started.elapsed(), Duration::from_secs(1));
            assert!(retry_transport.replies.lock().unwrap().is_empty());

            let absent = SendAttempt::new("1", "no token", None);
            let next = SendAttempt::new("1", "no token", None);
            assert_ne!(absent.diagnostics.attempt_id, next.diagnostics.attempt_id);
            assert!(!absent.diagnostics.attempt_id.is_empty());
            assert_eq!(
                absent.missing_token().attempt_id.as_deref(),
                Some(absent.diagnostics.attempt_id.as_str())
            );
        }
        .with_subscriber(subscriber)
        .await;
        let output = String::from_utf8(output.lock().unwrap().clone()).unwrap();
        assert!(!output.contains("private-success-message"));
        assert!(!output.contains("private-duplicate-message"));
        assert!(!output.contains("private-ratelimit-message"));
        assert!(!output.contains("private-success-emote"));
        assert!(!output.contains("secret request body"));
        assert!(!output.contains("private diagnostic"));
        assert!(!output.contains("secret-access"));
        assert!(!output.contains("secret-cookie"));
        assert!(!output.contains("secret-invalid-header"));
        let records: Vec<serde_json::Value> = output
            .lines()
            .map(|line| serde_json::from_str(&line[line.find('{').unwrap()..]).unwrap())
            .collect();
        let duplicate_record = records
            .iter()
            .find(|record| {
                record["attempt_id"] == "duplicate-id" && record.get("retry_after_ms").is_some()
            })
            .unwrap();
        assert_eq!(duplicate_record["kind"], "duplicate");
        assert_eq!(duplicate_record["retry_after_ms"], 12_300);
        assert!(duplicate_record.get("message").is_none());
        assert!(output.contains("INFO") && output.contains("chat.send.native_cooldown"));
        let rejection = records
            .iter()
            .find(|record| {
                record["attempt_id"] == "rejection-id" && record.get("message").is_some()
            })
            .unwrap();
        assert_eq!(rejection["message"], payload);
        assert_eq!(rejection["utf8_bytes"], 14);
        assert_eq!(rejection["utf16_length"], 10);
        assert_eq!(rejection["scalar_length"], 9);
        assert_eq!(
            rejection["unusual_codepoints"],
            serde_json::json!([
                {"index":5,"codepoint":"U+0020"}, {"index":6,"codepoint":"U+200B"},
                {"index":7,"codepoint":"U+000A"}, {"index":8,"codepoint":"U+1F973"},
            ])
        );
        assert_eq!(rejection["outcome"]["drop_reason"]["code"], "msg_rejected");
        assert_eq!(
            rejection["http"],
            serde_json::json!({
                "status": 200, "ratelimit_limit": 800, "ratelimit_remaining": 7,
                "ratelimit_reset": 1781653392,
            })
        );
        assert_eq!(rejection["sender_id"], "2");
        assert_eq!(
            rejection["composer"]["last_completion"]["emote_name"],
            "Kappa"
        );
        let http_error = records
            .iter()
            .find(|record| {
                record["attempt_id"] == "request-id" && record["outcome"]["http_status"] == 401
            })
            .unwrap();
        assert_eq!(http_error["http"], serde_json::json!({"status": 403}));
        assert!(records
            .iter()
            .any(|record| record["attempt_id"] == "transport-id"
                && record["outcome"]["stage"] == "request"
                && record.get("http").is_none()));
        let comparison = records
            .iter()
            .find(|record| record.get("matches").is_some())
            .unwrap();
        assert_eq!(comparison["attempt_id"], "accepted-after");
        let delta = comparison["matches"][0]["accepted_delta_ms"]
            .as_i64()
            .unwrap();
        assert!((0..=120000).contains(&delta));
        assert_eq!(
            comparison["matches"],
            serde_json::json!([{
                "rejected_attempt_id": "rejection-id",
                "accepted_attempt_id": "accepted-after",
                "match_kind": "exact",
                "accepted_delta_ms": delta,
            }])
        );
        let retry_lines: Vec<_> = output
            .lines()
            .filter(|line| line.contains("chat.send.native_retry"))
            .collect();
        assert_eq!(retry_lines.len(), 1);
        assert!(retry_lines[0].contains("WARN"));
        assert!(!retry_lines[0].contains("retry diagnostics payload"));
        let retry = records
            .iter()
            .filter(|record| record["attempt_id"] == "retried-id")
            .collect::<Vec<_>>();
        assert_eq!(retry.len(), 4);
        assert_eq!(retry[1]["request_number"], 1);
        assert_eq!(retry[1]["http"]["status"], 200);
        assert_eq!(retry[2]["request_number"], 2);
        assert_eq!(retry[2]["drop_code"], "msg_rejected");
        assert_eq!(retry[3]["request_number"], 2);
        assert_eq!(retry[3]["outcome"]["is_sent"], true);
        assert_eq!(retry[3]["http"]["status"], 200);
        assert_eq!(output.matches("WARN").count(), 6);
    }

    fn refused_reply(code: &str, message_id: &str, message: &str) -> Response {
        Response::new(
            serde_json::json!({
                "data": [{
                    "message_id": message_id,
                    "is_sent": false,
                    "drop_reason": {"code": code, "message": message},
                }]
            })
            .to_string()
            .into(),
        )
    }

    #[tokio::test(start_paused = true)]
    async fn retry_returns_the_second_rejection_without_a_third_request() {
        let message = "two refusals";
        let transport = MockTransport::with_replies(
            message,
            [
                Ok(refused_reply("msg_rejected", "", "First rejection")),
                Ok(refused_reply("msg_rejected", "", "Second rejection")),
            ],
        );
        let token = mock_token();
        let error = attempt("two-refusals", "1", message)
            .send(
                &transport,
                &token,
                Some(std::future::ready(Some(mock_token()))),
            )
            .await
            .unwrap_err();
        assert_eq!(error.message, "Second rejection");
        assert_eq!(error.attempt_id.as_deref(), Some("two-refusals"));
        assert!(transport.replies.lock().unwrap().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn skips_retry_for_other_drop_codes_and_responses_with_message_ids() {
        let token = mock_token();
        for (code, message_id) in [("msg_duplicate", ""), ("msg_rejected", "message-id")] {
            let transport = MockTransport::new(code, Ok(refused_reply(code, message_id, "Denied")));
            let started = tokio::time::Instant::now();
            let result = attempt(code, "1", code)
                .send(
                    &transport,
                    &token,
                    Some(async { panic!("Ineligible retry") }),
                )
                .await;
            assert!(result.is_err());
            assert_eq!(started.elapsed(), Duration::ZERO);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn keeps_the_first_error_if_retry_is_disabled_or_loses_its_session() {
        let message = "one refusal";
        let token = mock_token();
        let retry_policies = [
            (NO_RETRY, Duration::ZERO),
            (Some(std::future::ready(None)), Duration::from_secs(1)),
        ];
        for (retry, expected_delay) in retry_policies {
            let transport = MockTransport::new(
                message,
                Ok(refused_reply("msg_rejected", "", "Original rejection")),
            );
            let started = tokio::time::Instant::now();
            let error = attempt("skipped-retry", "1", message)
                .send(&transport, &token, retry)
                .await
                .unwrap_err();
            assert_eq!(error.message, "Original rejection");
            assert_eq!(started.elapsed(), expected_delay);
        }
    }

    #[tokio::test]
    async fn classifies_timeout_from_existing_reqwest_flag() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_millis(100))
            .build()
            .unwrap();
        let timeout = client
            .get(format!("http://{address}"))
            .send()
            .await
            .unwrap_err();
        assert!(timeout.is_timeout());
        assert_eq!(
            ChatSendError::from_request(ClientRequestError::RequestError(timeout)).kind,
            ChatSendErrorKind::Timeout
        );
    }
}
