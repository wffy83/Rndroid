// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Keyguard's own Slice rows, observers and original attach-time initialization.

use crate::{
    keyguard_update_monitor::{ClockCallback, ClockEvents},
    next_alarm_controller::{self, NextAlarmController},
    settings::{user_tracker::UserTracker, user_tracker_impl::UserTrackerImpl},
    status_bar_state_controller::{StateListener, StatusBarStateController, SHADE},
    concurrency::executor_impl::{ExecutionToken, ExecutorImpl, Runnable},
};
use native_alarm_listener_sdk::OnAlarmListener;
use native_application_client::InwardApplicationContext;
use native_context_sdk::{
    AlarmManager, BroadcastDelivery, BroadcastPendingResult, ContentResolver, Context, Error,
    IntentFilter, NativeBroadcastReceiver, NativeBroadcastReceiverObject, PowerWakeLock,
    ReceiverCallbackError, ReceiverRegistrationSpec,
};
use native_handler_runtime::{CallbackFailure, Handler};
use native_icon_sdk::Icon;
use native_icu_simple_date_format_client::SimpleDateFormat;
use native_intent_sdk::Intent;
use native_locale_client::LocaleValue;
use native_pending_intent_sdk::PendingIntent;
use native_throwable_sdk::null_pointer_failure;
use native_uri_client::Uri;
use parking_lot::ReentrantMutex;
use std::{
    cell::RefCell,
    sync::{Arc, Weak},
};

const CLASS: &str = "com.android.systemui.keyguard.KeyguardSliceProvider";
const BASE_URI: &str = "content://com.android.systemui.keyguard";
const DATE_CHANGED: &str = "android.intent.action.DATE_CHANGED";
const LOCALE_CHANGED: &str = "android.intent.action.LOCALE_CHANGED";
const ALARM_WINDOW_MS: i64 = 12 * 60 * 60 * 1000;
const MEDIA_DELAY_MS: i64 = 2000;
const MEDIA_WAKE_LOCK_TIMEOUT_MS: i64 = 20_000;
const RTC: i32 = 1;
const FLAG_IMMUTABLE: u32 = 1 << 26;

mod ids { include!(concat!(env!("OUT_DIR"), "/systemui_keyguard_slice_resource_ids.rs")); }

/// Original NotificationMediaManager listener inputs.
#[derive(Clone)]
pub(crate) struct MediaState {
    pub metadata: Option<MediaMetadata>,
    pub visible: bool,
}

#[derive(Clone)]
pub(crate) struct MediaMetadata {
    pub title: Option<Vec<u16>>,
    pub artist: Option<Vec<u16>>,
}

pub(crate) trait MediaCallback: Send + Sync {
    fn on_primary_metadata_or_state_changed(&self, media: MediaState) -> Result<(), CallbackFailure>;
}

pub(crate) trait MediaManager: Send + Sync {
    fn add_callback(&self, callback: Arc<dyn MediaCallback>) -> Result<(), CallbackFailure>;
    fn remove_callback(&self, callback: &Arc<dyn MediaCallback>);
    fn media_icon(&self) -> Result<Option<Icon>, CallbackFailure>;
}

pub(crate) trait ZenCallback: Send + Sync {
    fn on_zen_or_config_changed(&self) -> Result<(), CallbackFailure>;
}

pub(crate) trait ZenMode: Send + Sync {
    fn get_zen(&self) -> i32;
    fn add_callback(&self, callback: Arc<dyn ZenCallback>);
    fn remove_callback(&self, callback: &Arc<dyn ZenCallback>);
}

/// Original KeyguardBypassController state used by the Slice's awake-media decision.
pub(crate) trait BypassController: Send + Sync {
    fn bypass_enabled(&self) -> bool;
}

pub(crate) struct Dependencies {
    pub clocks: Arc<ClockEvents>,
    pub alarms: AlarmManager,
    pub next_alarm: Arc<NextAlarmController>,
    pub media: Arc<dyn MediaManager>,
    pub status: Arc<StatusBarStateController>,
    pub zen: Arc<dyn ZenMode>,
    pub bypass: Arc<dyn BypassController>,
    pub doze: Arc<crate::doze_parameters::DozeParameters>,
    pub users: Arc<UserTrackerImpl>,
    pub resolver: ContentResolver,
}

struct Uris {
    main: Uri,
    date: Uri,
    alarm: Uri,
    dnd: Uri,
    media: Uri,
    header: Uri,
    action: Uri,
}

