// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! InputManagerService's original constructor order and constructor-end LocalService.
//! Binder publication, WMS callback installation, start and systemRunning remain later entries.

#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{load_static_port_associations, resources, InputAssociations, NativeInputManagerOwner, TAG};
use super::native_manager::NativeInputDevicesSnapshot;
use super::native_manager::InputMonitorNativeError;
use super::input_settings_observer::InputSettingsObserver;
use super::gesture_monitor::{GestureMonitorSpyWindow, MonitorDeath, MonitorRecord};
use native_framework::native_activity_thread_runtime::{
    BroadcastDelivery, BroadcastPendingResult, NativeBroadcastReceiver,
    NativeBroadcastReceiverObject, NativeRegisteredReceiver, NativeSystemActivityThread,
    ReceiverCallbackError, ReceiverRegistrationSpec,
};
use native_framework::native_appops_framework_client::receiver_id_for_object;
use native_framework::native_content_settings_client::NativeInputSettingsClient;
use crate::display_service::local_service::DisplayManagerInternal;
use super::persistent_data_store::PersistentDataStore;
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextInputManager};
use native_framework::native_handler_runtime::{
    CallbackFailure, Handler, HandlerError, HandlerExecutor, MessageOptions, MessageQueue,
    TypedEventDispatcher,
};
use native_monitor_client::Monitor;
use crate::sensor_privacy_service::{CallError, LocalService as SensorPrivacyManagerInternal};
use native_framework::native_framework_input_channel::InputChannel;
use native_framework::native_lights_manager_client::Light;
use native_framework::native_framework_input_device::InputDevice;
use super::local_service::DisplayViewport;
use native_framework::native_input_method_subtype::InputMethodSubtype;
use native_framework::native_input_method_subtype_handle::InputMethodSubtypeHandle;
use native_framework::native_input_manager_global_client::InputDeviceListener;
use native_framework::native_intent::IntentFilter;
use native_framework::native_uevent_owner::{UEvent, UEventObserver};
use native_framework::native_binder_process::BinderTransactionContext;
use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_input_monitor::InputMonitor;
use native_framework::native_surface_control_client::SurfaceControl;
use binder::{ExceptionCode, SpIBinder, Status, StatusCode};
use native_framework::native_binder_death::{proxy, BinderDeathRecipient};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, Weak, atomic::{AtomicBool, AtomicUsize, Ordering}};

#[path = "keyboard_layout_mapping.rs"]
mod keyboard_layout_mapping;
#[path = "keyboard_layout_devices.rs"]
mod keyboard_layout_devices;
#[path = "keyboard_layout_notification.rs"]
mod keyboard_layout_notification;
#[path = "keyboard_layout_overlay.rs"]
mod keyboard_layout_overlay;

const BACKLIGHT_PROPERTY: &str = "persist.input.keyboard.backlight_control.enabled";
const SW_LID_BIT: u32 = 1;
const SW_LID: i32 = 0;
const SOURCE_ANY: u32 = 0xffff_ff00;
const KEY_STATE_UP: i32 = 0;
const SWITCH_STATE_ON: i32 = 1;
const USER_CURRENT: i32 = -2;
const SENSOR_MICROPHONE: i32 = 1;
const SENSOR_CAMERA: i32 = 2;
const MSG_RELOAD_DEVICE_ALIASES: i32 = 2;
const MSG_UPDATE_EXISTING_DEVICES: i32 = 1;
const MSG_UPDATE_KEYBOARD_LAYOUTS: i32 = 4;
const MSG_CURRENT_IME_INFO_CHANGED: i32 = 5;
const MSG_RELOAD_KEYBOARD_LAYOUTS: i32 = 3;
const KEYBOARD_LAYOUT_TAG: &str = "KeyboardLayoutManager";
// Original class-static Log.isLoggable value, initialized when the one KLM is constructed.
static KEYBOARD_LAYOUT_DEBUG: Mutex<Option<bool>> = Mutex::new(None);
const ACTION_ALIAS_CHANGED: &str = "android.bluetooth.device.action.ALIAS_CHANGED";
const ACTION_PACKAGE_ADDED: &str = "android.intent.action.PACKAGE_ADDED";
const ACTION_PACKAGE_REMOVED: &str = "android.intent.action.PACKAGE_REMOVED";
const ACTION_PACKAGE_CHANGED: &str = "android.intent.action.PACKAGE_CHANGED";
const ACTION_PACKAGE_REPLACED: &str = "android.intent.action.PACKAGE_REPLACED";
const SW_TABLET_MODE_BIT: u32 = 1 << 1;
const SW_JACK_BITS: u32 = (1 << 2) | (1 << 4) | (1 << 6) | (1 << 7);
const SW_CAMERA_LENS_COVER_BIT: u32 = 1 << 9;
const SW_MUTE_DEVICE_BIT: u32 = 1 << 14;
const UEVENT_KEYBOARD_BACKLIGHT_TAG: &str = "kbd_backlight";
const LIGHT_TYPE_KEYBOARD_BACKLIGHT: i32 = 10003;
const LIGHT_CAPABILITY_BRIGHTNESS: i32 = 1;
const BRIGHTNESS_VALUE_FOR_LEVEL: [i32; 11] =
    [0, 25, 51, 76, 102, 127, 153, 178, 204, 229, 255];

/// The original WMS-owned callback object passed to InputManagerService. Additional policy
/// methods are admitted with their real Reader/Dispatcher consumers, not with empty defaults.
pub trait WindowManagerCallbacks: Send + Sync + 'static {
    /// Original pointer-focus notification queues WMS H62 on its existing Handler.
    fn pointer_down_outside_focus(&self, token: Option<&SpIBinder>) -> Result<(), CallbackFailure>;
    /// Original synchronous Reader/Dispatcher decisions from this WMS policy.
    fn intercept_key_before_queueing(
        &self, event: &native_framework::native_key_event::KeyEvent, policy_flags: u32,
    ) -> Result<Option<i32>, CallbackFailure>;
    /// Synchronous interception with the original focused Binder and delay in milliseconds.
    fn intercept_key_before_dispatching(
        &self, token: Option<&SpIBinder>, event: &native_framework::native_key_event::KeyEvent,
        policy_flags: u32,
    ) -> Result<Option<i64>, CallbackFailure>;
    /// Looks up and filters the replacement for an unhandled key on the same dispatcher call.
    fn dispatch_unhandled_key(
        &self, token: Option<&SpIBinder>, event: &native_framework::native_key_event::KeyEvent,
        policy_flags: u32,
    ) -> Result<UnhandledKey, CallbackFailure>;
    /// Original direct policy decision for trusted non-interactive motion.
    fn intercept_motion_before_queueing_non_interactive(&self, display_id: i32,
        when_nanos: i64, policy_flags: u32) -> Result<i32, CallbackFailure>;
    /// Original no-focused callback retains the actual promoted class, including null.
    fn notify_no_focused_window_anr(&self,
        application: Option<&Arc<native_framework::native_input_application_handle::InputApplicationHandle>>)
        -> Result<(), CallbackFailure>;
    /// Original window-token/optional-PID callback with lossless NewStringUTF units.
    fn notify_window_unresponsive(&self, token: Option<&SpIBinder>, pid: Option<i32>,
        reason: Option<&[u16]>) -> Result<(), CallbackFailure>;
    /// Original matching window/PID responsiveness, without a new Handler hop.
    fn notify_window_responsive(&self, token: Option<&SpIBinder>, pid: Option<i32>)
        -> Result<(), CallbackFailure>;
    /// Original InputManagerCallback.notifyFocusChanged posts both nullable
    /// SAME tokens to the existing WMS.mH, without entering mGlobalLock here.
    fn notify_focus_changed(&self, old: Option<&SpIBinder>, new: Option<&SpIBinder>)
        -> Result<(), CallbackFailure>;
    /// Original broken-channel callback removes the SAME mapped WindowState
    /// synchronously on the policy caller, under WMS's existing global monitor.
    fn notify_input_channel_broken(&self, token: Option<&SpIBinder>) -> Result<(), CallbackFailure>;
    /// Original InputManagerCallback.notifyConfigurationChanged: WMS Root dispatch first,
    /// then its input-devices-ready monitor notification after releasing the global lock.
    fn notify_configuration_changed(&self) -> Result<(), CallbackFailure>;
    /// LidSwitchCallback.notifyLidSwitchChanged on the same WMS callback identity.
    fn notify_lid_switch_changed(&self, when_nanos: i64, lid_open: bool) -> Result<(), CallbackFailure>;
    /// The Reader switch callback enters PhoneWindowManager before Input updates the
    /// SensorPrivacyManagerInternal camera toggle.
    fn notify_camera_lens_cover_switch_changed(&self, when_nanos: i64,
        lens_covered: bool) -> Result<(), CallbackFailure>;
    /// PointerController obtains these from the same WMS callback identity.
    fn get_pointer_layer(&self) -> Result<i32, CallbackFailure>;
    fn get_pointer_display_id(&self) -> Result<i32, CallbackFailure>;
    /// The actual DisplayContent overlay above its windows.
    fn get_parent_surface_for_pointers(&self, display: i32) -> Result<Option<Arc<SurfaceControl>>, CallbackFailure>;
    /// Original asynchronous notification, dispatched on InputManagerHandler.
    fn notify_pointer_display_changed(&self, display: i32, x: f32, y: f32) -> Result<(), CallbackFailure>;
    /// Original nullable gesture surface under WMS.mGlobalLock, using the
    /// actual DisplayContent SurfaceSession and base SurfaceControl parent.
    fn create_surface_for_gesture_monitor(&self, name: &[u16], display_id: i32)
        -> Result<Option<Arc<SurfaceControl>>, CallbackFailure>;
}

/// Result of the synchronous WindowManagerPolicy fallback callback.
pub enum UnhandledKey {
    /// The policy branch has no native implementation yet.
    Unported,
    /// The original policy found no replacement.
    Unchanged,
    /// The original policy admitted this replacement event.
    Fallback(Arc<native_framework::native_key_event::KeyEvent>),
}

/// SystemServer's one WiredAccessoryManager object. Input stores this exact callback at the
/// original non-Watch construction slot, before its later `systemRunning` call.
pub trait WiredAccessoryCallbacks: Send + Sync + 'static {
    /// InputReader's synchronous jack-switch callback, after the WMS camera branch.
    fn notify_wired_accessory_changed(
        &self, when_nanos: i64, switch_values: u32, switch_mask: u32,
    ) -> Result<(), CallbackFailure>;

    /// Called once at InputManagerService.systemRunning after alias-message enqueue.
    fn system_ready(&self) -> Result<(), CallbackFailure>;
}
fn same_callback(a: &Arc<dyn WindowManagerCallbacks>, b: &Arc<dyn WindowManagerCallbacks>) -> bool {
    std::ptr::eq(Arc::as_ptr(a) as *const (), Arc::as_ptr(b) as *const ())
}
fn same_monitor_token(first: Option<&SpIBinder>, second: Option<&SpIBinder>) -> bool {
    match (first, second) {
        (None, None) => true,
        (Some(first), Some(second)) => native_framework::native_binder_death::object_identity(first)
            == native_framework::native_binder_death::object_identity(second),
        _ => false,
    }
}
#[derive(Default)]
struct LidCallbacksState {
    window_manager: Option<Arc<dyn WindowManagerCallbacks>>,
    callbacks: Vec<Arc<dyn WindowManagerCallbacks>>,
    system_ready: bool,
}

struct PointerDisplayState {
    overridden_id: i32,
    requested_id: i32,
    acknowledged_id: i32,
    icon_type: i32,
}

impl Default for PointerDisplayState {
    fn default() -> Self { Self { overridden_id: -1, requested_id: -1, acknowledged_id: -1, icon_type: 1 } }
}

struct InputDevicesChangedListenerRecord {
    pid: i32,
    listener: SpIBinder,
    _death: BinderDeathRecipient,
}

