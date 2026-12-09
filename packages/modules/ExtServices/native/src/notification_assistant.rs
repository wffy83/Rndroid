// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ExtServices' selected Notification Assistant and its original onCreate dependencies.
//! Notification callbacks are added only alongside their real Framework payload producers.

use binder::SpIBinder;
use native_application_client::{ActionReceiverLease, Application};
use native_device_config_read::{
    ApplicationDeviceConfig, HandlerListener, NativeDeviceConfigListenerRegistration,
};
use native_future_task_abi::{Completion, Value};
use native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor, Looper};
use native_notification_channel_sdk::NotificationChannel;
use native_notification_assistant_sdk::{
    Adjustment, ListenerServiceCallbacks, NotificationAssistantEndpoint, NotificationStats, RankingMap,
};
use native_service_context_client::{PackageManager, ServiceContext};
use native_smart_suggestions_helper::SmartSuggestionsConfig;
use native_smart_suggestions_helper::SmartSuggestionsHelper;
use native_status_bar_notification_sdk::StatusBarNotification;
use native_thread_pool_executor_client::SingleThreadExecutor;
use std::collections::HashMap;
use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex, Once, Weak};

use crate::notification_entry::{EntryError, NotificationEntry};

const SMS_CHANGED_ACTION: &str = "android.provider.action.DEFAULT_SMS_PACKAGE_CHANGED_INTERNAL";
const SMS_RECEIVER_CLASS: &str = "android.ext.services.notification.SmsHelper$1";
const TAG: &str = "ExtAssistant";

// Assistant's original class-static DEBUG is evaluated once, before constructing instances.
fn debug_enabled() -> bool {
    static INITIALIZE: Once = Once::new();
    static DEBUG: AtomicBool = AtomicBool::new(false);
    INITIALIZE.call_once(|| DEBUG.store(native_log_output::is_loggable(TAG, 3), Ordering::Relaxed));
    DEBUG.load(Ordering::Relaxed)
}