impl Uris {
    fn new() -> Result<Self, CallbackFailure> {
        Ok(Self {
            main: uri("main")?, header: uri("header")?, date: uri("date")?,
            alarm: uri("alarm")?, dnd: uri("dnd")?, media: uri("media")?, action: uri("action")?,
        })
    }
}

fn uri(path: &str) -> Result<Uri, CallbackFailure> {
    let value: Vec<_> = format!("{BASE_URI}/{path}").encode_utf16().collect();
    Uri::parse(Some(&value))
}

/// The attached original class instance. The provider receipt owns the
/// instance. This class field is an inward edge so Provider retirement can
/// release the live Context and every registration.
#[derive(Default)]
pub(crate) struct AttachedInstance(ReentrantMutex<RefCell<Weak<KeyguardSliceProvider>>>);

impl AttachedInstance {
    pub(crate) fn get(&self) -> Option<Arc<KeyguardSliceProvider>> {
        self.0.lock().borrow().upgrade()
    }
}

struct Fields {
    date_pattern: Vec<u16>,
    date_format: Option<SimpleDateFormat>,
    last_date: Option<Vec<u16>>,
    primary_action: Option<PendingIntent>,
    next_alarm_trigger: Option<i64>,
    next_alarm: Vec<u16>,
    media_title: Option<Vec<u16>>,
    media_artist: Option<Vec<u16>>,
    media_visible: bool,
    dozing: bool,
    status: i32,
    pending_media: Option<Weak<ExecutionToken>>,
    media_wake_lock_acquired: bool,
    date_receiver: Option<NativeBroadcastReceiverObject>,
    clocks_registered: bool,
    media_registered: bool,
    status_registered: bool,
    alarm_registered: bool,
    zen_registered: bool,
}

pub(crate) struct KeyguardSliceProvider {
    context: InwardApplicationContext,
    deps: Dependencies,
    handler: Handler,
    media_handler: Arc<ExecutorImpl>,
    uris: Uris,
    fields: ReentrantMutex<RefCell<Fields>>,
    next_alarm_listener: OnAlarmListener,
    callback: Arc<ProviderCallback>,
    wake_lock: PowerWakeLock,
}

struct ProviderCallback(Weak<KeyguardSliceProvider>);

/// Original ListBuilder input rows. The local default-URI consumer reads the
/// same titles, assets and action as the platform Slice conversion.
pub(crate) struct Rows {
    pub uri: Uri,
    pub header: Option<Row>,
    pub entries: Vec<Row>,
    pub action: ActionRow,
}

pub(crate) struct Row {
    pub uri: Uri,
    pub title: Option<Vec<u16>>,
    pub description: Option<Vec<u16>>,
    pub end_icon: Option<Icon>,
}

pub(crate) struct ActionRow {
    pub uri: Uri,
    pub title: Option<Vec<u16>>,
    pub icon: Icon,
    pub intent: Option<PendingIntent>,
}

impl KeyguardSliceProvider {
    /// Real KeyguardSliceProvider.onBindSlice, using the platform wrapper's
    /// supported specs and the same synchronized data used by the local view.
    pub(crate) fn on_bind_slice(&self, specs: &native_bundle_object_client::ParcelableList)
        -> Result<native_bundle_object_client::Parcelable, CallbackFailure> {
        let _guard = self.fields.lock();
        self.rows()?.build_slice(specs, native_system_time_client::current_time_millis)
    }