impl InputDevicesChangedListenerRecord {
    fn notify(&self, owner: &InputManagerService, ids: &[i32]) -> Result<(), CallbackFailure> {
        // Stub.asInterface returns the local listener object when this same process created
        // it. That direct method runs on this existing InputService Handler thread and retains
        // ambient Binder identity; only a non-matching or remote listener uses oneway transact.
        let result = native_framework::native_input_manager_global::try_local_devices_changed(
            &self.listener, ids,
        ).unwrap_or_else(|| {
            // IInputDevicesChangedListener.onInputDevicesChanged is original oneway tx1.
            let descriptor = native_framework::native_input_manager_interface::CHANGED_LISTENER_DESCRIPTOR;
            proxy::transact_with_descriptor(&self.listener,
                &descriptor.to_utf16_vec(),
                native_framework::native_input_manager_interface::ON_INPUT_DEVICES_CHANGED,
                binder::binder_impl::FLAG_ONEWAY, false,
                |mut data| data.write(&ids.to_vec())).map(|_| ())
        });
        match result {
            // API-34 generated oneway Proxy ignores Binder.transact's false boolean.
            Ok(_) => Ok(()),
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => {
                owner.on_input_devices_changed_listener_died(self.pid);
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG,
                    &format!("Failed to notify process {} that input devices changed, assuming it died: {error}", self.pid));
                Ok(())
            }
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
}

#[derive(Default)]
struct InputDevicesState {
    pending: bool,
    current: Option<Arc<NativeInputDevicesSnapshot>>,
    // Java mInputDevices begins as a non-null empty array and is replaced only after the
    // notification message is queued. Each returned array retains the same device objects.
    devices: Arc<Vec<Arc<InputDevice>>>,
    listeners: BTreeMap<i32, Arc<InputDevicesChangedListenerRecord>>,
}

/// Java `InputManagerService.monitorInput`'s three original exception boundaries.
#[derive(Debug)]
pub enum MonitorInputError {
    /// `Objects.requireNonNull(inputChannelName, "inputChannelName not be null")`.
    NullName,
    /// A display ID below `Display.DEFAULT_DISPLAY`.
    InvalidDisplayId,
    /// JNI's RuntimeException from mature InputDispatcher, including its native status code.
    NativeRuntime { message: String, status: i32 },
}

impl std::fmt::Display for MonitorInputError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NullName => formatter.write_str("inputChannelName not be null"),
            Self::InvalidDisplayId => formatter.write_str("displayId must >= 0."),
            Self::NativeRuntime { message, status } => write!(formatter, "{message} Status={status}"),
        }
    }
}

impl std::error::Error for MonitorInputError {}

impl From<InputMonitorNativeError> for MonitorInputError {
    fn from(error: InputMonitorNativeError) -> Self {
        Self::NativeRuntime { message: error.message, status: error.status }
    }
}

// Each child retains the original Context, one NativeInputManager and, where applicable,
// the very same PersistentDataStore monitor. No listener or device enumeration runs here.
struct KeyboardLayoutManager {
    same: Weak<KeyboardLayoutManager>,
    context: NativeApplicationContext,
    native: Arc<NativeInputManagerOwner>,
    data_store: Arc<Mutex<PersistentDataStore>>,
    handler: Handler, // Handler(looper, callback, async=true)
    package_receivers: Mutex<Vec<NativeRegisteredReceiver>>,
    registered_manager: Mutex<Option<NativeContextInputManager>>,
    keyboard_layout_cache: Mutex<BTreeMap<String, Option<String>>>,
    // SystemServer's ActivityThread has no bound application. Capture the actual bound state
    // from that same thread at systemRunning, not Context.packageName (which is "android").
    current_package_name: Mutex<Option<String>>,
    ime_info_lock: Monitor,
    current_ime_info: Mutex<Option<KeyboardImeInfo>>,
    // Original SparseArray, written by the same Handler's device-change/removal callbacks.
    configured_keyboards: Mutex<BTreeMap<i32, Arc<Mutex<KeyboardConfiguration>>>>,
}

#[derive(Clone)]
struct KeyboardImeInfo {
    user_id: i32,
    subtype_handle: Arc<InputMethodSubtypeHandle>,
    subtype: Option<Arc<InputMethodSubtype>>,
}

#[derive(Default)]
struct KeyboardConfiguration {
    current_layout: Option<String>,
    configured_layouts: Option<Arc<std::collections::HashSet<String>>>,
}

fn keyboard_layout_debug() -> bool {
    *KEYBOARD_LAYOUT_DEBUG.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        .get_or_insert_with(|| native_framework::native_log_output::is_loggable(
            KEYBOARD_LAYOUT_TAG, 3))
}

enum KeyboardLayoutMessage {
    UpdateLayouts,
    UpdateExistingDevices(Vec<i32>),
    CurrentImeInfoChanged,
    ReloadLayouts,
}

struct KeyboardLayoutMessageDispatcher { owner: Arc<KeyboardLayoutManager> }

impl TypedEventDispatcher<KeyboardLayoutMessage> for KeyboardLayoutMessageDispatcher {
    fn dispatch(&self, event: KeyboardLayoutMessage) {
        self.try_dispatch(event).expect("KeyboardLayoutManager Handler callback failed");
    }

    fn try_dispatch(&self, event: KeyboardLayoutMessage) -> Result<(), CallbackFailure> {
        match event {
            KeyboardLayoutMessage::UpdateLayouts => self.owner.update_keyboard_layouts(),
            KeyboardLayoutMessage::UpdateExistingDevices(ids) => {
                for id in ids { self.owner.on_input_device_added(id)?; }
                Ok(())
            }
            KeyboardLayoutMessage::CurrentImeInfoChanged => self.owner.on_current_ime_info_changed(),
            KeyboardLayoutMessage::ReloadLayouts => {
                if keyboard_layout_debug() {
                    native_framework::native_log_output::debug(
                        native_framework::native_log_output::SYSTEM, KEYBOARD_LAYOUT_TAG,
                        "Reloading keyboard layouts.");
                }
                self.owner.native.reload_keyboard_layouts();
                Ok(())
            }
        }
    }
}

struct KeyboardLayoutPackageReceiver { owner: Arc<KeyboardLayoutManager> }

impl NativeBroadcastReceiver for KeyboardLayoutPackageReceiver {
    fn on_receive(&mut self, _delivery: &BroadcastDelivery,
        _result: &mut BroadcastPendingResult) -> Result<(), ReceiverCallbackError> {
        self.owner.update_keyboard_layouts().map_err(ReceiverCallbackError::from)
    }
}

impl KeyboardLayoutManager {
    fn use_new_settings_ui(&self) -> Result<bool, CallbackFailure> {
        let resolver = self.context.content_resolver().map_err(|error|
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, error)))?;
        let settings = NativeInputSettingsClient::from_resolver(resolver);
        // Existing Settings String debt remains unclassified; the property error itself is
        // retained, rather than converted to "flag absent" or to a diagnostic-only String.
        settings.new_keyboard_ui_enabled().map_err(CallbackFailure::new)
    }

    fn on_input_method_subtype_changed(self: &Arc<Self>, user_id: i32,
        subtype_handle: Option<&Arc<InputMethodSubtypeHandle>>,
        subtype: Option<&Arc<InputMethodSubtype>>) -> Result<(), CallbackFailure> {
        if !self.use_new_settings_ui()? {
            native_framework::native_log_output::error(
                native_framework::native_log_output::SYSTEM, KEYBOARD_LAYOUT_TAG,
                "onInputMethodSubtypeChanged() API not supported");
            return Ok(());
        }
        let Some(subtype_handle) = subtype_handle else {
            if keyboard_layout_debug() {
                native_framework::native_log_output::debug(
                    native_framework::native_log_output::SYSTEM, KEYBOARD_LAYOUT_TAG,
                    "No InputMethod is running, ignoring change");
            }
            return Ok(());
        };
        let _ime_lock = self.ime_info_lock.enter();
        let changed = self.current_ime_info.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .map_or(true, |current| current.subtype_handle != *subtype_handle
                || current.user_id != user_id);
        if !changed { return Ok(()); }
        let former = self.current_ime_info.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(KeyboardImeInfo { user_id, subtype_handle: subtype_handle.clone(),
                subtype: subtype.cloned() });
        drop(former); // No extra Rust field borrow spans the Handler or old-object release.
        let dispatcher: Arc<dyn TypedEventDispatcher<KeyboardLayoutMessage>> =
            Arc::new(KeyboardLayoutMessageDispatcher { owner: self.clone() });
        match self.handler.typed(dispatcher).send(KeyboardLayoutMessage::CurrentImeInfoChanged,
            MessageOptions { what: MSG_CURRENT_IME_INFO_CHANGED, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => {}, // Original ignored sendEmptyMessage bool.
            Err(HandlerError::CallbackFailed(failure)) => return Err(failure),
            Err(failure) => return Err(CallbackFailure::new(failure)),
        }
        if keyboard_layout_debug() {
            native_framework::native_log_output::debug(
                native_framework::native_log_output::SYSTEM, KEYBOARD_LAYOUT_TAG,
                &format!("InputMethodSubtype changed: userId={user_id} subtypeHandle={}",
                    String::from_utf16_lossy(subtype_handle.string_handle())));
        }
        Ok(())
    }

    fn on_current_ime_info_changed(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let _ime_lock = self.ime_info_lock.enter();
        let mut index = 0;
        while index < self.configured_keyboards.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).len() {
            let id = *self.configured_keyboards.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).keys().nth(index)
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let manager = self.context.input_manager().map_err(CallbackFailure::new)?;
            let device = manager.input_device(id).map_err(CallbackFailure::new)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let ime_info = self.current_ime_info.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            let layout = self.keyboard_layout_for_current_ime(&device, ime_info.as_ref())?;
            let changed = {
                let keyboards = self.configured_keyboards.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let config = keyboards.values().nth(index)
                    .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                let mut config = config.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if layout == config.current_layout { false }
                else { config.current_layout = layout; true }
            };
            if changed {
                self.reload_on_handler()?;
                return Ok(());
            }
            index += 1;
        }
        Ok(())
    }

    fn keyboard_layout_for_current_ime(&self,
        device: &native_framework::native_input_manager_global_client::InputDevice,
        ime_info: Option<&KeyboardImeInfo>) -> Result<Option<String>, CallbackFailure> {
        let identifier = unsafe { native_framework::native_input_manager_global::with_device_for_platform(
            device.borrowed_owner_handle(), |device| device.identifier()) };
        self.layout_for_identifier(&identifier, ime_info)
    }

    fn system_running(self: &Arc<Self>, thread: &NativeSystemActivityThread)
        -> Result<(), String> {
        *self.current_package_name.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = thread.current_package_name();
        let object = NativeBroadcastReceiverObject::new(Box::new(KeyboardLayoutPackageReceiver {
            owner: Arc::clone(self),
        }));
        let receiver = thread.broadcast_receiver_in_context(
            &self.context, &object, Some(&self.handler)).map_err(|error| error.to_string())?;
        let mut filter = IntentFilter::default();
        filter.add_action(ACTION_PACKAGE_ADDED);
        filter.add_action(ACTION_PACKAGE_REMOVED);
        filter.add_action(ACTION_PACKAGE_CHANGED);
        filter.add_action(ACTION_PACKAGE_REPLACED);
        filter.add_data_scheme("package");
        let receiver_id = receiver_id_for_object(
            "com.android.server.input.KeyboardLayoutManager$1", object.identity_hash_code());
        let _sticky = receiver.register_filter(ReceiverRegistrationSpec {
            filter,
            package_name: self.context.package_name(),
            feature_id: None,
            receiver_id: Some(receiver_id),
            required_permission: None,
            user_id: self.context.user_id() as i32,
            flags: 0,
        }).map_err(|error| error.to_string())?;
        self.package_receivers.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).push(receiver);

        let dispatcher: Arc<dyn TypedEventDispatcher<KeyboardLayoutMessage>> =
            Arc::new(KeyboardLayoutMessageDispatcher { owner: Arc::clone(self) });
        let options = MessageOptions { what: MSG_UPDATE_KEYBOARD_LAYOUTS,
            ..MessageOptions::default() };
        match self.handler.typed(Arc::clone(&dispatcher))
            .send(KeyboardLayoutMessage::UpdateLayouts, options) {
            Ok(()) | Err(HandlerError::QueueClosed) => {},
            Err(error) => return Err(error.to_string()),
        }

        let manager = self.context.input_manager().map_err(|error| error.to_string())?;
        manager.register_input_device_listener(
            Arc::clone(self) as Arc<dyn InputDeviceListener>, Some(&self.handler))
            .map_err(|error| error.to_string())?;
        *self.registered_manager.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(manager.clone());
        let ids = manager.input_device_ids().map_err(|error| error.to_string())?;
        let options = MessageOptions { what: MSG_UPDATE_EXISTING_DEVICES,
            ..MessageOptions::default() };
        match self.handler.typed(dispatcher)
            .send(KeyboardLayoutMessage::UpdateExistingDevices(ids), options) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }

    fn update_keyboard_layouts(&self) -> Result<(), CallbackFailure> {
        let current_package = self.current_package_name.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let available = super::keyboard_layout_scan::available_layouts(
            &self.context, current_package.as_deref())?;
        {
            let mut store = self.data_store.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            store.remove_uninstalled_keyboard_layouts(&available);
            store.save_if_needed().map_err(backlight_callback_error)?; // Original PDS monitor.
        }
        self.keyboard_layout_cache.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clear();
        self.native.reload_keyboard_layouts();
        Ok(())
    }

    fn on_input_device_added(&self, id: i32) -> Result<(), CallbackFailure> {
        self.on_input_device_changed(id)
    }

    #[allow(dead_code)] // Only the explicit abnormal-shutdown path calls this, never normal boot.
    fn detach(self: &Arc<Self>) -> Result<(), String> {
        if let Some(manager) = self.registered_manager.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).take() {
            let listener = Arc::clone(self) as Arc<dyn InputDeviceListener>;
            manager.unregister_input_device_listener(&listener);
        }
        self.handler.remove_messages(MSG_UPDATE_EXISTING_DEVICES);
        self.handler.remove_messages(MSG_UPDATE_KEYBOARD_LAYOUTS);
        self.handler.remove_messages(MSG_CURRENT_IME_INFO_CHANGED);
        self.handler.remove_messages(MSG_RELOAD_KEYBOARD_LAYOUTS);
        let receivers = std::mem::take(&mut *self.package_receivers.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner));
        for receiver in receivers { receiver.unregister()?; }
        Ok(())
    }
}