// Existing public Log.i(String,String) transport; exact UTF-16 keys/IDs are not converted
// through a lossy Rust String, nor is a printlns newline/split added to these records.
fn debug_info(message: &[u16]) -> Result<(), CallbackFailure> {
    let tag: Vec<u16> = TAG.encode_utf16().collect();
    let mut output = -1;
    let failure = unsafe { native_log_sdk_info(tag.as_ptr(), tag.len(), message.as_ptr(),
        message.len(), &mut output) };
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
extern "C" {
    // API: M:android.util.Log#i(String,String)
    fn native_log_sdk_info(tag: *const u16, tag_length: usize, message: *const u16,
        message_length: usize, output: *mut i32) -> *mut c_void;
}

const SYSTEMUI: &str = "systemui";
const NAS_GENERATE_REPLIES: &str = "nas_generate_replies";
const NAS_GENERATE_ACTIONS: &str = "nas_generate_actions";
const NAS_MAX_MESSAGES_TO_EXTRACT: &str = "nas_max_messages_to_extract";
const NAS_MAX_SUGGESTIONS: &str = "nas_max_suggestions";

/// AssistantSettings owns four live fields and its original DeviceConfig listener identity.
pub struct AssistantSettings {
    device_config: ApplicationDeviceConfig,
    handler: Handler,
    // Java retains mDeviceConfigChangedListener even though production onDestroy never removes
    // it. The process-static DeviceConfig table also retains its callback until explicit removal.
    _registration: Mutex<Option<NativeDeviceConfigListenerRegistration>>,
    generate_replies: AtomicBool,
    generate_actions: AtomicBool,
    max_messages_to_extract: AtomicI32,
    max_suggestions: AtomicI32,
}

impl AssistantSettings {
    /// `Factory.createAndRegister`: construct main Handler, register namespace listener, then
    /// read the four current flags in their original order. A partial read retains prior writes.
    pub fn create_and_register(
        application: Application,
        user_id: i32,
        target_sdk: i32,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let handler = Looper::main_handler().ok_or_else(|| {
            native_binder_failure_sdk::status_to_callback_failure(
                binder::Status::new_exception_str(
                    binder::ExceptionCode::NULL_POINTER,
                    Some("looper must not be null"),
                ),
            )
        })?;
        let settings = Arc::new(Self {
            device_config: ApplicationDeviceConfig::new(application, user_id),
            handler,
            _registration: Mutex::new(None),
            generate_replies: AtomicBool::new(true),
            generate_actions: AtomicBool::new(true),
            max_messages_to_extract: AtomicI32::new(5),
            max_suggestions: AtomicI32::new(3),
        });
        // DeviceConfig's process-static sListeners retains this lambda, which captures the
        // AssistantSettings instance until explicit remove; Assistant.onDestroy does not remove.
        let captured = settings.clone();
        let listener: Arc<HandlerListener> = Arc::new(move |properties| {
            captured.on_device_config_properties_changed(&properties.namespace)
        });
        let registration = settings
            .device_config
            .register_handler_namespace_listener(
                SYSTEMUI,
                target_sdk,
                HandlerExecutor::new(&settings.handler),
                listener,
            )
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        *settings
            ._registration
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(registration);
        settings.update_from_device_config_flags()?;
        Ok(settings)
    }

    /// DeviceConfig's executor invokes this on the original main Handler after its namespace
    /// re-read; a foreign namespace logs and leaves all four live values unchanged.
    pub fn on_device_config_properties_changed(
        &self,
        namespace: &str,
    ) -> Result<(), CallbackFailure> {
        if namespace != SYSTEMUI {
            native_log_output::error(
                native_log_output::MAIN,
                "AssistantSettings",
                &format!("Received update from DeviceConfig for unrelated namespace: {namespace}"),
            );
            return Ok(());
        }
        self.update_from_device_config_flags()
    }

    fn update_from_device_config_flags(&self) -> Result<(), CallbackFailure> {
        let replies = self
            .device_config
            .get_boolean(SYSTEMUI, NAS_GENERATE_REPLIES, true)
            .map_err(|error| error.into_callback_failure())?;
        self.generate_replies.store(replies, Ordering::Relaxed);
        let actions = self
            .device_config
            .get_boolean(SYSTEMUI, NAS_GENERATE_ACTIONS, true)
            .map_err(|error| error.into_callback_failure())?;
        self.generate_actions.store(actions, Ordering::Relaxed);
        let messages = self
            .device_config
            .get_int(SYSTEMUI, NAS_MAX_MESSAGES_TO_EXTRACT, 5)
            .map_err(|error| error.into_callback_failure())?;
        self.max_messages_to_extract
            .store(messages, Ordering::Relaxed);
        let suggestions = self
            .device_config
            .get_int(SYSTEMUI, NAS_MAX_SUGGESTIONS, 3)
            .map_err(|error| error.into_callback_failure())?;
        self.max_suggestions.store(suggestions, Ordering::Relaxed);
        Ok(())
    }
}

struct AssistantState {
    application: Application,
    user_id: i32,
    // Java field initializer runs before attach/onCreate. The shared executor starts no worker
    // until its first submit; queued Runnable retains this state after Service.onDestroy.
    single_thread_executor: SingleThreadExecutor,
    context: Mutex<Option<ServiceContext>>,
    package_manager: Mutex<Option<PackageManager>>,
    settings: Mutex<Option<Arc<AssistantSettings>>>,
    smart_suggestions: Mutex<Option<Arc<SmartSuggestionsHelper>>>,
    sms_helper: Mutex<Option<Arc<SmsHelper>>>,
    live_notifications: Mutex<HashMap<Vec<u16>, NotificationEntry>>,
}

fn held<T: Clone>(slot: &Mutex<Option<T>>, name: &'static str) -> Result<T, &'static str> {
    slot.lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
        .ok_or(name)
}

struct AssistantCallbacks {
    state: Arc<AssistantState>,
    endpoint: Weak<NotificationAssistantEndpoint>,
}

struct CaughtThrowable(native_future_task_abi::UncaughtFailure);
impl Drop for CaughtThrowable {
    fn drop(&mut self) {
        unsafe {
            self.0
                .error
                .destroy
                .expect("caught Throwable lease release")(self.0.error.payload);
        }
    }
}

fn log_caught_post_error(error: CallbackFailure) -> Result<(), CallbackFailure> {
    let original = match error.uncaught() {
        Some(original) => CaughtThrowable(original),
        None => return Err(error),
    };
    if original.0.readout.context.is_null() {
        return Err(error);
    }
    unsafe {
        native_log_output::write_exception_utf16(
            native_log_output::MAIN,
            6,
            &TAG.encode_utf16().collect::<Vec<_>>(),
            &"Error occurred processing post"
                .encode_utf16()
                .collect::<Vec<_>>(),
            original.0.readout,
        )
    }
    .map(|_| ())
}

impl AssistantCallbacks {
    fn new_entry(
        state: &AssistantState,
        sbn: &StatusBarNotification,
        channel: NotificationChannel,
    ) -> Result<NotificationEntry, EntryError> {
        let context = held(&state.context, "Assistant Service Context not attached")
            .map_err(EntryError::NativeGap)?;
        let package_manager = held(
            &state.package_manager,
            "Assistant PackageManager not created",
        )
        .map_err(EntryError::NativeGap)?;
        let sms = held(&state.sms_helper, "Assistant SmsHelper not created")
            .map_err(EntryError::NativeGap)?;
        NotificationEntry::new(context, package_manager, sbn, channel, sms)
    }

    fn process_enqueued(
        state: &AssistantState,
        sbn: &StatusBarNotification,
        channel: NotificationChannel,
        endpoint: &NotificationAssistantEndpoint,
    ) -> Result<(), CallbackFailure> {
        let entry = Self::new_entry(state, sbn, channel).map_err(EntryError::into_failure)?;
        let suggestions = held(
            &state.smart_suggestions,
            "Assistant SmartSuggestionsHelper not created",
        )
        .map_err(|message| {
            CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                message,
            ))
        })?;
        suggestions
            .on_notification_enqueued_system_branch(sbn, state.user_id)
            .map_err(CallbackFailure::new)?;
        // The actual system-notification branch has no actions/replies, but Adjustment still
        // carries a nonnull empty Bundle and is sent through this Service's bound token.
        let adjustment = Adjustment {
            package_name: entry.sbn().package_name(),
            key: entry.sbn().key(),
            signal_keys: Some(Vec::new()),
            explanation: Some(Vec::new()),
            user_id: entry.sbn().user_id(),
        };
        endpoint.adjust_notification(adjustment, || {
            // Native counterpart of this actual component's getClass().getName(); the
            // Framework producer reads this Service's own operation package first.
            Ok("android.ext.services.notification.Assistant".to_owned())
        })
    }
}