    /// Constructs the same original subclass after its attach-time injection.
    pub(crate) fn create(
        context: InwardApplicationContext, deps: Dependencies, attached: &AttachedInstance,
        handler: Handler, media_handler: Handler,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let source = context.rooted()?;
        let app = Context::from_borrowed(source.as_abi());
        let power = app.power_manager().map_err(Error::into_callback_failure)?
            .ok_or_else(null_pointer_failure)?;
        let wake_lock = power.new_wake_lock(1, "media").map_err(Error::into_callback_failure)?;
        let uris = Uris::new()?;
        let media_handler = ExecutorImpl::from_handler(media_handler, context.source_binding().clone());
        let provider = Arc::new_cyclic(|owner: &Weak<Self>| {
            let listener_owner = owner.clone();
            Self {
                context,
                deps,
                handler,
                media_handler,
                uris,
                wake_lock,
                callback: Arc::new(ProviderCallback(owner.clone())),
                next_alarm_listener: OnAlarmListener::new(move || {
                    if let Some(provider) = listener_owner.upgrade() {
                        provider.update_next_alarm()?;
                    }
                    Ok(())
                }),
                fields: ReentrantMutex::new(RefCell::new(Fields {
                    date_pattern: Vec::new(),
                    date_format: None,
                    last_date: None,
                    primary_action: None,
                    next_alarm_trigger: None,
                    next_alarm: Vec::new(),
                    media_title: None,
                    media_artist: None,
                    media_visible: false,
                    dozing: false,
                    status: SHADE,
                    pending_media: None,
                    media_wake_lock_acquired: false,
                    date_receiver: None,
                    clocks_registered: false,
                    media_registered: false,
                    status_registered: false,
                    alarm_registered: false,
                    zen_registered: false,
                })),
            }
        });
        let instance = attached.0.lock();
        let previous = instance.borrow().upgrade();
        if let Some(previous) = previous {
            previous.destroy()?;
            *instance.borrow_mut() = Weak::new();
        }
        let result = provider.initialize(&app, &instance);
        if let Err(original) = result {
            *instance.borrow_mut() = Weak::new();
            if let Err(cleanup) = provider.destroy() {
                native_log_output::warning_record(native_log_output::MAIN, "KgdSliceProvider",
                    &format!("Failed to retire partial Slice registration: {cleanup}"));
            }
            return Err(original);
        }
        Ok(provider)
    }

    fn initialize(
        self: &Arc<Self>, context: &Context, attached: &RefCell<Weak<Self>>,
    ) -> Result<(), CallbackFailure> {
        let resources = resources(context)?;
        let pattern = resources.string(ids::SYSTEM_UI_AOD_DATE_PATTERN)
            .map_err(|error| error.into_callback_failure())?;
        let class: Vec<_> = CLASS.encode_utf16().collect();
        let intent = Intent::new_context_class(Some(&class), || {
            Ok(Some(context.package_name().encode_utf16().collect()))
        })?;
        let action = unsafe { PendingIntent::get_activity(context.as_abi(), 0, Some(&intent), FLAG_IMMUTABLE) }?;
        {
            let lock = self.fields.lock();
            let mut state = lock.borrow_mut();
            state.date_pattern = pattern.encode_utf16().collect();
            state.primary_action = action;
            state.media_registered = true;
        }
        self.deps.media.add_callback(self.callback.clone())?;
        self.deps.status.add_callback(self.callback.clone(), 0);
        self.fields.lock().borrow_mut().status_registered = true;
        self.fields.lock().borrow_mut().alarm_registered = true;
        self.deps.next_alarm.add_callback(self.callback.clone())?;
        self.deps.zen.add_callback(self.callback.clone());
        self.fields.lock().borrow_mut().zen_registered = true;
        *attached.borrow_mut() = Arc::downgrade(self);
        self.register_clock_update(context)?;
        self.update_date()
    }

    fn register_clock_update(&self, context: &Context) -> Result<(), CallbackFailure> {
        let mut filter = IntentFilter::default();
        filter.add_action(DATE_CHANGED);
        filter.add_action(LOCALE_CHANGED);
        let receiver = NativeBroadcastReceiverObject::new(
            "com.android.systemui.keyguard.KeyguardSliceProvider$1", Box::new(DateReceiver(self.callback.0.clone())));
        receiver.bind_source_binding(self.context.source_binding())?;
        context.register_receiver_ignoring_sticky(&receiver, ReceiverRegistrationSpec {
            filter, required_permission: None, flags: 0,
        }, None, false).map_err(Error::into_callback_failure)?;
        let fields = self.fields.lock();
        fields.borrow_mut().date_receiver = Some(receiver);
        fields.borrow_mut().clocks_registered = true;
        let callback: Arc<dyn ClockCallback> = self.callback.clone();
        self.deps.clocks.register_callback(&callback)
    }