impl InputDeviceListener for KeyboardLayoutManager {
    fn on_input_device_added(&self, id: i32) -> Result<(), CallbackFailure> {
        KeyboardLayoutManager::on_input_device_added(self, id)
    }
    fn on_input_device_removed(&self, id: i32) -> Result<(), CallbackFailure> {
        self.configured_keyboards.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&id);
        self.maybe_update_notification()
    }
    fn on_input_device_changed(&self, id: i32) -> Result<(), CallbackFailure> {
        KeyboardLayoutManager::on_input_device_changed(self, id)
    }
}

#[allow(dead_code)]
struct LocalBluetoothBatteryManager {
    context: NativeApplicationContext,
    executor_handler: Handler, // HandlerExecutor(new Handler(looper)); not a new thread.
}

#[allow(dead_code)]
struct BatteryController {
    context: NativeApplicationContext,
    native: Arc<NativeInputManagerOwner>,
    handler: Handler,
    bluetooth: LocalBluetoothBatteryManager,
    lock: Monitor, // Original BatteryController.mLock; Watchdog acquires this same object.
    is_polling: AtomicBool,
    is_interactive: AtomicBool,
    monitored_device_ids: Mutex<BTreeSet<i32>>,
}

impl BatteryController {
    fn on_interactive_changed(&self, interactive: bool) -> Result<(), CallbackFailure> {
        let _lock = self.lock.enter();
        self.is_interactive.store(interactive, Ordering::Relaxed);
        if !interactive || self.monitored_device_ids.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).is_empty() {
            self.is_polling.store(false, Ordering::Relaxed);
            // No DeviceMonitor/handlePollEvent producer has been connected in this owner.
            // The original empty-monitor stop branch therefore has no queued poll callback
            // to remove; do not invent a task identity or accept an unpaired polling start.
            return Ok(());
        }
        Err(backlight_callback_error("BatteryController.DeviceMonitor polling is unfinished"))
    }

    fn monitor(&self) { drop(self.lock.enter()); }
}

// The original BatteryController.mInputDeviceListener is a separate anonymous object, not the
// BatteryController itself. InputService retains this same identity from construction onward.
struct BatteryInputDeviceListener { controller: Arc<BatteryController> }
impl InputDeviceListener for BatteryInputDeviceListener {
    fn on_input_device_added(&self, id: i32) -> Result<(), CallbackFailure> {
        let _lock = self.controller.lock.enter();
        let manager = self.controller.context.input_manager().map_err(backlight_callback_error)?;
        let is_usi = manager.input_device(id).map_err(backlight_callback_error)?
            .map_or(false, |device| device.has_host_usi_version());
        if is_usi && !self.controller.monitored_device_ids.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).contains(&id) {
            // AOSP immediately constructs UsiDeviceMonitor under mLock, including native
            // battery/Bluetooth/UEvent state. That owner path is not yet connected; a real USI
            // device cannot be accepted as an unmonitored successful addition.
            return Err(backlight_callback_error(
                "BatteryController.UsiDeviceMonitor construction is unfinished"));
        }
        Ok(())
    }

    fn on_input_device_removed(&self, _id: i32) -> Result<(), CallbackFailure> { Ok(()) }

    fn on_input_device_changed(&self, id: i32) -> Result<(), CallbackFailure> {
        let _lock = self.controller.lock.enter();
        if self.controller.monitored_device_ids.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).contains(&id) {
            return Err(backlight_callback_error(
                "BatteryController.DeviceMonitor.onConfiguration is unfinished"));
        }
        Ok(())
    }
}

#[allow(dead_code)]
struct KeyboardBacklightController {
    context: NativeApplicationContext,
    native: Arc<NativeInputManagerOwner>,
    data_store: Arc<Mutex<PersistentDataStore>>,
    handler: Handler,
    is_backlight_on: AtomicBool,
    is_interactive: AtomicBool,
    keyboard_backlights: Mutex<BTreeMap<i32, Arc<KeyboardBacklightState>>>,
    registered_manager: Mutex<Option<NativeContextInputManager>>,
}

struct KeyboardBacklightState {
    light: Light,
    brightness_level: AtomicUsize,
}

enum BacklightMessage {
    UpdateExistingDevices(Vec<i32>),
    UserActivity,
    UserInactivity,
    InteractiveStateChanged(bool),
}

struct BacklightMessageDispatcher { controller: Arc<KeyboardBacklightController> }
impl TypedEventDispatcher<BacklightMessage> for BacklightMessageDispatcher {
    fn dispatch(&self, event: BacklightMessage) {
        self.try_dispatch(event).expect("KeyboardBacklightController Handler callback failed");
    }

    fn try_dispatch(&self, event: BacklightMessage) -> Result<(), CallbackFailure> {
        match event {
            BacklightMessage::InteractiveStateChanged(interactive) => {
                self.controller.is_interactive.store(interactive, Ordering::Relaxed);
                if interactive { self.controller.handle_user_activity() }
                else { self.controller.handle_user_inactivity(); Ok(()) }
            },
            BacklightMessage::UserActivity => self.controller.handle_user_activity(),
            BacklightMessage::UserInactivity => { self.controller.handle_user_inactivity(); Ok(()) },
            BacklightMessage::UpdateExistingDevices(ids) => {
                for id in ids { self.controller.on_input_device_added(id)?; }
                Ok(())
            }
        }
    }
}