struct EnqueuedWork {
    state: Arc<AssistantState>,
    endpoint: Arc<NotificationAssistantEndpoint>,
    sbn: Arc<StatusBarNotification>,
    channel: NotificationChannel,
}

unsafe extern "C" fn run_enqueued(context: *mut c_void, _: *const c_void) -> Completion {
    let work = &*context.cast::<EnqueuedWork>();
    let result = catch_unwind(AssertUnwindSafe(|| {
        AssistantCallbacks::process_enqueued(
            &work.state,
            &work.sbn,
            work.channel.clone(),
            &work.endpoint,
        )
    }))
    .unwrap_or_else(|_| {
        Err(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other,
            "Assistant enqueue worker panicked",
        )))
    });
    match result {
        Ok(()) => Completion::normal(Value::null()),
        Err(error) => error.into_future_completion(),
    }
}

unsafe extern "C" fn release_enqueued(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<EnqueuedWork>()));
}

impl ListenerServiceCallbacks for AssistantCallbacks {
    fn on_listener_connected(&self) -> Result<(), CallbackFailure> {
        if debug_enabled() { debug_info(&"Connected".encode_utf16().collect::<Vec<_>>())?; }
        Ok(())
    }

    fn on_listener_disconnected(&self) -> Result<(), CallbackFailure> {
        // Assistant inherits NotificationListenerService's empty no-arg hook.
        Ok(())
    }

    fn on_notification_posted(
        &self,
        sbn: Arc<StatusBarNotification>,
        ranking: Option<Arc<RankingMap>>,
    ) -> Result<(), CallbackFailure> {
        if debug_enabled() {
            let mut message: Vec<u16> = "POSTED ".encode_utf16().collect();
            message.extend(sbn.key());
            debug_info(&message)?;
        }
        if sbn.user_id() != self.state.user_id {
            return Ok(());
        }
        let ranking = match ranking {
            Some(ranking) => ranking,
            None => return log_caught_post_error(native_throwable_sdk::null_pointer_failure()),
        };
        // The original override ignores getRanking's boolean and proceeds only for a
        // nonnull getChannel; the combined lookup retains exactly that original Channel.
        let Some(channel) = ranking.channel_for_key(&sbn.key()) else {
            return Ok(());
        };
        match Self::new_entry(&self.state, &sbn, channel) {
            Ok(entry) => {
                self.state
                    .live_notifications
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .insert(sbn.key().to_vec(), entry);
                Ok(())
            }
            Err(error) if error.is_original_throwable() => {
                log_caught_post_error(error.into_failure())
            }
            Err(error) => Err(error.into_failure()),
        }
    }