    pub(crate) fn destroy(&self) -> Result<(), CallbackFailure> {
        let fields = self.fields.lock();
        let (alarm, zen, status, media, receiver, clock, pending) = {
            let mut fields = fields.borrow_mut();
            (
                std::mem::take(&mut fields.alarm_registered),
                std::mem::take(&mut fields.zen_registered),
                std::mem::take(&mut fields.status_registered),
                std::mem::take(&mut fields.media_registered),
                fields.date_receiver.take(),
                std::mem::take(&mut fields.clocks_registered),
                fields.pending_media.take().and_then(|token| token.upgrade()),
            )
        };
        if alarm { self.deps.next_alarm.remove_callback(&(self.callback.clone() as Arc<dyn next_alarm_controller::Callback>)); }
        if zen { self.deps.zen.remove_callback(&(self.callback.clone() as Arc<dyn ZenCallback>)); }
        if status { self.deps.status.remove_callback(&(self.callback.clone() as Arc<dyn StateListener>)); }
        if media { self.deps.media.remove_callback(&(self.callback.clone() as Arc<dyn MediaCallback>)); }
        let pending = pending.map_or(Ok(()), |token| token.run());
        let released = self.set_media_wake_lock(false);
        let canceled = self.deps.alarms.cancel_listener(&self.next_alarm_listener)
            .map_err(Error::into_callback_failure);
        if clock { self.deps.clocks.remove_callback(&(self.callback.clone() as Arc<dyn ClockCallback>)); }
        let unregistered = if let Some(receiver) = receiver {
            let source = self.context.rooted()?;
            Context::from_borrowed(source.as_abi()).unregister_receiver(&receiver)
                .map_err(Error::into_callback_failure)
        } else { Ok(()) };
        pending.and(released).and(canceled).and(unregistered)
    }

    fn notify_change(&self) -> Result<(), CallbackFailure> {
        self.deps.resolver.resolver_client().notify_change(&self.uris.main, true)
    }

    fn update_date(&self) -> Result<(), CallbackFailure> {
        let guard = self.fields.lock();
        let pattern = guard.borrow().date_format.is_none().then(|| guard.borrow().date_pattern.clone());
        if let Some(pattern) = pattern {
            let locale = LocaleValue::default_value().map_err(CallbackFailure::new)?;
            let format = SimpleDateFormat::for_skeleton(&pattern, &locale)?;
            format.capitalize_sentence()?;
            guard.borrow_mut().date_format = Some(format);
        }
        let next = guard.borrow().date_format.as_ref().ok_or_else(null_pointer_failure)?
            .format(native_system_time_client::current_time_millis())?;
        if guard.borrow().last_date.as_ref() != Some(&next) {
            guard.borrow_mut().last_date = Some(next);
            self.notify_change()?;
        }
        Ok(())
    }

    fn invalidate_date_format(&self) {
        self.fields.lock().borrow_mut().date_format = None;
    }

    fn on_next_alarm_changed(&self, trigger: Option<i64>) -> Result<(), CallbackFailure> {
        let fields = self.fields.lock();
        fields.borrow_mut().next_alarm_trigger = trigger;
        self.deps.alarms.cancel_listener(&self.next_alarm_listener).map_err(Error::into_callback_failure)?;
        if let Some(visibility_start) = trigger.map(|time| time.wrapping_sub(ALARM_WINDOW_MS))
            .filter(|time| *time > 0) {
            self.deps.alarms.set_listener_exact(RTC, visibility_start, Some("lock_screen_next_alarm"),
                &self.next_alarm_listener, Some(&self.handler)).map_err(Error::into_callback_failure)?;
        }
        self.update_next_alarm()
    }

    fn update_next_alarm(&self) -> Result<(), CallbackFailure> {
        let fields = self.fields.lock();
        let now = native_system_time_client::current_time_millis();
        let trigger = fields.borrow().next_alarm_trigger;
        let next_alarm = if let Some(trigger) = trigger.filter(|value| *value <= now.wrapping_add(ALARM_WINDOW_MS)) {
            let source = self.context.rooted()?;
            let context = Context::from_borrowed(source.as_abi());
            let user = self.deps.users.user_id()?;
            let preference = native_settings_app_sdk::system_string_for_user(
                &self.deps.resolver.resolver_client(), "time_12_24", user)?;
            let hour24 = match preference.as_deref() {
                Some(preference) => preference == "24",
                None => {
                    let locale = resources(&context)?.configuration()?.locale().ok_or_else(null_pointer_failure)?;
                    crate::status_bar_clock::is_24_hour_format(&locale, None)?
                }
            };
            let pattern: Vec<_> = (if hour24 { "HH:mm" } else { "h:mm" }).encode_utf16().collect();
            native_simple_date_format_client::SimpleDateFormat::new(Some(&pattern))?.format(trigger)?
        } else { Vec::new() };
        fields.borrow_mut().next_alarm = next_alarm;
        self.notify_change()
    }