impl KeyboardBacklightController {
    fn on_interactive_changed(self: &Arc<Self>, interactive: bool) -> Result<(), CallbackFailure> {
        match self.handler.typed(Arc::new(BacklightMessageDispatcher { controller: self.clone() }))
            .send(BacklightMessage::InteractiveStateChanged(interactive),
                MessageOptions { what: 6, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // Original ignores false.
            Err(HandlerError::CallbackFailed(cause)) => Err(cause),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn notify_user_activity(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        match self.handler.typed(Arc::new(BacklightMessageDispatcher { controller: self.clone() }))
            .send(BacklightMessage::UserActivity, MessageOptions { what: 4, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // Original ignores false.
            Err(HandlerError::CallbackFailed(cause)) => Err(cause),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    fn handle_user_activity(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        if !self.is_interactive.load(Ordering::Relaxed) { return Ok(()); }
        if !self.is_backlight_on.load(Ordering::Relaxed) {
            self.is_backlight_on.store(true, Ordering::Relaxed);
            self.update_activity_backlights();
        }
        self.handler.remove_messages(5);
        let when = native_framework::native_handler_runtime::uptime_millis().wrapping_add(30_000);
        match self.handler.typed(Arc::new(BacklightMessageDispatcher { controller: self.clone() }))
            .send_at_time(BacklightMessage::UserInactivity, when,
                MessageOptions { what: 5, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(cause)) => Err(cause),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    fn handle_user_inactivity(&self) {
        if self.is_backlight_on.load(Ordering::Relaxed) {
            self.is_backlight_on.store(false, Ordering::Relaxed);
            self.update_activity_backlights();
        }
    }
    fn update_activity_backlights(&self) {
        let mut index = 0;
        loop {
            // SparseArray is read again at the original next position. No native
            // storage guard crosses the InputReader light operation.
            let entry = { let states = self.keyboard_backlights.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
                states.iter().nth(index).map(|(id, state)|
                    (*id, state.light.id, state.brightness_level.load(Ordering::Relaxed))) };
            let Some((id, light, level)) = entry else { break; };
            self.update_backlight_state(id, light, level);
            index += 1;
        }
    }

    fn update_backlight_state(&self, id: i32, light_id: i32, level: usize) {
        // Retain the exact state obtained by the original updateBacklightState lookup.
        // A concurrent map replacement must not receive this older operation's level.
        let state = self.keyboard_backlights.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).get(&id).cloned();
        let Some(state) = state else { return; };
        let color = if self.is_backlight_on.load(Ordering::Relaxed) {
            BRIGHTNESS_VALUE_FOR_LEVEL[level] << 24
        } else { 0 };
        self.native.set_light_color(id, light_id, color);
        state.brightness_level.store(level, Ordering::Relaxed);
        // AOSP notifies every registered listener even for isTriggeredByKeyPress=false.
        // This owner has no connected registration producer; that API remains unpaired.
    }

    // systemRunning obtains one Context-cached InputManager, registers this same controller,
    // queues the initial IDs on its own synchronous Handler, then starts the UEvent observer.
    // A failure retains any preceding registration/message exactly as Java does.
    fn system_running(self: &Arc<Self>) -> Result<UEventObserver, CallbackFailure> {
        let manager = self.context.input_manager().map_err(backlight_input_error)?;
        manager.register_input_device_listener(
            Arc::clone(self) as Arc<dyn InputDeviceListener>, Some(&self.handler))
            .map_err(backlight_input_error)?;
        let retired = self.registered_manager.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).replace(manager.clone());
        drop(retired);
        let ids = manager.input_device_ids().map_err(backlight_input_error)?;
        let dispatcher = Arc::new(BacklightMessageDispatcher { controller: Arc::clone(self) });
        match self.handler.typed(dispatcher).send(
            BacklightMessage::UpdateExistingDevices(ids),
            MessageOptions { what: 1, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => {}, // Java ignores sendMessage(false).
            Err(HandlerError::CallbackFailed(original)) => return Err(original),
            Err(error) => return Err(CallbackFailure::new(error)),
        }
        let controller = Arc::downgrade(self);
        let observer = UEventObserver::new(move || controller.upgrade(), |controller, event| {
            controller.on_keyboard_backlight_uevent(event); Ok(())
        });
        observer.start_observing(UEVENT_KEYBOARD_BACKLIGHT_TAG)?;
        Ok(observer)
    }

    fn detach(self: &Arc<Self>) {
        let manager = self.registered_manager.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).take();
        if let Some(manager) = manager {
            let listener = Arc::clone(self) as Arc<dyn InputDeviceListener>;
            manager.unregister_input_device_listener(&listener);
        }
        // Only the existing abnormal shutdown calls detach; normal lifetime is unchanged.
        for what in [1, 4, 5, 6] { self.handler.remove_messages(what); }
    }

    fn on_keyboard_backlight_uevent(&self, event: &UEvent) {
        let action = event.get("ACTION").map_or(false, |value| value.eq_ignore_ascii_case("ADD"));
        let subsystem = event.get("SUBSYSTEM")
            .map_or(false, |value| value.eq_ignore_ascii_case("LEDS"));
        if !action || !subsystem { return; }
        let Some(path) = event.get("DEVPATH") else { return; };
        let Some((parent, node)) = path.rsplit_once('/') else { return; };
        if parent.ends_with("leds") && node.contains(UEVENT_KEYBOARD_BACKLIGHT_TAG)
            && parent.rfind('/').is_some() {
            self.native.sysfs_node_changed(&format!("/sys{path}"));
        }
    }

    fn on_device_changed(&self, id: i32) -> Result<(), CallbackFailure> {
        let manager = self.context.input_manager().map_err(backlight_callback_error)?;
        let Some(device) = manager.input_device(id).map_err(backlight_callback_error)?
            else { return Ok(()); };
        let mut keyboard_light = None;
        for light in manager.input_device_lights(id).map_err(backlight_callback_error)? {
            let light = light.ok_or_else(|| backlight_callback_error(
                "InputDeviceLightsManager.getLights returned a null Light"))?;
            if light.kind == LIGHT_TYPE_KEYBOARD_BACKLIGHT
                && light.capabilities & LIGHT_CAPABILITY_BRIGHTNESS != 0 {
                keyboard_light = Some(light);
                break;
            }
        }
        let mut states = self.keyboard_backlights.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(light) = keyboard_light else {
            let retired = states.remove(&id);
            drop(states);
            drop(retired);
            return Ok(());
        };
        if states.get(&id).map_or(false, |state| state.light.id == light.id) {
            return Ok(());
        }
        let light_id = light.id;
        let retired = states.insert(id, Arc::new(KeyboardBacklightState {
            light, brightness_level: AtomicUsize::new(0),
        }));
        drop(states);
        drop(retired);
        let descriptor = device.descriptor_utf16().ok_or_else(|| backlight_callback_error(
            "InputDevice.getDescriptor returned null"))?;
        let descriptor = String::from_utf16(&descriptor).map_err(backlight_callback_error)?;
        let stored = self.data_store.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_keyboard_backlight_brightness(&descriptor, light_id)
            .map_err(backlight_callback_error)?;
        if let Some(stored) = stored {
            let brightness = stored.clamp(0, 255);
            let level = BRIGHTNESS_VALUE_FOR_LEVEL.binary_search(&brightness)
                .unwrap_or_else(|index| index).min(10);
            // The same original updateBacklightState prefix also applies during restore,
            // including the native zero-color call while mIsBacklightOn is false.
            self.update_backlight_state(id, light_id, level);
        }
        Ok(())
    }
}

// Preserve the original local Binder Throwable and its canonical CF at this startup edge.
fn backlight_input_error(error: native_framework::native_input_manager_global_client::Error) -> CallbackFailure {
    match error {
        native_framework::native_input_manager_global_client::Error::Binder(status) =>
            native_framework::native_binder_death::failure::status_to_callback_failure(status),
        error => CallbackFailure::new(error),
    }
}
fn backlight_callback_error(error: impl std::fmt::Display) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, error.to_string()))
}

impl InputDeviceListener for KeyboardBacklightController {
    fn on_input_device_added(&self, id: i32) -> Result<(), CallbackFailure> {
        self.on_device_changed(id)
    }
    fn on_input_device_removed(&self, id: i32) -> Result<(), CallbackFailure> {
        let retired = self.keyboard_backlights.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).remove(&id);
        drop(retired);
        Ok(())
    }
    fn on_input_device_changed(&self, id: i32) -> Result<(), CallbackFailure> {
        self.on_device_changed(id)
    }
}

#[allow(dead_code)]
enum BacklightController {
    Enabled(Arc<KeyboardBacklightController>),
    // AOSP's anonymous no-op interface is selected only by the original property flag.
    Disabled,
}

#[allow(dead_code)]
struct KeyRemapper {
    context: NativeApplicationContext,
    native: Arc<NativeInputManagerOwner>,
    data_store: Arc<Mutex<PersistentDataStore>>,
    handler: Handler,
    settings: Mutex<Option<NativeInputSettingsClient>>,
    registered_manager: Mutex<Option<NativeContextInputManager>>,
}

enum KeyRemapperMessage { UpdateExistingDevices(Vec<i32>) }

struct KeyRemapperMessageDispatcher { controller: Arc<KeyRemapper> }
impl TypedEventDispatcher<KeyRemapperMessage> for KeyRemapperMessageDispatcher {
    fn dispatch(&self, event: KeyRemapperMessage) {
        self.try_dispatch(event).expect("KeyRemapper Handler callback failed");
    }

    fn try_dispatch(&self, event: KeyRemapperMessage) -> Result<(), CallbackFailure> {
        match event {
            KeyRemapperMessage::UpdateExistingDevices(ids) => {
                for id in ids { self.controller.on_input_device_added(id)?; }
                Ok(())
            }
        }
    }
}

impl KeyRemapper {
    fn system_running(self: &Arc<Self>, settings: &NativeInputSettingsClient)
        -> Result<(), String> {
        let manager = self.context.input_manager().map_err(|error| error.to_string())?;
        *self.settings.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(settings.clone());
        manager.register_input_device_listener(
            Arc::clone(self) as Arc<dyn InputDeviceListener>, Some(&self.handler))
            .map_err(|error| error.to_string())?;
        *self.registered_manager.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(manager.clone());
        let ids = manager.input_device_ids().map_err(|error| error.to_string())?;
        let dispatcher = Arc::new(KeyRemapperMessageDispatcher { controller: Arc::clone(self) });
        match self.handler.typed(dispatcher).send(
            KeyRemapperMessage::UpdateExistingDevices(ids),
            MessageOptions { what: 1, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }

    fn detach(self: &Arc<Self>) {
        if let Some(manager) = self.registered_manager.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).take() {
            let listener = Arc::clone(self) as Arc<dyn InputDeviceListener>;
            manager.unregister_input_device_listener(&listener);
        }
        self.handler.remove_messages(1);
        *self.settings.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }
}

impl InputDeviceListener for KeyRemapper {
    fn on_input_device_added(&self, id: i32) -> Result<(), CallbackFailure> {
        let settings = self.settings.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(|| backlight_callback_error("KeyRemapper settings Context is missing"))?;
        if !settings.new_keyboard_modifier_key_enabled().map_err(backlight_callback_error)? {
            return Ok(());
        }
        let manager = self.context.input_manager().map_err(backlight_callback_error)?;
        let Some(device) = manager.input_device(id).map_err(backlight_callback_error)?
            else { return Ok(()); };
        if device.is_virtual() || !device.is_full_keyboard() { return Ok(()); }
        // getKeyRemapping() calls supportRemapping() again after the device query; this
        // remains a second live FeatureFlagUtils read rather than a reused first result.
        if !settings.new_keyboard_modifier_key_enabled().map_err(backlight_callback_error)? {
            return Ok(());
        }
        let remapping = self.data_store.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_key_remapping().map_err(backlight_callback_error)?;
        for (from, to) in remapping {
            self.native.add_key_remapping(id, from, to);
        }
        Ok(())
    }

    fn on_input_device_removed(&self, _id: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_input_device_changed(&self, _id: i32) -> Result<(), CallbackFailure> { Ok(()) }
}

enum InputMessage {
    ReloadDeviceAliases,
    PointerDisplayChanged { display: i32, x: f32, y: f32 },
}

struct InputMessageDispatcher {
    // Java InputManagerHandler is an inner class retaining its InputManagerService.
    service: Arc<InputManagerService>,
}

impl TypedEventDispatcher<InputMessage> for InputMessageDispatcher {
    fn dispatch(&self, event: InputMessage) {
        match event {
            InputMessage::ReloadDeviceAliases => self.service.reload_device_aliases(),
            InputMessage::PointerDisplayChanged { display, x, y } => {
                if let Err(error) = self.service.handle_pointer_display_changed(display, x, y) {
                    native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                        "InputManager", &format!("Pointer display callback failed: {error}"));
                }
            }
        }
    }
}

struct AliasChangedReceiver {
    // The anonymous Java BroadcastReceiver captures the same outer service strongly.
    service: Arc<InputManagerService>,
}

impl NativeBroadcastReceiver for AliasChangedReceiver {
    fn on_receive(&mut self, _delivery: &BroadcastDelivery,
        _result: &mut BroadcastPendingResult) -> Result<(), ReceiverCallbackError> {
        self.service.reload_device_aliases();
        Ok(())
    }
}

enum InitialPrivacyError {
    NullService(Status),
    Toggle(CallError),
}

impl std::fmt::Display for InitialPrivacyError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NullService(error) => error.fmt(formatter),
            Self::Toggle(error) => error.fmt(formatter),
        }
    }
}

impl std::fmt::Debug for InitialPrivacyError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, formatter)
    }
}

impl std::error::Error for InitialPrivacyError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::NullService(error) => Some(error),
            Self::Toggle(error) => Some(error),
        }
    }
}

/// InputManagerService state. Its LocalService publishes at the original constructor tail;
/// Binder publication, WMS callbacks and Input.start remain later distinct slots.
#[allow(dead_code)]
pub struct InputManagerService {
    context: NativeApplicationContext,
    handler: Handler,
    associations: Arc<InputAssociations>,
    data_store: Arc<Mutex<PersistentDataStore>>,
    native: Arc<NativeInputManagerOwner>,
    display_manager_internal: Mutex<Option<DisplayManagerInternal>>,
    lid_switch_monitor: Monitor,
    input_filter_monitor: Monitor,
    input_monitors_monitor: Monitor,
    // Original mInputMonitors keys retain the actual channel Binders; the short
    // data borrow never spans construction, callbacks, native removal or Drop.
    input_monitors: Mutex<Vec<(Option<SpIBinder>, Arc<MonitorRecord>)>>,
    additional_display_input_properties_monitor: Monitor,
    pointer_display_state: Mutex<PointerDisplayState>,
    // The original mFocusEventDebugViewLock guards this strong View identity and is also
    // used by interceptKeyBeforeQueueing. The current product's false/null branch returns
    // before any WindowManager lookup; creating/attaching a true-path View remains WIP.
    focus_event_debug_view_monitor: Monitor,
    focus_event_debug_view: Mutex<Option<native_framework::native_application_abi::LocalFieldValue>>,
    lid_callbacks: Mutex<LidCallbacksState>,
    wired_accessory_callbacks: Mutex<Option<Arc<dyn WiredAccessoryCallbacks>>>,
    input_devices: Mutex<InputDevicesState>,
    // Java mTempInputDevicesChangedListenersToNotify is a retained Handler-thread field.
    // In particular, an unchecked local listener failure leaves entries until the next message.
    temp_input_devices_changed_listeners: Mutex<Vec<Arc<InputDevicesChangedListenerRecord>>>,
    binder: Mutex<Option<SpIBinder>>,
    settings_observer: Arc<InputSettingsObserver>,
    // LoadedApk retains each successful anonymous receiver identity, including after a
    // later systemRunning failure. A retry must not silently replace an earlier registration.
    alias_changed_receivers: Mutex<Vec<NativeRegisteredReceiver>>,
    // The original observer is a local Java object. Native holds its base explicitly here;
    // its inward weak binding avoids a permanent controller cycle. Event selection retains
    // the complete same controller through the original full callback batch.
    backlight_uevent_observers: Mutex<Vec<UEventObserver>>,
    keyboard_layouts: Arc<KeyboardLayoutManager>,
    battery: Arc<BatteryController>,
    battery_listener: Arc<BatteryInputDeviceListener>,
    battery_registered_manager: Mutex<Option<NativeContextInputManager>>,
    backlight: BacklightController,
    key_remapper: Arc<KeyRemapper>,
    use_dev_input_event_for_audio_jack: bool,
    double_touch_gesture_enable_file: Option<String>,
    velocity_tracker_strategy: Option<String>,
}

impl InputManagerService {
    pub(in crate::native_input_configuration) fn dump_input_state(&self, mut file: &std::fs::File) -> Result<(), binder::StatusCode> {
        use std::io::Write;
        use binder::StatusCode;
        if self.context.check_calling_or_self_permission("android.permission.DUMP")
            .map_err(|_| StatusCode::FAILED_TRANSACTION)? != 0 {
            let pid = binder::ThreadState::get_calling_pid();
            let uid = binder::ThreadState::get_calling_uid();
            return writeln!(file, "Permission Denial: can't dump InputManager from from pid={pid}, uid={uid} due to missing android.permission.DUMP permission")
                .map_err(|_| StatusCode::FAILED_TRANSACTION);
        }
        writeln!(file, "INPUT MANAGER (dumpsys input)\n").map_err(|_| StatusCode::FAILED_TRANSACTION)?;
        self.native.dump(file)
    }

    /// Original synchronous LocalService ordering; only KBC posts onto its own Handler.
    pub(crate) fn set_interactive(&self, interactive: bool) -> Result<(), CallbackFailure> {
        self.native.set_interactive(interactive);
        self.battery.on_interactive_changed(interactive)?;
        match &self.backlight {
            BacklightController::Enabled(controller) => controller.on_interactive_changed(interactive),
            BacklightController::Disabled => Ok(()),
        }
    }

