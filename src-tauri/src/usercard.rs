use crate::chat::{
    provider::ChatProvider,
    runtime::ChatRuntime,
    users::{UserProfile, UserState},
    ChatEngine, ProviderId,
};
use crate::types::{AppearanceTheme, BadgeRef, UserCardChrome, UserCardPlacement};
use crate::{app_settings, network::NetworkRuntime, StateSyncer};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, Mutex,
};
use std::time::Duration;
use tauri::{
    AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};
use tokio::sync::watch;

const STATE_EVENT: &str = "user-card-state";
const MIN_CARD_HEIGHT: f64 = 120.0;
const DEFAULT_MAX_AUTO_HEIGHT: f64 = 420.0;
const STANDBY_INITIAL_DELAY: Duration = Duration::from_millis(500);
const STANDBY_REPLACE_DELAY: Duration = Duration::from_millis(250);

#[derive(Clone, Debug, Deserialize, specta::Type)]
pub struct UserCardTarget {
    pub provider: String,
    pub user_id: Option<String>,
    pub login: String,
    pub display_name: String,
    pub channel_id: String,
    pub channel_login: String,
    pub anchor: CardAnchor,
}

#[derive(Clone, Debug, Default, Deserialize, specta::Type)]
pub struct CardAnchor {
    #[specta(type = specta_typescript::Number)]
    pub x: f64,
    #[specta(type = specta_typescript::Number)]
    pub y: f64,
    #[specta(type = specta_typescript::Number)]
    pub width: f64,
    #[specta(type = specta_typescript::Number)]
    pub height: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ProfileStatus {
    Loading,
    Ready,
    Unavailable,
    Error,
}

#[derive(Clone, Debug, PartialEq, Serialize, specta::Type)]
pub struct UserCardState {
    pub provider: String,
    pub user_id: Option<String>,
    pub login: String,
    pub display_name: String,
    pub color: Option<String>,
    pub profile_image_url: Option<String>,
    pub profile_url: Option<String>,
    pub badges: Option<Vec<BadgeRef>>,
    pub channel_id: String,
    pub channel_login: String,
    pub profile_status: ProfileStatus,
    pub error: Option<String>,
    pub pinned: bool,
    pub chrome: UserCardChrome,
    pub native_frame: bool,
    pub revision: u64,
}

struct Card {
    provider: Arc<dyn ChatProvider>,
    target: UserCardTarget,
    state: UserCardState,
    activation: u64,
    armed: bool,
    native_ready: bool,
    ready_signal: watch::Sender<bool>,
    shown: bool,
    manual_resized: bool,
    expected_inner_size: Option<tauri::PhysicalSize<u32>>,
    initial_placement: Option<InitialPlacement>,
    request: u64,
    tasks: Vec<tauri::async_runtime::JoinHandle<()>>,
}

struct StandbyWindow {
    label: String,
    chrome: UserCardChrome,
    native_ready: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum StandbyClaim {
    Ready(String),
    Mismatch(String),
    None,
}

struct InitialPlacement {
    parent: String,
    anchor: CardAnchor,
    mode: UserCardPlacement,
}

impl Drop for Card {
    fn drop(&mut self) {
        for task in self.tasks.drain(..) {
            task.abort();
        }
    }
}

#[derive(Default)]
struct Registry {
    cards: HashMap<String, Card>,
    standby: Option<StandbyWindow>,
    standby_generation: u64,
    standby_scheduled: bool,
}

impl Registry {
    fn begin_standby_schedule(&mut self) -> Option<u64> {
        if self.standby.is_some() || self.standby_scheduled {
            return None;
        }
        self.standby_scheduled = true;
        Some(self.standby_generation)
    }

    fn cancel_standby_schedule(&mut self, expected_generation: u64) {
        if self.standby_generation == expected_generation {
            self.standby_scheduled = false;
        }
    }

    fn begin_standby_build(
        &mut self,
        expected_generation: u64,
        label: String,
        chrome: UserCardChrome,
    ) -> bool {
        if self.standby_generation != expected_generation || self.standby.is_some() {
            if self.standby_generation == expected_generation {
                self.standby_scheduled = false;
            }
            return false;
        }
        self.standby_scheduled = false;
        self.standby = Some(StandbyWindow {
            label,
            chrome,
            native_ready: false,
        });
        true
    }

    fn finish_standby_build(&mut self, expected_generation: u64, label: &str) -> bool {
        if self.standby_generation != expected_generation {
            return false;
        }
        if let Some(standby) = self.standby.as_mut().filter(|s| s.label == label) {
            standby.native_ready = true;
            return true;
        }
        false
    }

    fn clear_standby_label(&mut self, label: &str) {
        if self.standby.as_ref().is_some_and(|s| s.label == label) {
            self.standby = None;
        }
    }

    fn is_standby(&self, label: &str) -> bool {
        self.standby.as_ref().is_some_and(|s| s.label == label)
    }

    fn claim_standby(&mut self, chrome: UserCardChrome) -> StandbyClaim {
        match &self.standby {
            Some(standby) if standby.native_ready && standby.chrome == chrome => {
                StandbyClaim::Ready(self.standby.take().unwrap().label)
            }
            Some(standby) if standby.chrome != chrome => {
                self.standby_generation += 1;
                self.standby_scheduled = false;
                StandbyClaim::Mismatch(self.standby.take().unwrap().label)
            }
            _ => StandbyClaim::None,
        }
    }