    fn set_media_wake_lock(&self, acquire: bool) -> Result<(), CallbackFailure> {
        let fields = self.fields.lock();
        if fields.borrow().media_wake_lock_acquired == acquire { return Ok(()); }
        if acquire { self.wake_lock.acquire_with_timeout(MEDIA_WAKE_LOCK_TIMEOUT_MS).map_err(Error::into_callback_failure)?; }
        else { self.wake_lock.release_original().map_err(Error::into_callback_failure)?; }
        fields.borrow_mut().media_wake_lock_acquired = acquire;
        Ok(())
    }

    fn on_media(self: &Arc<Self>, next: MediaState) -> Result<(), CallbackFailure> {
        let guard = self.fields.lock();
        let pending = guard.borrow_mut().pending_media.take().and_then(|token| token.upgrade());
        if let Some(pending) = pending { pending.run()?; }
        let delay = {
            let state = guard.borrow();
            state.media_visible && !next.visible && state.status != SHADE
        };
        if !delay {
            self.set_media_wake_lock(false)?;
            return self.update_media(next);
        }
        self.set_media_wake_lock(true)?;
        let provider = self.clone();
        let token = self.media_handler.execute_delayed(Runnable::new(move || {
            provider.fields.lock().borrow_mut().pending_media = None;
            provider.update_media(next.clone())?;
            provider.set_media_wake_lock(false)
        }), MEDIA_DELAY_MS)?;
        guard.borrow_mut().pending_media = Some(Arc::downgrade(&token));
        Ok(())
    }

    fn update_media(&self, media: MediaState) -> Result<(), CallbackFailure> {
        let (title, artist) = match media.metadata {
            None => (None, None),
            Some(metadata) => {
                let title = match metadata.title.filter(|text| !text.is_empty()) {
                    Some(title) => title,
                    None => {
                        let source = self.context.rooted()?;
                        resources(&Context::from_borrowed(source.as_abi()))?
                            .string(ids::MUSIC_CONTROLS_NO_TITLE)
                            .map_err(|error| error.into_callback_failure())?.encode_utf16().collect()
                    }
                };
                (Some(title), metadata.artist)
            }
        };
        let guard = self.fields.lock();
        {
            let mut fields = guard.borrow_mut();
            if fields.media_visible == media.visible && fields.media_title == title && fields.media_artist == artist {
                return Ok(());
            }
            fields.media_title = title;
            fields.media_artist = artist;
            fields.media_visible = media.visible;
        }
        self.notify_change()
    }

    fn needs_media(&self, fields: &RefCell<Fields>) -> bool {
        let keep_when_awake = self.deps.bypass.bypass_enabled() && self.deps.doze.always_on();
        let fields = fields.borrow();
        fields.media_title.as_ref().is_some_and(|title| !title.is_empty()) &&
            fields.media_visible && (fields.dozing || keep_when_awake || fields.status == SHADE)
    }

    fn status_changed(&self, update: impl FnOnce(&mut Fields)) -> Result<(), CallbackFailure> {
        let fields = self.fields.lock();
        let before = self.needs_media(&fields);
        update(&mut fields.borrow_mut());
        if before != self.needs_media(&fields) { self.notify_change()?; }
        Ok(())
    }

    /// Original onBindSlice uses the provider's main URI for its children.
    pub(crate) fn rows(&self) -> Result<Rows, CallbackFailure> {
        let source = self.context.rooted()?;
        let context = Context::from_borrowed(source.as_abi());
        let fields = self.fields.lock();
        let mut entries = Vec::new();
        let visible = self.needs_media(&fields);
        let header = if visible {
            let (title, artist) = {
                let fields = fields.borrow();
                (fields.media_title.clone(), fields.media_artist.clone())
            };
            if let Some(artist) = artist.filter(|item| !item.is_empty()) {
                entries.push(Row { uri: self.uris.media.clone(), title: Some(artist),
                    description: None, end_icon: self.deps.media.media_icon()? });
            }
            Some(Row { uri: self.uris.header.clone(), title, description: None, end_icon: None })
        } else {
            entries.push(Row { uri: self.uris.date.clone(), title: fields.borrow().last_date.clone(),
                description: None, end_icon: None });
            None
        };
        let next_alarm = fields.borrow().next_alarm.clone();
        if !next_alarm.is_empty() {
            entries.push(Row { uri: self.uris.alarm.clone(), title: Some(next_alarm), description: None,
                end_icon: Some(Icon::create_resource(Some(context.as_abi()), ids::IC_ACCESS_ALARMS_BIG as i32)?) });
        }
        if self.deps.zen.get_zen() != 0 {
            let description = resources(&context)?.string(ids::ACCESSIBILITY_QUICK_SETTINGS_DND)
                .map_err(|error| error.into_callback_failure())?.encode_utf16().collect();
            entries.push(Row { uri: self.uris.dnd.clone(), title: None, description: Some(description),
                end_icon: Some(Icon::create_resource(Some(context.as_abi()), ids::STAT_SYS_DND as i32)?) });
        }
        let icon = Icon::create_resource(Some(context.as_abi()), ids::IC_ACCESS_ALARMS_BIG as i32)?;
        let state = fields.borrow();
        let action = ActionRow { uri: self.uris.action.clone(), title: state.last_date.clone(),
            icon, intent: state.primary_action.clone() };
        Ok(Rows { uri: self.uris.main.clone(), header, entries, action })
    }
}