    /// InputManagerInternal.notifyUserActivity delegates to the constructor-selected
    /// backlight implementation, preserving its original Handler and disabled branch.
    pub(crate) fn notify_user_activity(&self) -> Result<(), CallbackFailure> {
        match &self.backlight {
            BacklightController::Enabled(controller) => controller.notify_user_activity(),
            BacklightController::Disabled => Ok(()),
        }
    }

    /// Original InputManagerInternal LocalService delegates synchronously to this same KLM.
    pub fn on_input_method_subtype_changed_for_keyboard_layout_mapping(&self, user_id: i32,
        subtype_handle: Option<&Arc<InputMethodSubtypeHandle>>,
        subtype: Option<&Arc<InputMethodSubtype>>) -> Result<(), CallbackFailure> {
        self.keyboard_layouts.on_input_method_subtype_changed(user_id, subtype_handle, subtype)
    }
    /// InputManagerService.setInputDispatchMode delegates synchronously to its existing native
    /// InputDispatcher. WMS owns the enabled/frozen state and calls only when it changes.
    pub fn set_input_dispatch_mode(&self, enabled: bool, frozen: bool) {
        self.native.set_input_dispatch_mode(enabled, frozen);
    }

    /// Original local InputManagerService.setFocusedDisplay, without Binder or added policy.
    /// The exact 2026-10-07 authorization reaches the same mature InputDispatcher.
    pub fn set_focused_display(&self, display_id: i32) {
        self.native.set_focused_display(display_id);
    }
    /// Original synchronous local IMS operation, retaining the same immutable
    /// class/native handle through the mature Dispatcher's shared_ptr copy.
    pub fn set_focused_application(&self, display_id: i32,
        application: Option<&Arc<native_framework::native_input_application_handle::InputApplicationHandle>>)
        -> Result<(), CallbackFailure> {
        self.native.set_focused_application(display_id, application);
        Ok(())
    }
    pub fn set_system_ui_lights_out(&self, lights_out: bool) {
        self.native.set_system_ui_lights_out(lights_out);
    }

    /// WMS DisplayContent's constructor calls this same local InputManagerService with its
    /// explicit PID, UID and `hasPermission=true`; IMS delegates directly to the mature
    /// InputDispatcher and returns its bool, without a Binder transaction or a new check.
    pub fn set_in_touch_mode(&self, in_touch_mode: bool, pid: i32, uid: i32,
        has_permission: bool, display_id: i32) -> bool {
        self.native.set_in_touch_mode(in_touch_mode, pid, uid, has_permission, display_id)
    }

    /// IInputManager.getLights delegates directly to the one native InputReader, matching the
    /// Framework InputDeviceLightsManager branch rather than inferring lights from the Parcel.
    pub(in crate::native_input_configuration) fn get_lights(&self, device_id: i32) -> Vec<Light> {
        self.native.get_lights(device_id)
    }
    pub(in crate::native_input_configuration) fn is_input_device_enabled(&self, device_id: i32) -> bool {
        self.native.is_input_device_enabled(device_id)
    }
    /// Existing InputManagerService.getSwitchState used by its original WiredAccessory callback.
    /// The mature NativeInputManager retains the Reader's current switch-state authority.
    pub fn get_switch_state(&self, device_id: i32, source_mask: u32, switch_code: i32) -> i32 {
        self.native.get_switch_state(device_id, source_mask, switch_code)
    }

    /// InputManagerService.getKeyCodeState delegates to this instance's JNI InputReader.
    /// WMS.detectSafeMode supplies the original -1 device ID and source mask.
    pub fn get_key_code_state(&self, device_id: i32, source_mask: u32, key_code: i32) -> i32 {
        self.native.get_key_code_state(device_id, source_mask, key_code)
    }

    /// InputManagerService.getScanCodeState delegates to the same JNI InputReader.
    pub fn get_scan_code_state(&self, device_id: i32, source_mask: u32, scan_code: i32) -> i32 {
        self.native.get_scan_code_state(device_id, source_mask, scan_code)
    }

    /// Original local `monitorInput`: non-null name, non-negative display, then the ambient
    /// Binder calling PID and mature InputDispatcher monitor creation. The returned object
    /// owns the one client endpoint; WMS moves it into PointerEventDispatcher unchanged.
    pub fn monitor_input(&self, input_channel_name: Option<&str>, display_id: i32)
        -> Result<InputChannel, MonitorInputError> {
        let name = input_channel_name.ok_or(MonitorInputError::NullName)?;
        if display_id < 0 { return Err(MonitorInputError::InvalidDisplayId); }
        let calling_pid = BinderTransactionContext::capture().calling_pid();
        self.native.create_input_monitor(display_id, name, calling_pid).map_err(Into::into)
    }

    /// Original local createInputChannel passes the actual UTF-16 name to this
    /// service's NativeInputManager. WindowState supplies its original nonnull name.
    pub fn create_input_channel(&self, name: &[u16]) -> Result<InputChannel, CallbackFailure> {
        self.native.create_input_channel(name)
    }

    pub(crate) fn transfer_touch(&self, token: &binder::SpIBinder, display_id: i32) -> bool {
        self.native.transfer_touch(token, display_id)
    }