    fn on_notification_removed(
        &self,
        sbn: Arc<StatusBarNotification>,
        _ranking: Option<Arc<RankingMap>>,
        _stats: Option<NotificationStats>,
        _reason: i32,
    ) -> Result<(), CallbackFailure> {
        if sbn.user_id() == self.state.user_id {
            self.state
                .live_notifications
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .remove(&sbn.key());
        }
        Ok(())
    }

    fn on_notification_ranking_update(
        &self,
        _ranking: Option<Arc<RankingMap>>,
    ) -> Result<(), CallbackFailure> {
        // Assistant does not override its inherited ranking-only callback.
        Ok(())
    }

    fn on_notification_enqueued(
        &self,
        sbn: Arc<StatusBarNotification>,
        channel: NotificationChannel,
        _ranking: Option<Arc<RankingMap>>,
    ) -> Result<(), CallbackFailure> {
        if debug_enabled() {
            let mut message: Vec<u16> = "ENQUEUED ".encode_utf16().collect();
            message.extend(sbn.key());
            message.extend(" on ".encode_utf16());
            message.extend(channel.id().unwrap_or_else(|| "null".encode_utf16().collect()));
            debug_info(&message)?;
        }
        if sbn.user_id() != self.state.user_id {
            return Ok(());
        }
        let endpoint = self
            .endpoint
            .upgrade()
            .ok_or_else(|| {
                CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Other,
                    "Assistant listener endpoint was released before submit",
                ))
            })?;
        let work = EnqueuedWork {
            state: self.state.clone(),
            endpoint,
            sbn,
            channel,
        };
        let runnable = native_future_task_abi::Runnable {
            context: Box::into_raw(Box::new(work)).cast(),
            invoke: run_enqueued,
            release: release_enqueued,
        };
        // FutureTask is intentionally discarded like Java submit's return value. The queue
        // retains its Runnable; FutureTask records an exceptional result if the body fails.
        let _future =
            unsafe { self.state.single_thread_executor.submit(runnable) }.map_err(|error| {
                match error.into_uncaught() {
                    Some(source) => unsafe { CallbackFailure::from_uncaught(source) },
                    None => CallbackFailure::new(std::io::Error::new(
                        std::io::ErrorKind::Other,
                        "Assistant single-thread executor rejected submit",
                    )),
                }
            })?;
        Ok(())
    }
}

/// The selected Assistant Service instance. Its executor is constructed with the Java field
/// initializer, before attachBaseContext/onCreate; no worker starts before a later submit.
pub(crate) struct NotificationAssistant {
    state: Arc<AssistantState>,
    // Only the original Framework Service reference crosses the APP boundary.
    listener_endpoint: Arc<NotificationAssistantEndpoint>,
    callbacks: Arc<AssistantCallbacks>,
}

impl NotificationAssistant {
    pub(crate) fn new(application: Application, user_id: i32) -> Self {
        let _debug = debug_enabled();
        // Original superclass constructor precedes the APP's field initializers/executor.
        let listener_endpoint = Arc::new(NotificationAssistantEndpoint::new());
        let state = Arc::new(AssistantState {
            application,
            user_id,
            // SAFETY: ActivityThread created this Service after its main RuntimeInit.
            single_thread_executor: unsafe { SingleThreadExecutor::new() },
            context: Mutex::new(None),
            package_manager: Mutex::new(None),
            settings: Mutex::new(None),
            smart_suggestions: Mutex::new(None),
            sms_helper: Mutex::new(None),
            live_notifications: Mutex::new(HashMap::new()),
        });
        let callbacks = Arc::new(AssistantCallbacks { state: state.clone(), endpoint: Arc::downgrade(&listener_endpoint) });
        Self { state, listener_endpoint, callbacks }
    }

    /// `Assistant.onCreate`: inherited Service.onCreate is empty; then the four assignments
    /// and SmsHelper.initialize execute in Java order. An exception leaves prior fields intact.
    pub(crate) fn on_create(&mut self, context: ServiceContext) -> Result<(), CallbackFailure> {
        self.listener_endpoint.attach_base_context(&context, self.callbacks.clone())?;
        *self
            .state
            .context
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(context.clone());
        *self
            .state
            .package_manager
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = context
            .package_manager()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let settings = AssistantSettings::create_and_register(
            self.state.application.clone(),
            self.state.user_id,
            34,
        )?;
        *self
            .state
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(settings.clone());
        let config: Arc<dyn SmartSuggestionsConfig> = settings;
        *self
            .state
            .smart_suggestions
            .lock()
            .unwrap_or_else(|error| error.into_inner()) =
            Some(Arc::new(SmartSuggestionsHelper::new(context, config)?));
        let sms = Arc::new(SmsHelper::new(self.state.application.clone()));
        *self
            .state
            .sms_helper
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(sms.clone());
        sms.initialize()
    }