impl Rows {
    fn build_slice(&self, specs: &native_bundle_object_client::ParcelableList, clock: impl FnOnce() -> i64)
        -> Result<native_bundle_object_client::Parcelable, CallbackFailure> {
        use native_androidx_slice_builders::{Deeplink, List};
        fn list_row(row: &Row) -> native_androidx_slice_builders::Row<'_> {
            native_androidx_slice_builders::Row {
                uri: &row.uri,
                title: row.title.as_deref(),
                content_description: row.description.as_deref(),
                icon: row.end_icon.as_ref(),
            }
        }
        let entries: Vec<_> = self.entries.iter().map(list_row).collect();
        List {
            uri: &self.uri,
            header: self.header.as_ref().map(list_row),
            rows: &entries,
            primary_action: Deeplink {
                uri: &self.action.uri,
                title: self.action.title.as_deref(),
                icon: &self.action.icon,
                intent: self.action.intent.as_ref(),
            },
        }.build(specs, clock)
    }
}

fn resources(context: &Context) -> Result<native_system_resources_client::Resources, CallbackFailure> {
    context.context_resources().map_err(|error| error.into_callback_failure())?.ok_or_else(null_pointer_failure)
}

struct DateReceiver(Weak<KeyguardSliceProvider>);

impl NativeBroadcastReceiver for DateReceiver {
    fn on_receive(
        &self, _receiver: &NativeBroadcastReceiverObject, delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult, _source: &native_application_abi::Reference,
    ) -> Result<(), ReceiverCallbackError> {
        let Some(provider) = self.0.upgrade() else { return Ok(()); };
        match delivery.intent.action.as_deref() {
            Some(DATE_CHANGED) => provider.update_date().map_err(ReceiverCallbackError::Original),
            Some(LOCALE_CHANGED) => { provider.invalidate_date_format(); Ok(()) },
            _ => Ok(()),
        }
    }
}

impl ClockCallback for ProviderCallback {
    fn on_time_changed(&self) -> Result<(), CallbackFailure> {
        self.0.upgrade().map_or(Ok(()), |provider| provider.update_date())
    }
    fn on_time_zone_changed(&self) {
        if let Some(provider) = self.0.upgrade() { provider.invalidate_date_format(); }
    }
}

impl next_alarm_controller::Callback for ProviderCallback {
    fn on_next_alarm_changed(&self, trigger_time: Option<i64>) -> Result<(), CallbackFailure> {
        self.0.upgrade().map_or(Ok(()), |provider| provider.on_next_alarm_changed(trigger_time))
    }
}

impl ZenCallback for ProviderCallback {
    fn on_zen_or_config_changed(&self) -> Result<(), CallbackFailure> {
        self.0.upgrade().map_or(Ok(()), |provider| provider.notify_change())
    }
}

impl MediaCallback for ProviderCallback {
    fn on_primary_metadata_or_state_changed(&self, media: MediaState) -> Result<(), CallbackFailure> {
        self.0.upgrade().map_or(Ok(()), |provider| provider.on_media(media))
    }
}

impl StateListener for ProviderCallback {
    fn on_state_changed(&self, status: i32) -> Result<(), CallbackFailure> {
        self.0.upgrade().map_or(Ok(()), |provider| provider.status_changed(|fields| fields.status = status))
    }
    fn on_dozing_changed(&self, dozing: bool) -> Result<(), CallbackFailure> {
        self.0.upgrade().map_or(Ok(()), |provider| provider.status_changed(|fields| fields.dozing = dozing))
    }
}