    fn check_calling_permission(&self, caller: &BinderTransactionContext, permission: &str,
        operation: &str, check_instrumentation_source: bool) -> Result<bool, CallbackFailure> {
        use native_framework::native_binder_death::failure::status_to_callback_failure;
        let pid = caller.calling_pid();
        let uid = caller.calling_uid() as i32;
        if pid == std::process::id() as i32 || self.context.check_calling_permission(permission)
            .map_err(status_to_callback_failure)? == 0 {
            return Ok(true);
        }
        if check_instrumentation_source {
            let am = ActivityManagerInternal::get()
                .ok_or_else(|| native_throwable_sdk::null_pointer_message(
                    Some(&"ActivityManagerInternal should not be null.".to_utf16_vec())))?;
            let source_uid = am.instrumentation_source_uid(uid);
            if source_uid != -1 {
                let _identity = BinderCallingIdentity::clear();
                if self.context.check_permission(Some(permission), -1, source_uid)
                    .map_err(status_to_callback_failure)? == 0 {
                    return Ok(true);
                }
            }
        }
        native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG,
            &format!("Permission Denial: {operation} from pid={pid}, uid={uid} requires {permission}"));
        Ok(false)
    }

    pub(in crate::native_input_configuration) fn inject_input_event_to_target(&self,
        event: Option<&dyn native_framework::native_input_event::InputEvent>, mode: i32, target_uid: i32)
        -> Result<bool, CallbackFailure> {
        let caller = BinderTransactionContext::capture();
        if !self.check_calling_permission(&caller, "android.permission.INJECT_EVENTS",
            "injectInputEvent()", true)? {
            return Err(native_throwable_sdk::security_message(Some(
                &concat!("Injecting input events requires the caller (or the source of the ",
                    "instrumentation, if any) to have the INJECT_EVENTS permission.").to_utf16_vec())));
        }
        let event = event.ok_or_else(|| native_throwable_sdk::null_pointer_message(
            Some(&"event must not be null".to_utf16_vec())))?;
        if !matches!(mode, 0..=2) {
            return Err(native_throwable_sdk::illegal_argument_message(Some(&"mode is invalid".to_utf16_vec())));
        }
        let result = {
            let _identity = BinderCallingIdentity::clear();
            self.native.inject_input_event(event, target_uid, mode)?
        };
        let pid = caller.calling_pid();
        match result {
            0 => Ok(true),
            1 if target_uid == -1 => Err(native_throwable_sdk::illegal_state_message(Some(
                &concat!("Injection should not result in TARGET_MISMATCH",
                    " when it is not targeted into to a specific uid.").to_utf16_vec()))),
            1 => Err(native_throwable_sdk::illegal_argument_message(Some(
                &format!("Targeted input event injection from pid {pid} was not directed at a window owned by uid {target_uid}.")
                    .to_utf16_vec()))),
            3 => {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG,
                    &format!("Input event injection from pid {pid} timed out."));
                Ok(false)
            }
            _ => {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG,
                    &format!("Input event injection from pid {pid} failed."));
                Ok(false)
            }
        }
    }

    /// Original IInputManager monitorGestureInput. Permission is checked before
    /// names/tokens/display; the original calling pid/uid are captured before
    /// the identity clearance that surrounds the WMS, channel and host calls.
    pub(in crate::native_input_configuration) fn monitor_gesture_input(self: &Arc<Self>, token: Option<SpIBinder>,
        requested_name: Option<&[u16]>, display_id: i32)
        -> Result<Option<Arc<InputMonitor>>, CallbackFailure> {
        let caller = BinderTransactionContext::capture();
        let pid = caller.calling_pid();
        let uid = caller.calling_uid() as i32;
        if !self.check_calling_permission(&caller, "android.permission.MONITOR_INPUT",
            "monitorGestureInput()", false)? {
            return Err(native_throwable_sdk::security_message(
                Some(&"Requires MONITOR_INPUT permission".to_utf16_vec())));
        }
        let requested_name = requested_name.ok_or_else(|| native_throwable_sdk::null_pointer_message(
            Some(&"name must not be null.".to_utf16_vec())))?;
        let token = token.ok_or_else(|| native_throwable_sdk::null_pointer_message(
            Some(&"token must not be null.".to_utf16_vec())))?;
        if display_id < 0 {
            return Err(native_throwable_sdk::illegal_argument_message(
                Some(&"displayId must >= 0.".to_utf16_vec())));
        }
        let mut name = "[Gesture Monitor] ".to_utf16_vec();
        name.extend_from_slice(requested_name);
        let _identity = BinderCallingIdentity::clear();
        let callbacks = self.lid_callbacks.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).window_manager.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let surface = callbacks.create_surface_for_gesture_monitor(&name, display_id)?
            .ok_or_else(|| native_throwable_sdk::illegal_argument_message(Some(&
                format!("Could not create gesture monitor surface on display: {display_id}")
                    .to_utf16_vec())))?;
        let channel = self.create_spy_window_gesture_monitor(token, &name,
            surface.clone(), display_id, pid, uid)?;
        // Original nullable internal creation is dereferenced for getToken
        // before the InputMonitor constructor. A dead client is not successful
        // absence and not an additional rollback branch.
        let channel = channel.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let host = super::gesture_monitor::host(self.clone(), channel.token());
        let surface_copy = SurfaceControl::copy_of(&surface, "IMS.monitorGestureInput")?;
        InputMonitor::new(Some(channel), Some(host), Some(surface_copy)).map(Some)
    }

    fn create_spy_window_gesture_monitor(self: &Arc<Self>, token: SpIBinder, name: &[u16],
        surface: Arc<SurfaceControl>, display_id: i32, pid: i32, uid: i32)
        -> Result<Option<Arc<InputChannel>>, CallbackFailure> {
        let channel = Arc::new(self.create_input_channel(name)?);
        let death = MonitorDeath::new(self, channel.clone());
        if let Err(failure) = death.link(&token) {
            let status = failure.original_link_exception_status();
            if native_framework::native_binder_death::is_remote_aidl_exception_status(&status) {
                let mut message = "Client died before '".to_utf16_vec();
                message.extend_from_slice(name);
                message.extend("' could be created.".encode_utf16());
                native_framework::native_log_output::record_utf16(
                    native_framework::native_log_output::SYSTEM, 4,
                    &TAG.to_utf16_vec(), &message);
                return Ok(None);
            }
            return Err(native_framework::native_binder_death::failure::status_to_callback_failure(status));
        }
        let retired = {
            let _monitor = self.input_monitors_monitor.enter();
            // Java evaluates getToken and the GestureMonitorSpyWindow ctor
            // while holding this original map monitor, before committing put.
            let key = channel.token();
            let window = GestureMonitorSpyWindow::new(token, name, display_id,
                pid, uid, surface, channel.clone())?;
            let record = Arc::new(MonitorRecord { window, _death: death });
            let mut map = self.input_monitors.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match map.iter().position(|(candidate, _)| same_monitor_token(candidate.as_ref(), key.as_ref())) {
                Some(index) => Some(std::mem::replace(&mut map[index].1, record)),
                None => { map.push((key, record)); None },
            }
        };
        drop(retired);
        let output = Arc::new(InputChannel::new_uninitialized());
        channel.copy_to(Some(&output))?;
        Ok(Some(output))
    }

    pub(super) fn remove_spy_window_gesture_monitor(&self, token: Option<&SpIBinder>)
        -> Result<(), CallbackFailure> {
        let monitor = {
            let _monitor = self.input_monitors_monitor.enter();
            let mut map = self.input_monitors.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            map.iter().position(|(candidate, _)| same_monitor_token(candidate.as_ref(), token))
                .map(|index| map.remove(index).1)
        };
        // Original removal is unconditional, including a absent map entry.
        self.remove_input_channel(token)?;
        if let Some(monitor) = monitor { monitor.window.remove()?; }
        Ok(())
    }

    pub(super) fn pilfer_monitor_pointers(&self, token: Option<&SpIBinder>) {
        self.native.pilfer_pointers(token);
    }

    /// Original removeInputChannel, including Objects.requireNonNull and JNI's
    /// OK/BAD_VALUE selection. Other native statuses produce the original RuntimeException.
    pub fn remove_input_channel(&self, connection_token: Option<&binder::SpIBinder>)
        -> Result<(), CallbackFailure> {
        let token = connection_token.ok_or_else(|| native_throwable_sdk::null_pointer_message(
            Some(&"connectionToken must not be null".to_utf16_vec())))?;
        let status = self.native.remove_input_channel(token);
        if status == 0 || status == binder::StatusCode::BAD_VALUE as i32 { return Ok(()); }
        Err(native_throwable_sdk::runtime_exception_message(Some(&
            format!("Failed to remove input channel.  status={status}").to_utf16_vec())))
    }

    /// Original systemRunning order. Earlier state/registrations remain committed
    /// on a later failure; conditional unfinished device paths retain explicit errors.
    pub fn system_running(self: &Arc<Self>,
        thread: &NativeSystemActivityThread,
        deep_press_enabled: Arc<dyn Fn() -> Result<bool, String> + Send + Sync>)
        -> Result<(), CallbackFailure> {
        let previous = {
            let mut slot = self.display_manager_internal.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut *slot, DisplayManagerInternal::get())
        };
        drop(previous);
        let settings = NativeInputSettingsClient::from_resolver(
            self.context.content_resolver().map_err(backlight_callback_error)?);
        self.settings_observer.register_and_update(thread, settings.clone(), deep_press_enabled).map_err(backlight_callback_error)?;
        self.system_running_report_initial_lid_state()?;
        self.system_running_apply_initial_privacy().map_err(CallbackFailure::new)?;
        self.system_running_register_alias_receiver(thread).map_err(backlight_callback_error)?;
        self.system_running_notify_wired_accessory_ready()?;
        self.keyboard_layouts.system_running(thread).map_err(backlight_callback_error)?;
        self.system_running_battery().map_err(backlight_callback_error)?;
        self.system_running_backlight()?;
        self.system_running_key_remapper(&settings).map_err(backlight_callback_error)?;
        self.system_running_apply_stylus_pointer_icon().map_err(backlight_callback_error)
    }

    pub(in crate::native_input_configuration) fn is_system_ready(&self) -> bool {
        self.lid_callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner).system_ready
    }

    pub(in crate::native_input_configuration) fn update_focus_event_debug_view_enabled(&self, enabled: bool)
        -> Result<(), String> {
        let _guard = self.focus_event_debug_view_monitor.enter();
        let has_view = self.focus_event_debug_view.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).is_some();
        if enabled == has_view {
            // API-34 returns under mFocusEventDebugViewLock, without obtaining WM, when
            // the requested state already matches the retained View identity.
            return Ok(());
        }
        Err(format!("Input FocusEventDebugView updateShowKeyPresses({enabled}) requires the original View and WindowManager consumer"))
    }

    /// Sets mSystemReady before the Reader query; a later callback failure intentionally
    /// leaves that original partial state true under the same lid-switch monitor.
    fn system_running_report_initial_lid_state(&self) -> Result<(), CallbackFailure> {
        let _lid = self.lid_switch_monitor.enter();
        self.lid_callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .system_ready = true;
        let lid_open = self.native.get_switch_state(-1, SOURCE_ANY, SW_LID) == KEY_STATE_UP;
        let mut index = 0;
        loop {
            // Java fetches each element from its live list while holding mLidSwitchLock.
            // A reentrant register/unregister can therefore change the next element.
            let callback = self.lid_callbacks.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .callbacks.get(index).cloned();
            let Some(callback) = callback else { break; };
            callback.notify_lid_switch_changed(0, lid_open)?;
            index += 1;
        }
        Ok(())
    }

    fn reload_device_aliases(&self) {
        // The Java DEBUG log is disabled in this product; its actual reached operation is
        // NativeInputManager's Reader Change::DEVICE_ALIAS refresh.
        self.native.reload_device_aliases();
    }

    /// The two initial hardware-toggle reads follow the lid notification and precede the
    /// Bluetooth alias registration. Each ON branch performs a fresh LocalServices lookup;
    /// a missing service is the original null dereference, not a successful absent toggle.
    fn set_sensor_privacy(&self, sensor: i32, enabled: bool)
        -> Result<(), InitialPrivacyError> {
        let local = SensorPrivacyManagerInternal::get().ok_or_else(|| {
            InitialPrivacyError::NullService(Status::new_exception_str(
                ExceptionCode::NULL_POINTER,
                Some("SensorPrivacyManagerInternal LocalService is null"),
            ))
        })?;
        local.set_physical_toggle_for_input(USER_CURRENT, sensor, enabled)
            .map_err(InitialPrivacyError::Toggle)
    }

    fn system_running_apply_initial_privacy(&self) -> Result<(), InitialPrivacyError> {
        for (switch, sensor) in [(14, SENSOR_MICROPHONE), (9, SENSOR_CAMERA)] {
            if self.native.get_switch_state(-1, SOURCE_ANY, switch) == SWITCH_STATE_ON {
                self.set_sensor_privacy(sensor, true)?;
            }
        }
        Ok(())
    }

    /// The original alias slot after initial lid/privacy checks.
    /// Register the $2 receiver on the already-owned Input Handler, retain that LoadedApk
    /// dispatcher, then enqueue MSG_RELOAD_DEVICE_ALIASES on that exact asynchronous Handler.
    /// A closed queue returns false from Java sendEmptyMessage and is ignored by the caller.
    fn system_running_register_alias_receiver(self: &Arc<Self>,
        thread: &NativeSystemActivityThread) -> Result<(), String> {
        let object = NativeBroadcastReceiverObject::new(Box::new(AliasChangedReceiver {
            service: Arc::clone(self),
        }));
        let receiver = thread.broadcast_receiver_in_context(
            &self.context, &object, Some(&self.handler)).map_err(|error| error.to_string())?;
        let mut filter = IntentFilter::default();
        filter.add_action(ACTION_ALIAS_CHANGED);
        let receiver_id = receiver_id_for_object(
            "com.android.server.input.InputManagerService$2", object.identity_hash_code());
        let _sticky = receiver.register_filter(ReceiverRegistrationSpec {
            filter,
            package_name: self.context.package_name(),
            feature_id: None,
            receiver_id: Some(receiver_id),
            required_permission: None,
            user_id: self.context.user_id() as i32,
            flags: 0,
        }).map_err(|error| error.to_string())?;
        self.alias_changed_receivers.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).push(receiver);
        let dispatcher = Arc::new(InputMessageDispatcher { service: Arc::clone(self) });
        let message = MessageOptions { what: MSG_RELOAD_DEVICE_ALIASES,
            ..MessageOptions::default() };
        match self.handler.typed(dispatcher).send(InputMessage::ReloadDeviceAliases, message) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }

    /// Original unsynchronized `mWiredAccessoryCallbacks` read at the next systemRunning slot.
    /// A callback failure keeps the already-registered alias receiver and enqueued reload.
    fn system_running_notify_wired_accessory_ready(&self) -> Result<(), CallbackFailure> {
        let callback = self.wired_accessory_callbacks.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(callback) = callback { callback.system_ready()?; }
        Ok(())
    }

    // The BatteryController field initializer already created its separate anonymous listener.
    // Java registers it on mHandler, then invokes each current ID synchronously on this caller
    // thread; a later failure retains the successful Global registration.
    #[allow(dead_code)]
    fn system_running_battery(&self) -> Result<(), String> {
        let manager = self.context.input_manager().map_err(|error| error.to_string())?;
        manager.register_input_device_listener(
            Arc::clone(&self.battery_listener) as Arc<dyn InputDeviceListener>,
            Some(&self.battery.handler)).map_err(|error| error.to_string())?;
        *self.battery_registered_manager.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(manager.clone());
        for id in manager.input_device_ids().map_err(|error| error.to_string())? {
            self.battery_listener.on_input_device_added(id).map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    // Called only after KeyboardLayoutManager and BatteryController have completed their own
    // original slots. Retaining the base here supplies the observer's explicit Native
    // strong reference without making controller -> observer -> controller a Rust Arc cycle.
    #[allow(dead_code)]
    fn system_running_backlight(&self) -> Result<(), CallbackFailure> {
        if let BacklightController::Enabled(controller) = &self.backlight {
            let observer = controller.system_running()?;
            self.backlight_uevent_observers.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).push(observer);
        }
        Ok(())
    }

    // The fourth controller runs after Backlight's observer registration. Both feature-flag
    // reads are deferred to its actual Handler callback, not cached at this startup slot.
    #[allow(dead_code)]
    fn system_running_key_remapper(&self, settings: &NativeInputSettingsClient)
        -> Result<(), String> {
        self.key_remapper.system_running(settings)
    }

    /// Explicit abnormal-shutdown cleanup, not a normal systemRunning step. Unregistering the
    /// original Global listener breaks its Context -> Global -> controller cycle, and stopping
    /// the match before dropping this handle prevents new UEvent callbacks during release.
    #[allow(dead_code)]
    pub fn detach_backlight_for_shutdown(&self) {
        let observers = std::mem::take(&mut *self.backlight_uevent_observers.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner));
        for observer in &observers { observer.stop_observing(); }
        drop(observers);
        if let BacklightController::Enabled(controller) = &self.backlight {
            controller.detach();
        }
    }

    /// Only explicit abnormal-shutdown cleanup, never part of normal systemRunning.
    #[allow(dead_code)]
    pub fn detach_key_remapper_for_shutdown(&self) {
        self.key_remapper.detach();
    }

    /// Only explicit abnormal-shutdown cleanup; the normal Java service never unregisters.
    #[allow(dead_code)]
    pub fn detach_battery_for_shutdown(&self) {
        if let Some(manager) = self.battery_registered_manager.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).take() {
            let listener = Arc::clone(&self.battery_listener) as Arc<dyn InputDeviceListener>;
            manager.unregister_input_device_listener(&listener);
        }
    }

    /// Only explicit abnormal-shutdown cleanup. Normal SystemServer retains the original
    /// package receiver and InputManagerGlobal listener for the service lifetime.
    #[allow(dead_code)]
    pub fn detach_keyboard_layouts_for_shutdown(&self) -> Result<(), String> {
        self.keyboard_layouts.detach()
    }

    // This is the original final systemRunning statement, deliberately called only after
    // all four controller systemRunning methods have actually completed. Returning the
    // method's later explicit gate does not move this Reader state mutation earlier.
    #[allow(dead_code)]
    fn system_running_apply_stylus_pointer_icon(&self) -> Result<(), String> {
        let input_manager = self.context.input_manager().map_err(|error| error.to_string())?;
        let enabled = input_manager.is_stylus_pointer_icon_enabled(
            resources::CONFIG_ENABLESTYLUSPOINTERICON)?;
        self.native.set_stylus_pointer_icon_enabled(enabled);
        Ok(())
    }

    /// SystemServer's non-Watch `setWiredAccessoryCallbacks(new WiredAccessoryManager(...))`
    /// retains the same object; construction failure leaves this field unchanged.
    pub fn set_wired_accessory_callbacks(&self, callback: Arc<dyn WiredAccessoryCallbacks>) {
        let previous = self.wired_accessory_callbacks.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).replace(callback);
        drop(previous);
    }

    /// Explicitly detaches the exact WAM callback registered by SystemServer teardown. A newer
    /// replacement must remain installed; releasing the old callback occurs outside the slot
    /// mutex because its last reference may reenter Input or unregister native observers.
    pub fn clear_wired_accessory_callbacks_if_same(&self,
        callback: &Arc<dyn WiredAccessoryCallbacks>) -> bool {
        let previous = {
            let mut slot = self.wired_accessory_callbacks.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let matches = slot.as_ref().map_or(false, |installed| {
                std::ptr::eq(Arc::as_ptr(installed).cast::<()>(),
                    Arc::as_ptr(callback).cast::<()>())
            });
            if matches { slot.take() } else { None }
        };
        let removed = previous.is_some();
        drop(previous);
        removed
    }

    pub(in crate::native_input_configuration) fn velocity_tracker_strategy(&self) -> Option<String> {
        self.velocity_tracker_strategy.clone()
    }

    /// Returns the one original IInputManager Binder identity for SystemServer's publication
    /// slot. This does not itself publish or start Input, and unsupported transactions remain
    /// explicit UNKNOWN_TRANSACTION until their actual consumers are translated.
    pub fn binder_handle(self: &Arc<Self>) -> SpIBinder {
        let mut slot = self.binder.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        slot.get_or_insert_with(|| super::binder_service::new(Arc::clone(self))).clone()
    }

    pub(in crate::native_input_configuration) fn register_input_devices_changed_listener(self: &Arc<Self>,
        listener: SpIBinder, calling_pid: i32) -> Result<(), Status> {
        let mut state = self.input_devices.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.listeners.contains_key(&calling_pid) {
            return Err(Status::new_exception_str(ExceptionCode::SECURITY,
                Some("The calling process has already registered an InputDevicesChangedListener.")));
        }
        let weak: Weak<Self> = Arc::downgrade(self);
        let death = BinderDeathRecipient::new(move |_| {
            if let Some(service) = weak.upgrade() {
                service.on_input_devices_changed_listener_died(calling_pid);
            }
            Ok(())
        });
        death.link(&listener).map_err(|error| {
            if error.is_remote_failure() {
                // Java catches RemoteException then throws an unencodable RuntimeException.
                // The original JavaBBinder fails this transaction, not ILLEGAL_STATE.
                Status::from(StatusCode::UNKNOWN_TRANSACTION)
            } else { error.original_link_exception_status() }
        })?;
        state.listeners.insert(calling_pid, Arc::new(InputDevicesChangedListenerRecord {
            pid: calling_pid, listener, _death: death,
        }));
        Ok(())
    }

    fn on_input_devices_changed_listener_died(&self, pid: i32) {
        self.input_devices.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .listeners.remove(&pid);
    }

    pub(in crate::native_input_configuration) fn input_device_ids(&self) -> Vec<i32> {
        let state = self.input_devices.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.current.as_ref().map_or_else(Vec::new, |snapshot|
            snapshot.id_generations().chunks_exact(2).map(|pair| pair[0]).collect())
    }

    pub(in crate::native_input_configuration) fn input_device_snapshot(&self) -> Option<Arc<NativeInputDevicesSnapshot>> {
        self.input_devices.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .current.clone()
    }

    /// Returns the current mInputDevices array identity, without holding the Input lock while
    /// WMS walks the devices. An empty array is the original field initializer, not a guessed
    /// absence of physical hardware.
    pub fn get_input_devices(&self) -> Arc<Vec<Arc<InputDevice>>> {
        self.input_devices.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .devices.clone()
    }

    /// JNI nativeCanDispatchToDisplay delegates to the current mature InputReader.
    pub fn can_dispatch_to_display(&self, device_id: i32, display_id: i32) -> bool {
        self.native.can_dispatch_to_display(device_id, display_id)
    }

    /// Called synchronously from InputReader's generation-change path. The old array is
    /// captured by the first pending message; repeated changes coalesce until the existing
    /// async InputManagerHandler delivers it. The new complete array is assigned after posting.
    pub(in crate::native_input_configuration) fn notify_input_devices_changed(self: &Arc<Self>,
        snapshot: NativeInputDevicesSnapshot) -> Result<(), CallbackFailure> {
        let devices = snapshot.devices()?;
        let mut state = self.input_devices.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !state.pending {
            state.pending = true;
            let old = state.current.clone();
            let service = Arc::clone(self);
            let posted = HandlerExecutor::new(&self.handler).execute_fallible(move || {
                service.deliver_input_devices_changed(old)
            });
            match posted {
                // Handler.sendMessage returns false after queue quit. Java ignores this
                // boolean and still updates mInputDevices while mPending remains true.
                Ok(()) | Err(HandlerError::QueueClosed) => {},
                Err(HandlerError::CallbackFailed(error)) => return Err(error),
                Err(error) => return Err(CallbackFailure::new(error)),
            }
        }
        state.current = Some(Arc::new(snapshot));
        state.devices = devices;
        Ok(())
    }

    fn deliver_input_devices_changed(&self, _old: Option<Arc<NativeInputDevicesSnapshot>>)
        -> Result<(), CallbackFailure> {
        // Original Handler method clears the previous temporary list before checking pending.
        // Release records after dropping this extra data lock: a last Binder/death-recipient
        // reference can call back into InputService while it is destroyed.
        let stale = {
            let mut temporary = self.temp_input_devices_changed_listeners.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::take(&mut *temporary)
        };
        drop(stale);
        let (listeners, ids_and_generations) = {
            let mut state = self.input_devices.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !state.pending { return Ok(()); }
            state.pending = false;
            let listeners = state.listeners.values().cloned().collect::<Vec<_>>();
            let ids = state.current.as_ref().map_or_else(Vec::new,
                |snapshot| snapshot.id_generations());
            (listeners, ids)
        };
        {
            let mut temporary = self.temp_input_devices_changed_listeners.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *temporary = listeners;
        }
        let count = self.temp_input_devices_changed_listeners.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in 0..count {
            let listener = self.temp_input_devices_changed_listeners.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)[index].clone();
            // An escaping non-RemoteException leaves the Handler's temporary list intact,
            // exactly until the next delivery starts. No callback runs under its data mutex.
            listener.notify(self, &ids_and_generations)?;
        }
        let delivered = {
            let mut temporary = self.temp_input_devices_changed_listeners.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::take(&mut *temporary)
        };
        drop(delivered);
        Ok(())
    }

    pub(in crate::native_input_configuration) fn intercept_key_before_queueing(
        &self, event: &native_framework::native_key_event::KeyEvent, policy_flags: u32,
    ) -> Result<Option<i32>, CallbackFailure> {
        self.window_manager_for_key_policy()?.intercept_key_before_queueing(event, policy_flags)
    }

    pub(in crate::native_input_configuration) fn intercept_key_before_dispatching(
        &self, token: Option<&SpIBinder>, event: &native_framework::native_key_event::KeyEvent,
        policy_flags: u32,
    ) -> Result<Option<i64>, CallbackFailure> {
        self.window_manager_for_key_policy()?.intercept_key_before_dispatching(
            token, event, policy_flags)
    }

    pub(in crate::native_input_configuration) fn dispatch_unhandled_key(
        &self, token: Option<&SpIBinder>, event: &native_framework::native_key_event::KeyEvent,
        policy_flags: u32,
    ) -> Result<UnhandledKey, CallbackFailure> {
        self.window_manager_for_key_policy()?.dispatch_unhandled_key(token, event, policy_flags)
    }

    fn window_manager_for_key_policy(&self) -> Result<Arc<dyn WindowManagerCallbacks>, CallbackFailure> {
        self.lid_callbacks.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).window_manager.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(in crate::native_input_configuration) fn notify_configuration_changed(&self, _when_nanos: i64)
        -> Result<(), CallbackFailure> {
        let callbacks = self.lid_callbacks.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).window_manager.clone()
            .ok_or_else(|| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "InputManagerService mWindowManagerCallbacks is null")))?;
        callbacks.notify_configuration_changed()
    }

    pub(in crate::native_input_configuration) fn notify_no_focused_window_anr(&self,
        application: Option<&Arc<native_framework::native_input_application_handle::InputApplicationHandle>>)
        -> Result<(), CallbackFailure> {
        let callback = self.lid_callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .window_manager.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        callback.notify_no_focused_window_anr(application)
    }
    pub(in crate::native_input_configuration) fn notify_window_unresponsive(&self, token: Option<&SpIBinder>, pid: Option<i32>,
        reason: Option<&[u16]>) -> Result<(), CallbackFailure> {
        let callback = self.lid_callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .window_manager.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        callback.notify_window_unresponsive(token, pid, reason)
    }
    pub(in crate::native_input_configuration) fn notify_window_responsive(&self, token: Option<&SpIBinder>, pid: Option<i32>)
        -> Result<(), CallbackFailure> {
        let callback = self.lid_callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .window_manager.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        callback.notify_window_responsive(token, pid)
    }

    pub(in crate::native_input_configuration) fn pointer_down_outside_focus(&self,token:Option<&SpIBinder>)->Result<(),CallbackFailure>{
        let callback=self.lid_callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .window_manager.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        callback.pointer_down_outside_focus(token)
    }

    pub(in crate::native_input_configuration) fn notify_focus_changed(&self, old: Option<&SpIBinder>, new: Option<&SpIBinder>)
        -> Result<(), CallbackFailure> {
        let callback = self.lid_callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .window_manager.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        callback.notify_focus_changed(old, new)
    }

    pub(in crate::native_input_configuration) fn intercept_motion_before_queueing_non_interactive(&self, display_id: i32,
        when_nanos: i64, policy_flags: u32) -> Result<i32, CallbackFailure> {
        let callback = self.lid_callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .window_manager.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        callback.intercept_motion_before_queueing_non_interactive(display_id, when_nanos, policy_flags)
    }

    pub(in crate::native_input_configuration) fn notify_input_channel_broken(&self, token: Option<&SpIBinder>)
        -> Result<(), CallbackFailure> {
        {
            // Original mInputMonitors monitor covers containsKey and the entire
            // reentrant removal. Only the field lookup holds the data mutex.
            let _monitor = self.input_monitors_monitor.enter();
            let contains = self.input_monitors.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter().any(|(candidate, _)| same_monitor_token(candidate.as_ref(), token));
            if contains {
                self.remove_spy_window_gesture_monitor(token)?;
            }
        }
        let callback = self.lid_callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .window_manager.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        callback.notify_input_channel_broken(token)
    }

    /// Reader's synchronous notifySwitch JNI callback. Java tests the branches in this order;
    /// an exception exits the callback and the native policy logs and clears it. The lid list is
    /// traversed under the original monitor, and its member is fetched on each iteration so a
    /// reentrant registration observes the same live list rather than a cloned snapshot.
    pub(in crate::native_input_configuration) fn notify_switch(&self, when_nanos: i64, values: u32, mask: u32)
        -> Result<(), CallbackFailure> {
        if mask & SW_LID_BIT != 0 {
            let lid_open = values & SW_LID_BIT == 0;
            let _lid = self.lid_switch_monitor.enter();
            let ready = self.lid_callbacks.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).system_ready;
            if ready {
                let mut index = 0;
                loop {
                    let callback = self.lid_callbacks.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .callbacks.get(index).cloned();
                    let Some(callback) = callback else { break; };
                    callback.notify_lid_switch_changed(when_nanos, lid_open)?;
                    index += 1;
                }
            }
        }
        if mask & SW_CAMERA_LENS_COVER_BIT != 0 {
            let covered = values & SW_CAMERA_LENS_COVER_BIT != 0;
            let callback = self.lid_callbacks.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).window_manager.clone()
                .ok_or_else(|| CallbackFailure::new(Status::new_exception_str(
                    ExceptionCode::NULL_POINTER,
                    Some("InputManagerService.mWindowManagerCallbacks is null"))))?;
            callback.notify_camera_lens_cover_switch_changed(when_nanos, covered)?;
            self.set_sensor_privacy(SENSOR_CAMERA, covered)
                .map_err(CallbackFailure::new)?;
        }
        if self.use_dev_input_event_for_audio_jack && mask & SW_JACK_BITS != 0 {
            let callback = self.wired_accessory_callbacks.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
                .ok_or_else(|| CallbackFailure::new(Status::new_exception_str(
                    ExceptionCode::NULL_POINTER,
                    Some("InputManagerService.mWiredAccessoryCallbacks is null"))))?;
            callback.notify_wired_accessory_changed(when_nanos, values, mask)?;
        }
        // These branches follow the wired-accessory notification in Java. Keep the
        // explicit failure until their Handler and AudioManager consumers are connected.
        let unsupported = if mask & SW_TABLET_MODE_BIT != 0 {
            Some("notifySwitch tablet-mode Handler consumer is not connected")
        } else if mask & SW_MUTE_DEVICE_BIT != 0 {
            Some("notifySwitch microphone AudioManager/SensorPrivacy consumers are not connected")
        } else { None };
        if let Some(reason) = unsupported {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other, reason)));
        }
        Ok(())
    }

    /// Original start: log, start the mature native Dispatcher/Reader, then register this
    /// very same InputManagerService instance as a Watchdog monitor. A native startup error
    /// leaves Watchdog unmodified and carries the JNI RuntimeException message.
    pub fn start(self: &Arc<Self>) -> Result<(), String> {
        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, TAG, "Starting input manager");
        self.native.start()?;
        let watchdog = crate::native_watchdog::Watchdog::process_shared()
            .map_err(|error| error.to_string())?;
        watchdog.add_monitor(self.clone());
        Ok(())
    }

    /// Original setWindowManagerCallbacks: unregister the prior callback, assign the new one,
    /// then register it under mLidSwitchLock. The phase-200 call precedes systemRunning, so no
    /// initial getSwitchState call is made at this point.
    pub fn set_window_manager_callbacks(&self, callbacks: Arc<dyn WindowManagerCallbacks>)
        -> Result<(), CallbackFailure> {
        let old = self.lid_callbacks.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).window_manager.clone();
        if let Some(old) = &old {
            let _lid = self.lid_switch_monitor.enter();
            self.lid_callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .callbacks.retain(|entry| !same_callback(entry, old));
        }
        let replaced = self.lid_callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .window_manager.replace(callbacks.clone());
        drop(replaced);
        let _lid = self.lid_switch_monitor.enter();
        let ready = {
            let mut state = self.lid_callbacks.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.callbacks.push(callbacks.clone());
            state.system_ready
        };
        if ready {
            // Java retains the callback before the live Reader query and invokes it while
            // holding mLidSwitchLock. KEY_STATE_UNKNOWN still means lidOpen=false.
            let lid_open = self.native.get_switch_state(-1, 0xffffff00, 0) == 0;
            callbacks.notify_lid_switch_changed(0, lid_open)?;
        }
        Ok(())
    }

    /// InputManagerInternal.LocalService.setDisplayViewports. The C++ owner copies the full
    /// viewport list into its original policy state and refreshes InputReader first. The
    /// WMS pointer-display query then happens outside the additional-properties monitor.
    pub(crate) fn set_display_viewports(&self, viewports: &[DisplayViewport])
        -> Result<(), CallbackFailure> {
        self.native.set_display_viewports(viewports);
        let callbacks = self.lid_callbacks.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .window_manager.clone().ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other,
                    "InputManagerService mWindowManagerCallbacks is null for viewports")))?;
        let pointer_display_id = callbacks.get_pointer_display_id()?;
        let _monitor = self.additional_display_input_properties_monitor.enter();
        let mut state = self.pointer_display_state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.overridden_id == -1 && state.requested_id != pointer_display_id {
            state.requested_id = pointer_display_id;
            self.native.set_pointer_display_id(pointer_display_id);
            // The original mAdditionalDisplayInputProperties map is still empty in this
            // startup prefix. Its default visibility/acceleration equal the current defaults,
            // so applyAdditionalDisplayInputPropertiesLocked does not enter either native setter.
        }
        Ok(())
    }

    pub(super) fn pointer_window_manager(&self) -> Result<Arc<dyn WindowManagerCallbacks>, CallbackFailure> {
        self.lid_callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner).window_manager
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(super) fn post_pointer_display_changed(self: &Arc<Self>, display: i32, x: f32, y: f32)
        -> Result<(), CallbackFailure> {
        let dispatcher = Arc::new(InputMessageDispatcher { service: self.clone() });
        let options = MessageOptions { what: 4, ..MessageOptions::default() };
        match self.handler.typed(dispatcher).send(InputMessage::PointerDisplayChanged { display, x, y }, options) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn handle_pointer_display_changed(&self, display: i32, x: f32, y: f32) -> Result<(), CallbackFailure> {
        {
            let monitor = self.additional_display_input_properties_monitor.enter();
            self.pointer_display_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .acknowledged_id = display;
            monitor.notify_all();
        }
        self.pointer_window_manager()?.notify_pointer_display_changed(display, x, y)
    }

    pub(super) fn set_pointer_icon_type(&self, icon: i32) -> binder::Result<()> {
        if icon == -1 {
            return Err(binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_ARGUMENT,
                Some("Use setCustomPointerIcon to set custom pointers")));
        }
        let _monitor = self.additional_display_input_properties_monitor.enter();
        let icon_type = {
            let mut state = self.pointer_display_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.icon_type = icon;
            state.icon_type
        };
        // The applied per-display properties are still the original default (pointer visible).
        self.native.set_pointer_icon_type(icon_type);
        Ok(())
    }
    pub(crate) fn set_stylus_button_motion_events_enabled(&self, enabled: bool) {
        self.native.set_stylus_button_motion_events_enabled(enabled);
    }
    /// Empty config_doubleTouchGestureEnableFile is the original supported product short circuit.
    /// A nonempty path requires the shared FileWriter/StreamEncoder consumer, not a raw sysfs
    /// write or NativeInputManager policy mutation.
    pub(crate) fn set_pulse_gesture_enabled(&self, _enabled: bool) -> Result<(), CallbackFailure> {
        if self.double_touch_gesture_enable_file.is_none() { return Ok(()); }
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "InputManagerService.setPulseGestureEnabled nonempty FileWriter path is unfinished")))
    }
    /// InputReader's original synchronous policy callback reaches this same PDS monitor.
    pub(in crate::native_input_configuration) fn get_touch_calibration(&self, descriptor: &str, rotation: i32)
        -> Result<[f32; 6], String> {
        self.data_store.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_touch_calibration(descriptor, rotation)
    }
    /// Reached SystemServer constructor only; caller supplies its existing DisplayThread queue,
    /// ActivityThread core-settings query and process-shared DeviceConfig getter. No value is
    /// cached in place of those authorities. The latter getter is invoked at the original
    /// final constructor slot, not before InputReader's synchronous callback.
    pub fn construct(
        context: NativeApplicationContext,
        queue: MessageQueue,
        long_press_timeout: Arc<dyn Fn() -> Result<i32, CallbackFailure> + Send + Sync>,
        get_velocity_tracker_strategy: impl FnOnce() -> Result<Option<String>, String>,
    ) -> Result<Arc<Self>, String> {
        // Java class initialization precedes instance field initializers.
        let backlight_enabled = native_framework::native_system_properties::get_boolean(BACKLIGHT_PROPERTY, true)
            .map_err(|error| error.to_string())?;
        let data_store = Arc::new(Mutex::new(PersistentDataStore::new()?));
        let associations = Arc::new(InputAssociations::new(
            load_static_port_associations().map_err(|error| error.to_string())?));
        let handler = queue.create_handler(true, false); // InputManagerHandler is async.
        let native = Arc::new(NativeInputManagerOwner::construct(context.clone(),
            Arc::clone(&associations), queue.clone(), long_press_timeout)?);
        let settings_observer = InputSettingsObserver::new(context.clone(), handler.clone(),
            Arc::clone(&native));
        let _ = keyboard_layout_debug();
        let keyboard_layouts = Arc::new_cyclic(|same| KeyboardLayoutManager { same: same.clone(), context: context.clone(),
            native: Arc::clone(&native), data_store: Arc::clone(&data_store),
            handler: queue.create_handler(true, false),
            package_receivers: Mutex::new(Vec::new()),
            registered_manager: Mutex::new(None),
            keyboard_layout_cache: Mutex::new(BTreeMap::new()),
            current_package_name: Mutex::new(None),
            ime_info_lock: Monitor::new(),
            current_ime_info: Mutex::new(None),
            configured_keyboards: Mutex::new(BTreeMap::new()),
        });
        let battery = Arc::new(BatteryController { context: context.clone(), native: Arc::clone(&native),
            handler: queue.create_handler(false, false),
            bluetooth: LocalBluetoothBatteryManager { context: context.clone(),
                executor_handler: queue.create_handler(false, false) },
            lock: Monitor::new(),
            is_polling: AtomicBool::new(false), is_interactive: AtomicBool::new(true),
            monitored_device_ids: Mutex::new(BTreeSet::new()) });
        let battery_listener = Arc::new(BatteryInputDeviceListener {
            controller: Arc::clone(&battery),
        });
        let backlight = if backlight_enabled {
            BacklightController::Enabled(Arc::new(KeyboardBacklightController {
                context: context.clone(), native: Arc::clone(&native),
                data_store: Arc::clone(&data_store), handler: queue.create_handler(false, false),
                is_backlight_on: AtomicBool::new(false), is_interactive: AtomicBool::new(true),
                keyboard_backlights: Mutex::new(BTreeMap::new()),
                registered_manager: Mutex::new(None),
            }))
        } else { BacklightController::Disabled };
        let key_remapper = Arc::new(KeyRemapper { context: context.clone(),
            native: Arc::clone(&native), data_store: Arc::clone(&data_store),
            handler: queue.create_handler(false, false), settings: Mutex::new(None),
            registered_manager: Mutex::new(None) });

        let use_dev_input_event_for_audio_jack = context
            .context_boolean_classified(resources::CONFIG_USEDEVINPUTEVENTFORAUDIOJACK)
            .map_err(|error| error.to_string())?;
        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, TAG,
            &format!("Initializing input manager, mUseDevInputEventForAudioJack={use_dev_input_event_for_audio_jack}"));
        let gesture_path = context
            .context_string_classified(resources::CONFIG_DOUBLETOUCHGESTUREENABLEFILE)
            .map_err(|error| error.to_string())?;
        let double_touch_gesture_enable_file = (!gesture_path.is_empty()).then_some(gesture_path);
        let velocity_tracker_strategy = get_velocity_tracker_strategy()?;

        let service = Arc::new(Self { context, handler, associations, data_store, native,
            display_manager_internal: Mutex::new(None),
            lid_switch_monitor: Monitor::new(), input_filter_monitor: Monitor::new(),
            input_monitors_monitor: Monitor::new(),
            input_monitors: Mutex::new(Vec::new()),
            additional_display_input_properties_monitor: Monitor::new(),
            pointer_display_state: Mutex::new(PointerDisplayState::default()),
            focus_event_debug_view_monitor: Monitor::new(),
            focus_event_debug_view: Mutex::new(None),
            lid_callbacks: Mutex::new(LidCallbacksState::default()),
            wired_accessory_callbacks: Mutex::new(None),
            input_devices: Mutex::new(InputDevicesState::default()),
            temp_input_devices_changed_listeners: Mutex::new(Vec::new()),
            binder: Mutex::new(None),
            settings_observer,
            alias_changed_receivers: Mutex::new(Vec::new()),
            backlight_uevent_observers: Mutex::new(Vec::new()),
            keyboard_layouts, battery, battery_listener,
            battery_registered_manager: Mutex::new(None), backlight, key_remapper,
            use_dev_input_event_for_audio_jack, double_touch_gesture_enable_file,
            velocity_tracker_strategy });
        // Both strong references exist in API-34: NativeInputManager.mServiceObj and
        // InputSettingsObserver.mService. They are intentionally process-lifetime roots.
        service.native.retain_service(Arc::clone(&service))?;
        service.settings_observer.retain_service(Arc::clone(&service));
        // Injector.registerLocalService(new LocalService()) is the final constructor
        // effect, after DeviceConfig. A duplicate entry is not silently replaced.
        if let Err(error) = super::local_service::publish_service(Arc::clone(&service)) {
            // The registry consumed its attempted entry, but both original strong callback
            // references would otherwise keep this unpublished service and its Rust callback
            // graph alive forever. No observer/receiver/start registration has occurred yet.
            let observer_released = service.settings_observer
                .release_service_after_failed_publication(&service);
            let native_released = service.native.release_service_after_failed_publication(&service);
            debug_assert!(observer_released && native_released);
            return Err(error);
        }
        Ok(service)
    }
}

impl crate::native_watchdog::Monitor for InputManagerService {
    fn name(&self) -> &'static str { "com.android.server.input.InputManagerService" }

    fn monitor(&self) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        // Java has five separate empty synchronized blocks, not one nested acquisition.
        drop(self.input_filter_monitor.enter());
        self.associations.monitor();
        drop(self.lid_switch_monitor.enter());
        drop(self.input_monitors_monitor.enter());
        drop(self.additional_display_input_properties_monitor.enter());
        self.battery.monitor();
        self.native.monitor();
        Ok(())
    }
}