    fn invalidate_standby(&mut self) -> Option<String> {
        self.standby_generation += 1;
        self.standby_scheduled = false;
        self.standby.take().map(|standby| standby.label)
    }

    fn invalidate_standby_for_chrome(&mut self, chrome: UserCardChrome) -> (Option<String>, bool) {
        if self.standby.as_ref().is_some_and(|s| s.chrome != chrome) || self.standby_scheduled {
            return (self.invalidate_standby(), true);
        }
        (None, false)
    }
    fn find(&self, provider: ProviderId, target: &UserCardTarget) -> Option<String> {
        self.cards
            .iter()
            .filter(|(_, card)| card.provider.id() == provider)
            .find(|(_, card)| match (&target.user_id, &card.target.user_id) {
                (Some(a), Some(b)) => a == b,
                _ => target.login.eq_ignore_ascii_case(&card.target.login),
            })
            .map(|(label, _)| label.clone())
    }

    fn focus(
        &mut self,
        label: &str,
        focused: bool,
        native_active: bool,
        close_on_unfocus: bool,
    ) -> bool {
        let Some(card) = self.cards.get_mut(label) else {
            return false;
        };
        if focused || native_active {
            card.armed = true;
        }
        !focused && !native_active && card.armed && !card.state.pinned && close_on_unfocus
    }

    fn resized(&mut self, label: &str, size: (u32, u32)) -> bool {
        let Some(card) = self.cards.get_mut(label) else {
            return false;
        };
        if !card.shown {
            return false;
        }
        if card
            .expected_inner_size
            .is_some_and(|expected| is_expected_size(size, (expected.width, expected.height)))
        {
            card.expected_inner_size = Some(tauri::PhysicalSize::new(size.0, size.1));
            return false;
        }
        card.manual_resized = true;
        true
    }