    /// NotificationAssistantService's final onBind returns the same inherited wrapper.
    pub(crate) fn on_bind(&self) -> Result<SpIBinder, CallbackFailure> {
        self.listener_endpoint.on_bind()
    }

    /// SmsHelper.destroy precedes NotificationListenerService.onDestroy. If unregister throws,
    /// the inherited disconnect/super callback is not executed and its receiver field remains.
    pub(crate) fn on_destroy(&mut self) -> Result<(), CallbackFailure> {
        let sms = self
            .state
            .sms_helper
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        if let Some(sms) = sms {
            sms.destroy()?;
        }
        self.listener_endpoint.on_destroy()?;
        Ok(())
    }
}

impl SmartSuggestionsConfig for AssistantSettings {
    fn should_generate_replies(&self) -> bool {
        self.generate_replies.load(Ordering::Relaxed)
    }
    fn should_generate_actions(&self) -> bool {
        self.generate_actions.load(Ordering::Relaxed)
    }
    fn max_suggestions(&self) -> i32 {
        self.max_suggestions.load(Ordering::Relaxed)
    }
    fn max_messages_to_extract(&self) -> i32 {
        self.max_messages_to_extract.load(Ordering::Relaxed)
    }
}

struct SmsState {
    default_sms_package: Mutex<Option<String>>,
}

/// The original SmsHelper uses the Application Context, not this Service's base Context.
/// Its dynamic BroadcastReceiver is created once and explicitly unregistered onDestroy.
pub struct SmsHelper {
    application: Application,
    state: Arc<SmsState>,
    receiver: Mutex<Option<ActionReceiverLease>>,
}
impl SmsHelper {
    pub fn new(application: Application) -> Self {
        Self {
            application,
            state: Arc::new(SmsState {
                default_sms_package: Mutex::new(None),
            }),
            receiver: Mutex::new(None),
        }
    }

    /// Original sequence: default package query, assign anonymous receiver field, then
    /// register its one-action IntentFilter. A register exception leaves that field nonnull.
    pub fn initialize(&self) -> Result<(), CallbackFailure> {
        let mut receiver = self
            .receiver
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if receiver.is_some() {
            return Ok(());
        }
        let package = native_sms_application::get_default_sms_package(&self.application)?;
        *self
            .state
            .default_sms_package
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = package;
        let state = self.state.clone();
        let application = self.application.clone();
        let expected: Vec<u16> = SMS_CHANGED_ACTION.encode_utf16().collect();
        let lease = self
            .application
            .new_action_receiver(SMS_RECEIVER_CLASS, move |action| {
                if action == Some(expected.as_slice()) {
                    let package = native_sms_application::get_default_sms_package(&application)?;
                    *state
                        .default_sms_package
                        .lock()
                        .unwrap_or_else(|error| error.into_inner()) = package;
                } else {
                    let action = action
                        .map(String::from_utf16_lossy)
                        .unwrap_or_else(|| "null".to_owned());
                    native_log_output::warning(
                        native_log_output::MAIN,
                        "SmsHelper",
                        &format!("Unknown broadcast received: {action}"),
                    );
                }
                Ok(())
            })?;
        *receiver = Some(lease);
        receiver
            .as_ref()
            .expect("receiver was just assigned")
            .register(SMS_CHANGED_ACTION)
    }

    /// The original field is cleared only if unregisterReceiver returns normally. The same
    /// receiver object/identity is used after a partial registration failure.
    pub fn destroy(&self) -> Result<(), CallbackFailure> {
        let mut receiver = self
            .receiver
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(lease) = receiver.as_ref() {
            lease.unregister()?;
            *receiver = None;
        }
        Ok(())
    }

    /// The reached NotificationEntry consumer reads this after onNotificationEnqueued/Posted.
    /// Those typed callback values are not yet in this image; keep the original state accessor.
    #[allow(dead_code)]
    pub fn default_sms_package(&self) -> Option<String> {
        self.state
            .default_sms_package
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }
}