    fn resolve(&mut self, label: &str, id: &str, login: &str) -> Option<String> {
        let card = self.cards.get_mut(label)?;
        card.target.user_id = Some(id.into());
        card.target.login = login.into();
        let provider = card.provider.id();
        let other = self
            .cards
            .iter()
            .find(|(other, card)| {
                other.as_str() != label
                    && card.provider.id() == provider
                    && card.target.user_id.as_deref() == Some(id)
            })
            .map(|(label, _)| label.clone());
        let Some(other) = other else {
            return Some(label.into());
        };
        let incoming = self.cards.remove(label)?;
        let survivor = self.cards.get_mut(&other)?;
        if incoming.activation > survivor.activation {
            survivor.target = incoming.target.clone();
            survivor.activation = incoming.activation;
        }
        survivor.state.pinned |= incoming.state.pinned;
        Some(other)
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct FlightKey {
    session: usize,
    provider: ProviderId,
    user_id: Option<String>,
    login: Option<String>,
}

type LookupResult = Result<Option<UserProfile>, String>;
struct Flight {
    id: u64,
    sender: watch::Sender<Option<LookupResult>>,
}

#[cfg(feature = "memory-diagnostics")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UserCardDiagnostics {
    pub tracked: usize,
    pub shown: usize,
    pub pinned: usize,
    pub standby: bool,
    pub standby_ready: bool,
    pub flights: usize,
    pub badge_refs: usize,
    pub badge_bytes: usize,
}

#[derive(Default)]
pub struct UserCardRuntime {
    registry: Mutex<Registry>,
    flights: Mutex<HashMap<FlightKey, Flight>>,
    next: AtomicU64,
}

impl UserCardRuntime {
    fn next(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub(crate) fn provider_for_window(&self, label: &str) -> Option<ProviderId> {
        self.registry
            .lock()
            .unwrap()
            .cards
            .get(label)
            .map(|card| card.provider.id())
    }

    pub(crate) fn pinned_channels(
        &self,
    ) -> HashMap<ProviderId, (HashSet<String>, HashSet<String>)> {
        let registry = self.registry.lock().unwrap();
        let mut pinned: HashMap<ProviderId, (HashSet<String>, HashSet<String>)> = HashMap::new();
        for card in registry.cards.values() {
            let entry = pinned.entry(card.provider.id()).or_default();
            if !card.target.channel_id.is_empty() {
                entry.0.insert(card.target.channel_id.clone());
            }
            if !card.target.channel_login.is_empty() {
                entry
                    .1
                    .insert(card.target.channel_login.to_ascii_lowercase());
            }
        }
        pinned
    }

    #[cfg(feature = "memory-diagnostics")]
    pub fn diagnostics(&self) -> UserCardDiagnostics {
        let registry = self.registry.lock().unwrap();
        let mut stats = UserCardDiagnostics {
            tracked: registry.cards.len(),
            standby: registry.standby.is_some(),
            standby_ready: registry
                .standby
                .as_ref()
                .is_some_and(|standby| standby.native_ready),
            ..Default::default()
        };
        for card in registry.cards.values() {
            if card.shown {
                stats.shown += 1;
            }
            if card.state.pinned {
                stats.pinned += 1;
            }
            if let Some(badges) = &card.state.badges {
                stats.badge_refs += badges.len();
                stats.badge_bytes +=
                    crate::chat::store::estimated_badge_vec_bytes(badges, badges.capacity());
            }
        }
        drop(registry);
        stats.flights = self.flights.lock().unwrap().len();
        stats
    }

    pub fn close_all(&self, app: &AppHandle) {
        let (cards, standby) = {
            let mut registry = self.registry.lock().unwrap();
            let cards = std::mem::take(&mut registry.cards);
            let standby = registry.invalidate_standby();
            (cards, standby)
        };
        let mut labels: Vec<_> = cards.keys().cloned().collect();
        if let Some(standby) = standby {
            labels.push(standby);
        }
        drop(cards);
        self.flights.lock().unwrap().clear();
        for label in labels {
            if let Some(window) = app.get_webview_window(&label) {
                let _ = window.close();
            }
        }
    }

    pub fn schedule_standby(&self, app: AppHandle, delay: Duration) {
        let Some(generation) = self.registry.lock().unwrap().begin_standby_schedule() else {
            return;
        };
        tauri::async_runtime::spawn(async move {
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            let runtime = app.state::<UserCardRuntime>();
            let session_active = app
                .try_state::<ChatRuntime>()
                .and_then(|chat| chat.current().ok())
                .is_some_and(|engine| engine.active());
            if !session_active || app.get_webview_window("main").is_none() {
                runtime
                    .registry
                    .lock()
                    .unwrap()
                    .cancel_standby_schedule(generation);
                return;
            }
            let preferences = app_settings(app.state::<StateSyncer>().inner());
            let theme = window_theme(preferences.appearance.theme);
            let chrome = preferences.chat.user_card_chrome;
            let label = format!("user-card-{}", runtime.next());
            if !runtime.registry.lock().unwrap().begin_standby_build(
                generation,
                label.clone(),
                chrome,
            ) {
                return;
            }
            let built = build_card_window(&app, &label, "User card", chrome, theme);
            let card = match built {
                Ok(card) => card,
                Err(error) => {
                    tracing::debug!(%error, "could not pre-warm standby user card window");
                    runtime.registry.lock().unwrap().clear_standby_label(&label);
                    return;
                }
            };
            wire_card_window(&app, &card, chrome);
            let still_active = app
                .try_state::<ChatRuntime>()
                .and_then(|chat| chat.current().ok())
                .is_some_and(|engine| engine.active())
                && app.get_webview_window("main").is_some();
            let accepted = still_active
                && runtime
                    .registry
                    .lock()
                    .unwrap()
                    .finish_standby_build(generation, &label);
            if !accepted {
                runtime.registry.lock().unwrap().clear_standby_label(&label);
                let _ = card.close();
            }
        });
    }

    pub fn prewarm_for_session(&self, app: AppHandle) {
        self.schedule_standby(app, STANDBY_INITIAL_DELAY);
    }

    pub fn sync_settings(&self, app: &AppHandle, chrome: UserCardChrome) {
        let (stale, should_reschedule) = self
            .registry
            .lock()
            .unwrap()
            .invalidate_standby_for_chrome(chrome);
        if let Some(label) = stale {
            if let Some(window) = app.get_webview_window(&label) {
                let _ = window.close();
            }
        }
        if should_reschedule {
            let session_active = app
                .try_state::<ChatRuntime>()
                .and_then(|chat| chat.current().ok())
                .is_some_and(|engine| engine.active());
            if session_active {
                self.schedule_standby(app.clone(), STANDBY_REPLACE_DELAY);
            }
        }
    }

    fn sync_cache(&self, app: &AppHandle, label: &str, engine: &ChatEngine) {
        let target = self
            .registry
            .lock()
            .unwrap()
            .cards
            .get(label)
            .map(|card| (card.provider.clone(), card.target.clone()));
        let Some((provider, target)) = target else {
            return;
        };
        let Some(cached) =
            engine.cached_user_for(provider.id(), target.user_id.as_deref(), &target.login)
        else {
            return;
        };
        let changed = {
            let mut registry = self.registry.lock().unwrap();
            let Some(card) = registry.cards.get_mut(label) else {
                return;
            };
            if card.target.channel_id != target.channel_id
                || card.target.user_id != target.user_id
                || card.target.login != target.login
            {
                return;
            }
            card.target.user_id = Some(cached.user_id.clone());
            card.target.login = cached.login.clone();
            apply_cached_user(
                &mut card.state,
                provider.as_ref(),
                &cached,
                &target.channel_id,
            )
        };
        if changed {
            self.publish(app, label);
        }
    }

    fn watch_cache(&self, app: AppHandle, label: String, engine: Arc<ChatEngine>) {
        let mut changes = engine.user_changes();
        let owner = label.clone();
        let task = tauri::async_runtime::spawn(async move {
            loop {
                app.state::<UserCardRuntime>()
                    .sync_cache(&app, &label, &engine);
                if changes.changed().await.is_err() || !engine.active() {
                    break;
                }
            }
        });
        self.track(&owner, task);
    }

    fn publish(&self, app: &AppHandle, label: &str) {
        let state = self
            .registry
            .lock()
            .unwrap()
            .cards
            .get_mut(label)
            .map(|card| {
                card.state.revision += 1;
                card.state.clone()
            });
        if let Some(state) = state {
            let _ = app.emit_to(label, STATE_EVENT, &state);
        }
    }

    fn track(&self, label: &str, task: tauri::async_runtime::JoinHandle<()>) {
        let mut registry = self.registry.lock().unwrap();
        if let Some(card) = registry.cards.get_mut(label) {
            card.tasks.retain(|task| !task.inner().is_finished());
            card.tasks.push(task);
        } else {
            task.abort();
        }
    }

    fn lookup(
        &self,
        app: AppHandle,
        provider: Arc<dyn ChatProvider>,
        target: UserCardTarget,
        engine: Arc<ChatEngine>,
    ) -> watch::Receiver<Option<LookupResult>> {
        let key = FlightKey {
            session: Arc::as_ptr(&engine) as usize,
            provider: provider.id(),
            user_id: target.user_id.clone(),
            login: target.user_id.is_none().then(|| target.login.clone()),
        };
        let mut flights = self.flights.lock().unwrap();
        if let Some(flight) = flights.get(&key) {
            return flight.sender.subscribe();
        }
        let (sender, receiver) = watch::channel(None);
        let id = self.next();
        flights.insert(
            key.clone(),
            Flight {
                id,
                sender: sender.clone(),
            },
        );
        tauri::async_runtime::spawn(async move {
            let started = engine.user_cache_clock_for(provider.id());
            let result = tokio::select! {
                _ = sender.closed() => None,
                result = provider.fetch_user_profile(&app, target.user_id.as_deref(), &target.login) => Some(result),
            };
            if let Some(result) = result {
                if engine.active() {
                    if let Ok(Some(profile)) = &result {
                        engine.observe_user_profile_for(provider.id(), profile.clone(), started);
                    }
                    sender.send_replace(Some(result));
                }
            }
            let runtime = app.state::<UserCardRuntime>();
            let mut flights = runtime.flights.lock().unwrap();
            if flights.get(&key).is_some_and(|flight| flight.id == id) {
                flights.remove(&key);
            }
        });
        receiver
    }

    fn refresh(&self, app: AppHandle, label: String, engine: Arc<ChatEngine>) {
        let request = self.next();
        let (provider, target) = {
            let mut registry = self.registry.lock().unwrap();
            let Some(card) = registry.cards.get_mut(&label) else {
                return;
            };
            card.request = request;
            card.state.profile_status = ProfileStatus::Loading;
            card.state.error = None;
            (card.provider.clone(), card.target.clone())
        };
        self.publish(&app, &label);
        let mut receiver = self.lookup(app.clone(), provider.clone(), target, engine.clone());
        let owner = label.clone();
        let task = tauri::async_runtime::spawn(async move {
            let result = loop {
                if let Some(result) = receiver.borrow_and_update().clone() {
                    break result;
                }
                if receiver.changed().await.is_err() {
                    return;
                }
            };
            if !engine.active() {
                return;
            }
            let resolved_cached = match &result {
                Ok(Some(profile)) => {
                    engine.cached_user_for(provider.id(), Some(&profile.user_id), &profile.login)
                }
                _ => None,
            };
            let runtime = app.state::<UserCardRuntime>();
            let mut registry = runtime.registry.lock().unwrap();
            if !registry
                .cards
                .get(&label)
                .is_some_and(|card| card.request == request)
            {
                return;
            }
            let survivor = match &result {
                Ok(Some(profile)) => {
                    let login = resolved_cached
                        .as_ref()
                        .map_or(profile.login.as_str(), |cached| cached.login.as_str());
                    registry.resolve(&label, &profile.user_id, login)
                }
                _ => Some(label.clone()),
            };
            let Some(survivor) = survivor else {
                return;
            };
            let Some(card) = registry.cards.get_mut(&survivor) else {
                return;
            };
            if let Ok(Some(profile)) = &result {
                if let Some(cached) = &resolved_cached {
                    let channel_id = card.target.channel_id.clone();
                    apply_cached_user(&mut card.state, provider.as_ref(), cached, &channel_id);
                } else {
                    let login = profile.login.to_ascii_lowercase();
                    card.state.user_id = Some(profile.user_id.clone());
                    card.state.login = login.clone();
                    card.state.display_name = profile.display_name.clone();
                    card.state.profile_image_url = profile.profile_image_url.clone();
                    card.state.profile_url = provider.user_profile_url(&login);
                }
                card.state.channel_id = card.target.channel_id.clone();
                card.state.channel_login = card.target.channel_login.clone();
            }
            card.state.profile_status = match &result {
                Ok(Some(_)) => ProfileStatus::Ready,
                Ok(None) => ProfileStatus::Unavailable,
                Err(_) => ProfileStatus::Error,
            };
            card.state.error = result.err();
            drop(registry);
            runtime.publish(&app, &survivor);
            if survivor != label {
                if let Some(window) = app.get_webview_window(&survivor) {
                    let _ = window.set_focus();
                }
                if let Some(window) = app.get_webview_window(&label) {
                    let _ = window.close();
                }
            }
        });
        self.track(&owner, task);
    }
}

fn apply_cached_user(
    state: &mut UserCardState,
    provider: &dyn ChatProvider,
    cached: &UserState,
    channel_id: &str,
) -> bool {
    let old = state.clone();
    state.user_id = Some(cached.user_id.clone());
    state.login = cached.login.clone();
    state.display_name = cached.display_name.clone();
    state.color = cached.color.clone();
    state.profile_image_url = cached.profile_image_url.clone();
    state.profile_url = cached
        .profile_url
        .clone()
        .or_else(|| provider.user_profile_url(&cached.login));
    state.badges = cached.badges.get(channel_id).cloned();
    old != *state
}

fn window_theme(theme: AppearanceTheme) -> Option<tauri::Theme> {
    match theme {
        AppearanceTheme::Dark => Some(tauri::Theme::Dark),
        AppearanceTheme::Light => Some(tauri::Theme::Light),
        AppearanceTheme::System => None,
    }
}

fn build_card_window(
    app: &AppHandle,
    label: &str,
    title: &str,
    chrome: UserCardChrome,
    theme: Option<tauri::Theme>,
) -> tauri::Result<WebviewWindow> {
    let builder = WebviewWindowBuilder::new(app, label, WebviewUrl::App("user-card".into()))
        .title(title)
        .inner_size(360.0, 240.0)
        .min_inner_size(320.0, MIN_CARD_HEIGHT)
        .prevent_overflow()
        .resizable(true)
        .theme(theme)
        .focused(false)
        .visible(false)
        .background_color(crate::window_chrome::BACKGROUND_COLOR);
    let builder = if chrome == UserCardChrome::Native {
        crate::window_chrome::configure(builder.decorations(true))
    } else {
        crate::window_chrome::configure_compact(builder)
    };
    builder.build()
}

fn wire_card_window(app: &AppHandle, card: &WebviewWindow, chrome: UserCardChrome) {
    if chrome == UserCardChrome::Native {
        crate::window_chrome::apply(card);
    } else {
        crate::window_chrome::apply_compact(card);
    }
    let event_app = app.clone();
    let event_label = card.label().to_owned();
    card.on_window_event(move |event| {
        let runtime = event_app.state::<UserCardRuntime>();
        match event {
            WindowEvent::Focused(focused) => {
                let native_active = !focused
                    && event_app
                        .get_webview_window(&event_label)
                        .is_some_and(|card| native_foreground(&card));
                let policy = app_settings(event_app.state::<StateSyncer>().inner())
                    .chat
                    .user_card_close_on_unfocus;
                let close = runtime.registry.lock().unwrap().focus(
                    &event_label,
                    *focused,
                    native_active,
                    policy,
                );
                if close {
                    runtime.registry.lock().unwrap().cards.remove(&event_label);
                    if let Some(card) = event_app.get_webview_window(&event_label) {
                        let _ = card.close();
                    }
                }
            }
            WindowEvent::Resized(size) => {
                runtime
                    .registry
                    .lock()
                    .unwrap()
                    .resized(&event_label, (size.width, size.height));
            }
            WindowEvent::CloseRequested { .. } | WindowEvent::Destroyed => {
                {
                    let mut registry = runtime.registry.lock().unwrap();
                    registry.cards.remove(&event_label);
                    registry.clear_standby_label(&event_label);
                }
                event_app
                    .state::<NetworkRuntime>()
                    .release_owner(&event_label);
                if let Ok(engine) = event_app.state::<ChatRuntime>().current() {
                    engine.close_owner(&event_label);
                }
            }
            _ => {}
        }
    });
}

fn user_card_title(display_name: &str, login: &str, channel_login: &str) -> String {
    let name = if display_name.is_empty() {
        login
    } else {
        display_name
    };
    format!("{name} #{channel_login}")
}

fn fit_position(x: f64, y: f64, width: f64, height: f64, area: (f64, f64, f64, f64)) -> (i32, i32) {
    let (left, top, right, bottom) = area;
    (
        x.clamp(left, (right - width).max(left)).round() as i32,
        y.clamp(top, (bottom - height).max(top)).round() as i32,
    )
}

fn fit_height(content_height: f64, available_height: Option<f64>) -> Result<f64, String> {
    if !content_height.is_finite() || content_height <= 0.0 {
        return Err("The user card content height is invalid.".into());
    }
    let maximum = available_height.unwrap_or(f64::MAX).max(MIN_CARD_HEIGHT);
    Ok(content_height.ceil().clamp(MIN_CARD_HEIGHT, maximum))
}

fn fit_auto_height(content_height: f64, available_height: Option<f64>) -> Result<f64, String> {
    let maximum = available_height
        .map(|available| available.min(DEFAULT_MAX_AUTO_HEIGHT))
        .unwrap_or(DEFAULT_MAX_AUTO_HEIGHT);
    fit_height(content_height, Some(maximum))
}

fn is_expected_size(actual: (u32, u32), expected: (u32, u32)) -> bool {
    actual.0.abs_diff(expected.0) <= 2 && actual.1.abs_diff(expected.1) <= 2
}

fn available_card_height(
    window: &WebviewWindow,
) -> Result<(f64, tauri::PhysicalSize<u32>, Option<f64>), String> {
    let scale = window.scale_factor().map_err(|error| error.to_string())?;
    let inner = window.inner_size().map_err(|error| error.to_string())?;
    let frame_height = window
        .outer_size()
        .map_err(|error| error.to_string())?
        .height
        .saturating_sub(inner.height) as f64
        / scale;
    let available = window
        .current_monitor()
        .map_err(|error| error.to_string())?
        .map(|monitor| monitor.work_area().size.height as f64 / scale - frame_height);
    Ok((scale, inner, available))
}

fn apply_programmatic_height(
    app: &AppHandle,
    window: &WebviewWindow,
    scale: f64,
    inner: tauri::PhysicalSize<u32>,
    height: f64,
) -> Result<(), String> {
    let logical_width = inner.width as f64 / scale;
    let expected = tauri::PhysicalSize::new(
        (logical_width * scale).round().max(1.0) as u32,
        (height * scale).round().max(1.0) as u32,
    );
    {
        let runtime = app.state::<UserCardRuntime>();
        let mut registry = runtime.registry.lock().unwrap();
        if let Some(card) = registry.cards.get_mut(window.label()) {
            card.expected_inner_size = Some(expected);
        }
    }
    window
        .set_size(tauri::LogicalSize::new(logical_width, height))
        .map_err(|error| error.to_string())?;
    let actual = window.inner_size().ok().unwrap_or(expected);
    let runtime = app.state::<UserCardRuntime>();
    let mut registry = runtime.registry.lock().unwrap();
    if let Some(card) = registry.cards.get_mut(window.label()) {
        card.expected_inner_size = Some(actual);
    }
    Ok(())
}

fn fit_card(app: &AppHandle, window: &WebviewWindow, content_height: f64) -> Result<bool, String> {
    let (scale, inner, available) = available_card_height(window)?;
    let max_auto = available
        .unwrap_or(DEFAULT_MAX_AUTO_HEIGHT)
        .clamp(MIN_CARD_HEIGHT, DEFAULT_MAX_AUTO_HEIGHT);
    let height = fit_auto_height(content_height, available)?;
    apply_programmatic_height(app, window, scale, inner, height)?;
    Ok(height < max_auto - 0.5)
}

fn keep_card_in_work_area(window: &WebviewWindow) {
    let Ok(Some(monitor)) = window.current_monitor() else {
        return;
    };
    let (Ok(origin), Ok(size)) = (window.outer_position(), window.outer_size()) else {
        return;
    };
    let area = monitor.work_area();
    let bounds = (
        area.position.x as f64,
        area.position.y as f64,
        area.position.x as f64 + area.size.width as f64,
        area.position.y as f64 + area.size.height as f64,
    );
    let (x, y) = fit_position(
        origin.x as f64,
        origin.y as f64,
        size.width as f64,
        size.height as f64,
        bounds,
    );
    if x != origin.x || y != origin.y {
        let _ = window.set_position(tauri::PhysicalPosition::new(x, y));
    }
}

#[cfg(target_os = "windows")]
fn native_foreground(window: &WebviewWindow) -> bool {
    window.hwnd().is_ok_and(|handle| unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow().0 == handle.0
    })
}

#[cfg(not(target_os = "windows"))]
fn native_foreground(_window: &WebviewWindow) -> bool {
    false
}

fn place_card(
    window: &WebviewWindow,
    parent: &WebviewWindow,
    anchor: &CardAnchor,
    mode: UserCardPlacement,
) -> tauri::Result<()> {
    if mode == UserCardPlacement::Os
        || cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some()
    {
        return Ok(());
    }
    let origin = parent.inner_position()?;
    let scale = parent.scale_factor()?;
    let anchor_x = origin.x as f64 + anchor.x * scale;
    let anchor_y = origin.y as f64 + (anchor.y + anchor.height) * scale;
    let monitor = parent
        .monitor_from_point(anchor_x, anchor_y)?
        .or(parent.current_monitor()?);
    let Some(monitor) = monitor else {
        return Ok(());
    };
    let size = window.outer_size()?;
    let area = monitor.work_area();
    let bounds = (
        area.position.x as f64,
        area.position.y as f64,
        area.position.x as f64 + area.size.width as f64,
        area.position.y as f64 + area.size.height as f64,
    );
    let (x, y) = if mode == UserCardPlacement::Centered {
        let parent_size = parent.outer_size()?;
        let parent_origin = parent.outer_position()?;
        (
            parent_origin.x as f64 + (parent_size.width as f64 - size.width as f64) / 2.0,
            parent_origin.y as f64 + (parent_size.height as f64 - size.height as f64) / 2.0,
        )
    } else {
        let right = anchor_x + anchor.width * scale + 8.0 * scale;
        (
            if right + size.width as f64 <= bounds.2 {
                right
            } else {
                anchor_x - size.width as f64 - 8.0 * scale
            },
            anchor_y + 8.0 * scale,
        )
    };
    let (x, y) = fit_position(x, y, size.width as f64, size.height as f64, bounds);
    window.set_position(tauri::PhysicalPosition::new(x, y))
}

#[tauri::command]
pub async fn open_user_card(
    app: AppHandle,
    window: WebviewWindow,
    mut target: UserCardTarget,
) -> Result<(), String> {
    target.login = target.login.trim().to_ascii_lowercase();
    target.channel_login = target.channel_login.trim().to_ascii_lowercase();
    target.user_id = target.user_id.filter(|id| !id.is_empty());
    let (engine, provider) = app.state::<ChatRuntime>().provider(&target.provider)?;
    if !provider.valid_user_login(&target.login)
        || !provider.valid_user_login(&target.channel_login)
        || target.channel_id.is_empty()
        || [
            target.anchor.x,
            target.anchor.y,
            target.anchor.width,
            target.anchor.height,
        ]
        .iter()
        .any(|n| !n.is_finite())
    {
        return Err("This user reference is incomplete.".into());
    }
    let runtime = app.state::<UserCardRuntime>();
    let cached = engine.cached_user_for(provider.id(), target.user_id.as_deref(), &target.login);
    if let Some(cached) = &cached {
        target.user_id = Some(cached.user_id.clone());
        target.login = cached.login.clone();
        target.display_name = cached.display_name.clone();
    }
    let app_preferences = app_settings(app.state::<StateSyncer>().inner());
    let theme = window_theme(app_preferences.appearance.theme);
    let settings = app_preferences.chat;
    let activation = runtime.next();
    let display_name = if target.display_name.is_empty() {
        target.login.clone()
    } else {
        target.display_name.clone()
    };
    let cached_color = cached.as_ref().and_then(|user| user.color.clone());
    let cached_avatar = cached
        .as_ref()
        .and_then(|user| user.profile_image_url.clone());
    let cached_profile_url = cached
        .as_ref()
        .and_then(|user| user.profile_url.clone())
        .or_else(|| provider.user_profile_url(&target.login));
    let cached_badges = cached
        .as_ref()
        .and_then(|user| user.badges.get(&target.channel_id).cloned());

    enum OpenAction {
        Existing(String),
        Claimed {
            label: String,
            card: Box<WebviewWindow>,
        },
        BuildFresh {
            label: String,
            stale_standby: Option<String>,
        },
    }

    let action = {
        let mut registry = runtime.registry.lock().unwrap();
        if let Some(existing) = registry.find(provider.id(), &target) {
            let card = registry.cards.get_mut(&existing).unwrap();
            card.target = target.clone();
            card.activation = activation;
            card.state.user_id = target.user_id.clone();
            card.state.login = target.login.clone();
            card.state.display_name = display_name;
            if cached.is_some() {
                card.state.color = cached_color;
                card.state.profile_image_url = cached_avatar;
            }
            card.state.profile_url = cached_profile_url;
            card.state.badges = cached_badges;
            card.state.channel_id = target.channel_id.clone();
            card.state.channel_login = target.channel_login.clone();
            OpenAction::Existing(existing)
        } else {
            let (claimed_window, stale_standby) =
                match registry.claim_standby(settings.user_card_chrome) {
                    StandbyClaim::Ready(standby_label) => (
                        app.get_webview_window(&standby_label)
                            .map(|window| (standby_label, window)),
                        None,
                    ),
                    StandbyClaim::Mismatch(stale) => (None, Some(stale)),
                    StandbyClaim::None => (None, None),
                };
            let (label, claimed_card) = match claimed_window {
                Some((standby_label, standby_window)) => (standby_label, Some(standby_window)),
                None => (format!("user-card-{activation}"), None),
            };
            let native_ready = claimed_card.is_some();
            let (ready_signal, _) = watch::channel(native_ready);
            registry.cards.insert(
                label.clone(),
                Card {
                    provider: provider.clone(),
                    state: UserCardState {
                        provider: provider.id().as_str().into(),
                        user_id: target.user_id.clone(),
                        login: target.login.clone(),
                        display_name,
                        color: cached_color,
                        profile_image_url: cached_avatar,
                        profile_url: cached_profile_url,
                        badges: cached_badges,
                        channel_id: target.channel_id.clone(),
                        channel_login: target.channel_login.clone(),
                        profile_status: ProfileStatus::Loading,
                        error: None,
                        pinned: false,
                        chrome: settings.user_card_chrome,
                        native_frame: settings.user_card_chrome == UserCardChrome::Native
                            || cfg!(target_os = "macos"),
                        revision: 0,
                    },
                    target: target.clone(),
                    activation,
                    armed: false,
                    native_ready,
                    ready_signal,
                    shown: false,
                    manual_resized: false,
                    expected_inner_size: None,
                    initial_placement: Some(InitialPlacement {
                        parent: window.label().into(),
                        anchor: target.anchor.clone(),
                        mode: settings.user_card_placement,
                    }),
                    request: 0,
                    tasks: Vec::new(),
                },
            );
            match claimed_card {
                Some(card) => OpenAction::Claimed {
                    label,
                    card: Box::new(card),
                },
                None => OpenAction::BuildFresh {
                    label,
                    stale_standby,
                },
            }
        }
    };

    match action {
        OpenAction::Existing(existing) => {
            runtime.publish(&app, &existing);
            if let Some(card) = app.get_webview_window(&existing) {
                card.set_focus().map_err(|error| error.to_string())?;
            }
            Ok(())
        }
        OpenAction::Claimed { label, card } => {
            let title = user_card_title(&target.display_name, &target.login, &target.channel_login);
            let _ = card.set_title(&title);
            let _ = card.set_theme(theme);
            if let Err(error) =
                place_card(&card, &window, &target.anchor, settings.user_card_placement)
            {
                tracing::debug!(%error, "using desktop placement for user card");
            }
            runtime.watch_cache(app.clone(), label.clone(), engine.clone());
            runtime.refresh(app.clone(), label, engine);
            runtime.schedule_standby(app.clone(), STANDBY_REPLACE_DELAY);
            Ok(())
        }
        OpenAction::BuildFresh {
            label,
            stale_standby,
        } => {
            if let Some(stale) = stale_standby {
                if let Some(stale_window) = app.get_webview_window(&stale) {
                    let _ = stale_window.close();
                }
            }
            let title = user_card_title(&target.display_name, &target.login, &target.channel_login);
            let built = build_card_window(&app, &label, &title, settings.user_card_chrome, theme);
            let card = match built {
                Ok(card)
                    if engine.active()
                        && runtime.registry.lock().unwrap().cards.contains_key(&label) =>
                {
                    card
                }
                Ok(card) => {
                    let _ = card.close();
                    return Err("The chat session ended.".into());
                }
                Err(error) => {
                    runtime.registry.lock().unwrap().cards.remove(&label);
                    return Err(error.to_string());
                }
            };
            wire_card_window(&app, &card, settings.user_card_chrome);
            if let Err(error) =
                place_card(&card, &window, &target.anchor, settings.user_card_placement)
            {
                tracing::debug!(%error, "using desktop placement for user card");
            }
            if let Some(entry) = runtime.registry.lock().unwrap().cards.get_mut(&label) {
                entry.native_ready = true;
                entry.ready_signal.send_replace(true);
            }
            runtime.watch_cache(app.clone(), label.clone(), engine.clone());
            runtime.refresh(app.clone(), label, engine);
            runtime.schedule_standby(app.clone(), STANDBY_REPLACE_DELAY);
            Ok(())
        }
    }
}

#[tauri::command]
pub fn get_user_card_state(
    app: AppHandle,
    window: WebviewWindow,
) -> Result<Option<UserCardState>, String> {
    let runtime = app.state::<UserCardRuntime>();
    let registry = runtime.registry.lock().unwrap();
    if let Some(card) = registry.cards.get(window.label()) {
        return Ok(Some(card.state.clone()));
    }
    if registry.is_standby(window.label()) {
        return Ok(None);
    }
    Err("This user card has closed.".into())
}

#[tauri::command]
pub async fn ready_user_card(
    app: AppHandle,
    window: WebviewWindow,
    content_height: f64,
) -> Result<bool, String> {
    fit_height(content_height, None)?;
    let placement = loop {
        let mut ready_rx = {
            let runtime = app.state::<UserCardRuntime>();
            let mut registry = runtime.registry.lock().unwrap();
            let card = registry
                .cards
                .get_mut(window.label())
                .ok_or("This user card has closed.")?;
            if card.native_ready {
                break card.initial_placement.take();
            }
            card.ready_signal.subscribe()
        };
        if ready_rx.wait_for(|ready| *ready).await.is_err() {
            return Err("This user card has closed.".into());
        }
    };
    let mut can_auto_grow = false;
    if let Some(placement) = placement {
        can_auto_grow = fit_card(&app, &window, content_height)?;
        if let Some(parent) = app.get_webview_window(&placement.parent) {
            if let Err(error) = place_card(&window, &parent, &placement.anchor, placement.mode) {
                tracing::debug!(%error, "using desktop placement for user card");
            }
        }
    }
    window.show().map_err(|error| error.to_string())?;
    let actual = window.inner_size().ok();
    {
        let runtime = app.state::<UserCardRuntime>();
        let mut registry = runtime.registry.lock().unwrap();
        if let Some(card) = registry.cards.get_mut(window.label()) {
            card.shown = true;
            if actual.is_some() {
                card.expected_inner_size = actual;
            }
            if card.manual_resized {
                can_auto_grow = false;
            }
        }
    }
    window.set_focus().map_err(|error| error.to_string())?;
    Ok(can_auto_grow)
}

#[tauri::command]
pub async fn resize_user_card(
    app: AppHandle,
    window: WebviewWindow,
    content_height: f64,
) -> Result<bool, String> {
    fit_auto_height(content_height, None)?;
    {
        let runtime = app.state::<UserCardRuntime>();
        let registry = runtime.registry.lock().unwrap();
        let card = registry
            .cards
            .get(window.label())
            .ok_or("This user card has closed.")?;
        if !card.shown || card.manual_resized {
            return Ok(false);
        }
    }
    let (scale, inner, available) = available_card_height(&window)?;
    let max_auto = available
        .unwrap_or(DEFAULT_MAX_AUTO_HEIGHT)
        .clamp(MIN_CARD_HEIGHT, DEFAULT_MAX_AUTO_HEIGHT);
    let target_height = fit_auto_height(content_height, available)?;
    let current_height = inner.height as f64 / scale;
    if target_height <= current_height + 0.5 {
        return Ok(current_height < max_auto - 0.5);
    }
    apply_programmatic_height(&app, &window, scale, inner, target_height)?;
    keep_card_in_work_area(&window);
    Ok(target_height < max_auto - 0.5)
}

#[tauri::command]
pub fn set_user_card_pinned(
    app: AppHandle,
    window: WebviewWindow,
    pinned: bool,
) -> Result<(), String> {
    let runtime = app.state::<UserCardRuntime>();
    {
        let mut registry = runtime.registry.lock().unwrap();
        let card = registry
            .cards
            .get_mut(window.label())
            .ok_or("This user card has closed.")?;
        card.state.pinned = pinned;
    }
    runtime.publish(&app, window.label());
    Ok(())
}

#[tauri::command]
pub async fn refresh_user_card(app: AppHandle, window: WebviewWindow) -> Result<(), String> {
    get_user_card_state(app.clone(), window.clone())?
        .ok_or_else(|| "This user card has closed.".to_string())?;
    let engine = app.state::<ChatRuntime>().current()?;
    app.state::<UserCardRuntime>()
        .refresh(app.clone(), window.label().into(), engine);
    Ok(())
}

#[cfg(test)]
mod tests;
