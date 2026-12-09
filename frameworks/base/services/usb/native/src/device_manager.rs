// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#[cfg(target_os = "android")]
use native_framework::native_activity_manager_framework_client;
#[cfg(target_os = "android")]
use native_framework::native_intent;

use crate::usb_port_current_path::gadget_bridge::{Callbacks, GadgetConnection, STATUS_FUNCTIONS_APPLIED, STATUS_SUCCESS};
use crate::usb_port_current_path::UsbPortHostStateListener;
use native_framework::native_activity_thread_runtime::{NativeSystemActivityThread, SendBroadcastRequest};
use native_framework::native_adb_manager_internal::{
    AdbManagerInternal, AdbTransport, AdbTransportRegistration, AdbTransportType,
};
use native_framework::native_context_impl::{NativeSharedPreferences, MODE_PRIVATE};
use native_handler_runtime::{
    CallbackFailure, Handler, HandlerError, MessageOptions, TypedEventDispatcher, TypedHandler,
};
use native_intent::Intent;
use native_framework::native_uevent_owner::UEventObserver;
use crate::native_usb_state_payload::UsbStateExtras;
use crate::native_user_client::UserSnapshotAuthority;
use std::collections::BTreeSet;
use std::ffi::c_void;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

#[derive(Debug)]
enum UsbCallbackError {
    Original(CallbackFailure),
    NativeBoundary(String),
}
impl From<CallbackFailure> for UsbCallbackError {
    fn from(original: CallbackFailure) -> Self { Self::Original(original) }
}
impl From<String> for UsbCallbackError {
    fn from(detail: String) -> Self { Self::NativeBoundary(detail) }
}
impl std::fmt::Display for UsbCallbackError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Original(error) => std::fmt::Display::fmt(error, out),
            Self::NativeBoundary(detail) => write!(out, "NativeBoundary: {detail}") }
    }
}
impl std::error::Error for UsbCallbackError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Original(error) => Some(error), Self::NativeBoundary(_) => None }
    }
}
impl UsbCallbackError {
    fn into_callback_failure(self) -> CallbackFailure {
        match self { Self::Original(original) => original, error => CallbackFailure::new(error) }
    }
}

const USB_CLASS_PATH: &str = "/sys/class/android_usb";
const USB_STATE_PATH: &str = "/sys/class/android_usb/android0/state";
const USB_STATE_MATCH: &str = "DEVPATH=/devices/virtual/android_usb/android0";
const USB_PREFERENCES_PATH: &str = "/data/system_de/0/UsbDeviceManagerPrefs.xml";
const UNLOCKED_CONFIG_PREF: &str = "usb-screen-unlocked-config-";
const ACTION_USB_STATE: &str = "android.hardware.usb.action.USB_STATE";
const DISALLOW_USB_FILE_TRANSFER: &str = "no_usb_file_transfer";
const USER_ALL: i32 = -1;
const FUNCTION_ADB: i64 = 1;
const FUNCTION_ACCESSORY: i64 = 1 << 1;
const FUNCTION_MTP: i64 = 1 << 2;
const FUNCTION_MIDI: i64 = 1 << 3;
const FUNCTION_PTP: i64 = 1 << 4;
const FUNCTION_RNDIS: i64 = 1 << 5;
const FUNCTION_AUDIO_SOURCE: i64 = 1 << 6;
const FUNCTION_UVC: i64 = 1 << 7;
const FUNCTION_NCM: i64 = 1 << 10;
const SET_FUNCTIONS_TIMEOUT_MILLIS: i64 = 2_500;
const SET_FUNCTIONS_CALLBACK_TIMEOUT_MILLIS: u64 = 3_000;
const DISCONNECT_DELAY_LOCKED_MILLIS: u64 = 1_000;
const DISCONNECT_DELAY_UNLOCKED_MILLIS: u64 = 3_000;
const PORT_STATE_DELAY_MILLIS: u64 = 1_000;
const FLAG_RECEIVER_REPLACE_PENDING: u32 = 0x2000_0000;
const FLAG_RECEIVER_FOREGROUND: u32 = 0x1000_0000;
const FLAG_RECEIVER_INCLUDE_BACKGROUND: u32 = 0x0100_0000;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

enum Event {
    UpdateDeviceState {
        generation: u64,
        connected: bool,
        configured: bool,
    },
    UpdateHostState {
        generation: u64,
        connected: bool,
    },
    CurrentFunctions {
        functions: i64,
        status: i32,
    },
    SetFunctions {
        request: u64,
        functions: i64,
        status: i32,
        charging: bool,
    },
    SetFunctionsTimeout {
        request: u64,
    },
    SystemReady,
    BootCompleted,
    AdbEnabled,
    UserSwitched {
        user_id: u32,
    },
    ScreenLockChanged {
        locked: bool,
    },
    SetScreenUnlockedFunctions {
        functions: i64,
    },
    UserRestrictionsChanged,
    ReleaseDeadGadgets,
}

struct State {
    connected: bool,
    configured: bool,
    host_connected: bool,
    screen_locked: bool,
    current_user_id: u32,
    screen_unlocked_functions: i64,
    system_ready: bool,
    boot_completed: bool,
    current_functions_received: bool,
    current_functions_requested: bool,
    current_functions: i64,
    current_functions_applied: bool,
    pending_boot_broadcast: bool,
    last_broadcast: Option<UsbStateExtras>,
    current_request: u64,
    current_request_functions: i64,
    set_functions_timeout_pending: Option<u64>,
}

impl State {
    fn new(current_user_id: u32, screen_unlocked_functions: i64) -> Self {
        Self {
            connected: false,
            configured: false,
            host_connected: false,
            screen_locked: true,
            current_user_id,
            screen_unlocked_functions,
            system_ready: false,
            boot_completed: false,
            current_functions_received: false,
            current_functions_requested: true,
            current_functions: 0,
            current_functions_applied: false,
            pending_boot_broadcast: false,
            last_broadcast: None,
            current_request: 0,
            current_request_functions: 0,
            set_functions_timeout_pending: None,
        }
    }
}

struct Inner {
    state: Mutex<State>,
    handler: TypedHandler<Event>,
    activity_thread: Arc<NativeSystemActivityThread>,
    user: UserSnapshotAuthority,
    preferences: NativeSharedPreferences,
    gadget: Mutex<Option<GadgetConnection>>,
    dead_gadgets: Mutex<Vec<GadgetConnection>>,
    uevent: Mutex<Option<UEventObserver>>,
    adb_registration: Mutex<Option<AdbTransportRegistration>>,
    operation_id: AtomicU64,
    device_state_generation: AtomicU64,
    host_state_generation: AtomicU64,
}

struct Dispatcher {
    inner: Weak<Inner>,
}

impl TypedEventDispatcher<Event> for Dispatcher {
    fn dispatch(&self, _event: Event) {
        unreachable!("UsbDeviceManager uses fallible Handler dispatch")
    }

    fn try_dispatch(&self, event: Event) -> Result<(), CallbackFailure> {
        let Some(inner) = self.inner.upgrade() else {
            return Ok(());
        };
        inner
            .dispatch(event)
            .map_err(UsbCallbackError::into_callback_failure)
    }
}

impl Inner {
    fn next_operation_id(&self) -> i64 {
        self.operation_id.fetch_add(1, Ordering::AcqRel) as i64 + 1
    }

    fn dispatch(self: &Arc<Self>, event: Event) -> Result<(), UsbCallbackError> {
        match event {
            Event::UpdateDeviceState {
                generation,
                connected,
                configured,
            } => {
                if generation != self.device_state_generation.load(Ordering::Acquire) {
                    return Ok(());
                }
                {
                    let mut state = lock(&self.state);
                    state.connected = connected;
                    state.configured = configured;
                    if !state.boot_completed {
                        state.pending_boot_broadcast = true;
                        return Ok(());
                    }
                }
                self.update_usb_state_broadcast_if_needed()?;
                if !connected {
                    let functions = {
                        let state = lock(&self.state);
                        if !state.screen_locked && state.screen_unlocked_functions != 0 {
                            state.screen_unlocked_functions
                        } else {
                            0
                        }
                    };
                    self.set_enabled_functions(functions, false)?;
                }
            }
            Event::UpdateHostState {
                generation,
                connected,
            } => {
                if generation != self.host_state_generation.load(Ordering::Acquire) {
                    return Ok(());
                }
                let should_broadcast = {
                    let mut state = lock(&self.state);
                    let previous = state.host_connected;
                    state.host_connected = connected;
                    if !state.boot_completed {
                        state.pending_boot_broadcast = true;
                        false
                    } else {
                        connected || previous
                    }
                };
                if should_broadcast {
                    self.update_usb_state_broadcast_if_needed()?;
                }
            }
            Event::CurrentFunctions { functions, status } => {
                {
                    let mut state = lock(&self.state);
                    state.current_functions_received = true;
                    if state.current_functions_requested {
                        state.current_functions = functions & !FUNCTION_ADB;
                        state.current_functions_applied = status == STATUS_FUNCTIONS_APPLIED;
                    }
                }
                self.finish_boot()?;
            }
            Event::SetFunctions {
                request,
                functions,
                status,
                charging,
            } => {
                let retry_default = {
                    let mut state = lock(&self.state);
                    if request != state.current_request
                        || state.set_functions_timeout_pending != Some(request)
                        || functions != state.current_request_functions
                    {
                        return Ok(());
                    }
                    state.set_functions_timeout_pending = None;
                    if status == STATUS_SUCCESS {
                        state.current_functions_applied = true;
                        false
                    } else {
                        !charging
                    }
                };
                if retry_default {
                    self.set_enabled_functions(0, true)?;
                }
            }
            Event::SetFunctionsTimeout { request } => {
                let retry = {
                    let mut state = lock(&self.state);
                    if state.set_functions_timeout_pending != Some(request) {
                        return Ok(());
                    }
                    state.set_functions_timeout_pending = None;
                    // Charging requests intentionally do not immediately recurse on timeout.
                    // Noncharging paths retry their default charging configuration.
                    state.current_functions != 0
                };
                log::error!("Set USB functions timed out for request {request}");
                if retry {
                    self.set_enabled_functions(0, true)?;
                }
            }
            Event::SystemReady => {
                {
                    let state = lock(&self.state);
                    if state.system_ready {
                        return Err("UsbDeviceManager became system-ready twice".to_owned().into());
                    }
                }
                // UsbHandler obtains the original AdbManagerInternal LocalService only while
                // processing MSG_SYSTEM_READY. AdbService must therefore have published it at
                // its earlier onStart; SystemServer does not inject or cache this authority.
                let adb = AdbManagerInternal::get().ok_or_else(|| {
                    "AdbManagerInternal is unavailable at UsbDeviceManager systemReady".to_owned()
                })?;
                let transport: Arc<dyn AdbTransport> = Arc::new(DeviceAdbTransport {
                    inner: Arc::downgrade(self),
                });
                let registration = adb.register_transport(transport)?;
                *lock(&self.adb_registration) = Some(registration);
                lock(&self.state).system_ready = true;
                self.finish_boot()?;
            }
            Event::BootCompleted => {
                {
                    let mut state = lock(&self.state);
                    if state.boot_completed {
                        return Err("UsbDeviceManager received bootCompleted twice".to_owned().into());
                    }
                    state.boot_completed = true;
                }
                self.finish_boot()?;
            }
            Event::AdbEnabled => {
                let functions = lock(&self.state).current_functions;
                self.set_enabled_functions(functions, true)?;
            }
            Event::UserSwitched { user_id } => {
                {
                    let mut state = lock(&self.state);
                    if state.current_user_id == user_id {
                        return Ok(());
                    }
                    // UsbHandler resets the lock state and function before reading the new user's
                    // entry from the same pinned SharedPreferences instance.
                    state.current_user_id = user_id;
                    state.screen_locked = true;
                    state.screen_unlocked_functions = 0;
                }
                let functions = self.read_screen_unlocked_functions(user_id)?;
                lock(&self.state).screen_unlocked_functions = functions;
                self.set_enabled_functions(0, false)?;
            }
            Event::ScreenLockChanged { locked } => {
                let functions_to_apply = {
                    let mut state = lock(&self.state);
                    if state.screen_locked == locked {
                        return Ok(());
                    }
                    state.screen_locked = locked;
                    if !state.boot_completed {
                        None
                    } else if locked && !state.connected {
                        Some(0)
                    } else if !locked
                        && state.screen_unlocked_functions != 0
                        && state.current_functions == 0
                    {
                        Some(state.screen_unlocked_functions)
                    } else {
                        None
                    }
                };
                if let Some(functions) = functions_to_apply {
                    self.set_enabled_functions(functions, false)?;
                }
            }
            Event::SetScreenUnlockedFunctions { functions } => {
                let (user_id, locked) = {
                    let mut state = lock(&self.state);
                    state.screen_unlocked_functions = functions;
                    (state.current_user_id, state.screen_locked)
                };
                let key = screen_unlocked_key(user_id);
                // Editor.commit updates memory first. UsbHandler ignores its false result, while
                // SharedPreferencesImpl already logs the failed disk operation and retains the
                // new in-memory value for subsequent reads from the shared instance.
                let _ = self
                    .preferences
                    .put_string_commit(&key, &functions_to_string(functions))?;
                if !locked && functions != 0 {
                    self.set_enabled_functions(functions, false)?;
                } else {
                    self.set_enabled_functions(0, false)?;
                }
            }
            Event::UserRestrictionsChanged => {
                let functions = lock(&self.state).current_functions;
                if functions & (FUNCTION_MTP | FUNCTION_PTP) != 0
                    && !self.is_usb_transfer_allowed()?
                {
                    self.set_enabled_functions(0, true)?;
                }
            }
            Event::ReleaseDeadGadgets => lock(&self.dead_gadgets).clear(),
        }
        Ok(())
    }

    fn finish_boot(self: &Arc<Self>) -> Result<(), String> {
        let (pending, functions) = {
            let mut state = lock(&self.state);
            if !(state.boot_completed && state.current_functions_received && state.system_ready) {
                return Ok(());
            }
            (
                std::mem::take(&mut state.pending_boot_broadcast),
                if !state.screen_locked && state.screen_unlocked_functions != 0 {
                    state.screen_unlocked_functions
                } else {
                    0
                },
            )
        };
        if pending {
            self.update_usb_state_broadcast_if_needed()?;
        }
        self.set_enabled_functions(functions, false)
    }

    fn get_applied_functions(&self, functions: i64) -> Result<i64, String> {
        let adb = AdbManagerInternal::get().ok_or_else(|| {
            "AdbManagerInternal is unavailable while applying USB functions".to_owned()
        })?;
        if functions == 0 {
            return Ok(if adb.is_adb_enabled(AdbTransportType::Usb)? {
                FUNCTION_ADB
            } else {
                FUNCTION_MTP
            });
        }
        Ok(if adb.is_adb_enabled(AdbTransportType::Usb)? {
            functions | FUNCTION_ADB
        } else {
            functions
        })
    }

    fn set_enabled_functions(self: &Arc<Self>, functions: i64, force: bool) -> Result<(), String> {
        let applied = self.get_applied_functions(functions)?;
        let request = {
            let mut state = lock(&self.state);
            if state.current_functions == functions && state.current_functions_applied && !force {
                return Ok(());
            }
            state.current_functions = functions;
            state.current_functions_applied = false;
            state.current_functions_requested = false;
            state.current_request = state.current_request.wrapping_add(1);
            state.current_request_functions = applied;
            state.set_functions_timeout_pending = None;
            state.current_request
        };
        let adb = AdbManagerInternal::get().ok_or_else(|| {
            "AdbManagerInternal is unavailable while changing USB functions".to_owned()
        })?;
        if applied & FUNCTION_ADB != 0 {
            adb.start_adbd_for_transport(AdbTransportType::Usb)?;
        } else {
            adb.stop_adbd_for_transport(AdbTransportType::Usb)?;
        }
        let hal_result = lock(&self.gadget).as_ref().map_or_else(
            || Err("USB Gadget HAL is unavailable".to_owned()),
            |gadget| {
                gadget.set_current_functions(
                    applied,
                    SET_FUNCTIONS_TIMEOUT_MILLIS,
                    self.next_operation_id(),
                    request,
                    functions == 0,
                )
            },
        );
        if let Err(error) = hal_result {
            // UsbHandlerHal.setUsbConfig catches this HAL exception and keeps the request state
            // for replacement or a later policy transition to retry.
            log::error!("setting USB Gadget functions failed: {error}");
            return Ok(());
        }
        self.handler
            .send_delayed(
                Event::SetFunctionsTimeout { request },
                SET_FUNCTIONS_CALLBACK_TIMEOUT_MILLIS,
                MessageOptions::default(),
            )
            .map_err(|error| error.to_string())?;
        lock(&self.state).set_functions_timeout_pending = Some(request);
        if lock(&self.state).boot_completed && applied & (FUNCTION_MTP | FUNCTION_PTP) != 0 {
            self.update_usb_state_broadcast_if_needed()?;
        }
        Ok(())
    }

    fn update_usb_state_broadcast_if_needed(&self) -> Result<(), String> {
        let (mut extras, current_functions, applied_functions) = {
            let state = lock(&self.state);
            (
                UsbStateExtras {
                    connected: state.connected,
                    host_connected: state.host_connected,
                    configured: state.configured,
                    data_unlocked: false,
                    functions: BTreeSet::new(),
                },
                state.current_functions,
                self.get_applied_functions(state.current_functions)?,
            )
        };
        extras.data_unlocked = self.is_usb_transfer_allowed()?
            && current_functions & (FUNCTION_MTP | FUNCTION_PTP) != 0;
        extras.functions = function_names(applied_functions);
        {
            let mut state = lock(&self.state);
            let changed = match &state.last_broadcast {
                None => {
                    extras.connected
                        || extras.host_connected
                        || extras.configured
                        || extras.data_unlocked
                        || !extras.functions.is_empty()
                }
                Some(previous) => previous != &extras,
            };
            if !changed {
                return Ok(());
            }
            // UsbDeviceManager commits mBroadcastedIntent only after Context send succeeds.
            self.send_usb_state(&extras)?;
            state.last_broadcast = Some(extras);
        }
        Ok(())
    }

    fn is_usb_transfer_allowed(&self) -> Result<bool, String> {
        let current_user_id = lock(&self.state).current_user_id;
        self.user
            .has_user_restriction(current_user_id, DISALLOW_USB_FILE_TRANSFER)
            .map(|restricted| !restricted)
    }

    fn read_screen_unlocked_functions(&self, user_id: u32) -> Result<i64, UsbCallbackError> {
        let encoded = self
            .preferences
            .get_string(&screen_unlocked_key(user_id), "")?;
        functions_from_string(&encoded).map_err(UsbCallbackError::from)
    }

    fn send_usb_state(&self, extras: &UsbStateExtras) -> Result<(), String> {
        let mut intent = Intent::with_action(ACTION_USB_STATE);
        intent.flags = FLAG_RECEIVER_REPLACE_PENDING
            | FLAG_RECEIVER_INCLUDE_BACKGROUND
            | FLAG_RECEIVER_FOREGROUND;
        self.activity_thread
            .send_broadcast(SendBroadcastRequest {
                calling_package: "android".to_owned(),
                calling_feature_id: None,
                intent,
                owner_payload: extras.encode()?,
                resolved_type: None,
                required_permissions: Vec::new(),
                excluded_permissions: Vec::new(),
                excluded_packages: Vec::new(),
                app_op: None,
                options: Default::default(),
                result_to: None,
                initial_result: Default::default(),
                ordered: false,
                sticky: true,
                user_id: USER_ALL,
                broadcast_allow_list: None,
                timeout_exempt: false,
                share_identity: false,
            })
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    fn schedule_device_state(&self, state: &str) -> Result<(), CallbackFailure> {
        let (connected, configured) = match state {
            "DISCONNECTED" => (false, false),
            "CONNECTED" => (true, false),
            "CONFIGURED" => (true, true),
            other => {
                log::error!("unknown USB state {other}");
                return Ok(());
            }
        };
        let generation = self.device_state_generation.fetch_add(1, Ordering::AcqRel) + 1;
        let delay = if connected {
            0
        } else if lock(&self.state).screen_locked {
            DISCONNECT_DELAY_LOCKED_MILLIS
        } else {
            DISCONNECT_DELAY_UNLOCKED_MILLIS
        };
        let sent = self.handler
            .send_delayed(
                Event::UpdateDeviceState {
                    generation,
                    connected,
                    configured,
                },
                delay,
                MessageOptions::default(),
            );
        match sent {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(original)) => Err(original),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn connect_gadget(self: &Arc<Self>, query_current_functions: bool) -> Result<(), String> {
        let weak = Box::into_raw(Box::new(Arc::downgrade(self))).cast();
        let callbacks = Callbacks {
            context: weak,
            current_functions: current_functions_callback,
            set_functions: set_functions_callback,
            service_died: gadget_died_callback,
            release_context: release_gadget_context,
        };
        let connection = unsafe { GadgetConnection::connect(callbacks)? };
        let Some(connection) = connection else {
            return Err("USB Gadget AIDL service is not declared on the matched product".to_owned());
        };
        let mut slot = lock(&self.gadget);
        *slot = Some(connection);
        if query_current_functions {
            if let Err(error) = slot
                .as_ref()
                .expect("USB Gadget connection was just installed")
                .get_current_functions(self.next_operation_id())
            {
                // UsbGadgetAidl logs RemoteException and retains its live proxy for subsequent
                // calls and death recovery.
                log::error!("querying current USB Gadget functions failed: {error}");
            }
        }
        Ok(())
    }

    fn gadget_died(self: &Arc<Self>) {
        if let Some(connection) = lock(&self.gadget).take() {
            // Do not delete the DeathRecipient from inside its onBinderDied callback. Retain this
            // dead proxy until android.fg processes the explicit release after callback return.
            lock(&self.dead_gadgets).push(connection);
        }
        log::error!("USB Gadget HAL service died; reconnecting");
        if let Err(error) = self.connect_gadget(false) {
            log::error!("USB Gadget HAL reconnect failed: {error}");
        }
        if let Err(error) = self
            .handler
            .send(Event::ReleaseDeadGadgets, MessageOptions::default())
        {
            log::error!("USB Handler rejected dead Gadget release: {error}");
        }
    }
}

unsafe fn with_inner(context: *mut c_void) -> Option<Arc<Inner>> {
    (*context.cast::<Weak<Inner>>()).upgrade()
}

unsafe extern "C" fn current_functions_callback(
    context: *mut c_void,
    functions: i64,
    status: i32,
    _transaction_id: i64,
) {
    if let Some(inner) = with_inner(context) {
        if let Err(error) = inner.handler.send(
            Event::CurrentFunctions { functions, status },
            MessageOptions::default(),
        ) {
            log::error!("USB Handler rejected current-functions callback: {error}");
        }
    }
}

unsafe extern "C" fn set_functions_callback(
    context: *mut c_void,
    functions: i64,
    status: i32,
    request: i64,
    charging: u8,
) {
    if let Some(inner) = with_inner(context) {
        if let Err(error) = inner.handler.send(
            Event::SetFunctions {
                request: request as u64,
                functions,
                status,
                charging: charging != 0,
            },
            MessageOptions::default(),
        ) {
            log::error!("USB Handler rejected set-functions callback: {error}");
        }
    }
}

unsafe extern "C" fn gadget_died_callback(context: *mut c_void) {
    if let Some(inner) = with_inner(context) {
        inner.gadget_died();
    }
}

unsafe extern "C" fn release_gadget_context(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Weak<Inner>>()));
}

struct DeviceAdbTransport {
    inner: Weak<Inner>,
}

impl AdbTransport for DeviceAdbTransport {
    fn on_adb_enabled(
        &self,
        _enabled: bool,
        transport_type: AdbTransportType,
    ) -> Result<(), String> {
        if transport_type != AdbTransportType::Usb {
            return Ok(());
        }
        let Some(inner) = self.inner.upgrade() else { return Ok(()) };
        inner
            .handler
            .send(Event::AdbEnabled, MessageOptions::default())
            .map_err(|error| error.to_string())
    }
}

impl UsbPortHostStateListener for NativeUsbDeviceManager {
    fn host_state_changed(&self, host_connected: bool) {
        let generation = self
            .inner
            .host_state_generation
            .fetch_add(1, Ordering::AcqRel)
            + 1;
        if let Err(error) = self.inner.handler.send_delayed(
            Event::UpdateHostState {
                generation,
                connected: host_connected,
            },
            PORT_STATE_DELAY_MILLIS,
            MessageOptions::default(),
        ) {
            log::error!("USB Handler rejected port state: {error}");
        }
    }
}

/// Reached UsbDeviceManager owner for the reference product's AIDL Gadget path.
pub struct NativeUsbDeviceManager {
    inner: Arc<Inner>,
}

impl NativeUsbDeviceManager {
    /// Applies UsbService's `/sys/class/android_usb` construction gate and creates the original
    /// android.fg state machine only when device mode exists.
    pub fn start(
        activity_thread: Arc<NativeSystemActivityThread>,
        fg_handler: &Handler,
        user: UserSnapshotAuthority,
    ) -> Result<Option<Arc<Self>>, CallbackFailure> {
        (|| {
        if !std::path::Path::new(USB_CLASS_PATH).exists() {
            return Ok(None);
        }
        let current_user_id = native_activity_manager_framework_client::current_user_id()
            .map_err(|error| format!("reading UsbDeviceManager current user failed: {error}"))?;
        let current_user_id = u32::try_from(current_user_id)
            .map_err(|_| "ActivityManager returned a negative current user id".to_owned())?;
        let preferences = activity_thread
            .application_context()
            .create_device_protected_storage_context()
            .get_shared_preferences_file(Path::new(USB_PREFERENCES_PATH), MODE_PRIVATE)?;
        let initial_screen_unlocked_functions = functions_from_string(
            &preferences.get_string(&screen_unlocked_key(current_user_id), "")?,
        )?;
        let inner = Arc::new_cyclic(|weak| Inner {
            state: Mutex::new(State::new(
                current_user_id,
                initial_screen_unlocked_functions,
            )),
            handler: fg_handler
                .create_handler(false, false)
                .typed(Arc::new(Dispatcher {
                    inner: weak.clone(),
                })),
            activity_thread,
            user,
            preferences,
            gadget: Mutex::new(None),
            dead_gadgets: Mutex::new(Vec::new()),
            uevent: Mutex::new(None),
            adb_registration: Mutex::new(None),
            operation_id: AtomicU64::new(0),
            device_state_generation: AtomicU64::new(0),
            host_state_generation: AtomicU64::new(0),
        });
        let observer_inner = Arc::downgrade(&inner);
        let observer = UEventObserver::new(move || observer_inner.upgrade(), |inner, event| {
            if let Some(state) = event.get("USB_STATE") {
                inner.schedule_device_state(&state)?;
            }
            Ok(())
        });
        observer.start_observing(USB_STATE_MATCH)?;
        *lock(&inner.uevent) = Some(observer);
        let owner = Arc::new(Self { inner });
        owner.inner.connect_gadget(true)?;
        match fs::read_to_string(USB_STATE_PATH) {
            Ok(state) => owner.inner.schedule_device_state(state.trim())?,
            Err(error) => {
                log::error!("Error initializing UsbHandler from {USB_STATE_PATH}: {error}")
            }
        }
        Ok::<_, UsbCallbackError>(Some(owner))
        })().map_err(UsbCallbackError::into_callback_failure)
    }

    /// UsbService phase 550.
    pub fn system_ready(&self) -> Result<(), String> {
        self.inner
            .handler
            .send(Event::SystemReady, MessageOptions::default())
            .map_err(|error| error.to_string())
    }

    /// UsbService phase 1000.
    pub fn boot_completed(&self) -> Result<(), String> {
        self.inner
            .handler
            .send(Event::BootCompleted, MessageOptions::default())
            .map_err(|error| error.to_string())
    }

    /// UsbService's original current-user callback. The caller preserves its android.fg
    /// post-at-front ordering; UsbHandler serializes the owner state transition here.
    pub fn set_current_user(&self, user_id: u32) -> Result<(), String> {
        self.inner
            .handler
            .send(Event::UserSwitched { user_id }, MessageOptions::default())
            .map_err(|error| error.to_string())
    }

    /// Applies one ATMS keyguard callback after the original KeyguardManager/ITrustManager query.
    /// `is_device_secure` must be the live result for ActivityManager's current user and this
    /// Context's associated display; USB deliberately does not cache or synthesize that fact.
    pub fn on_keyguard_state_changed(
        &self,
        is_showing: bool,
        is_device_secure: bool,
    ) -> Result<(), String> {
        self.inner
            .handler
            .send(
                Event::ScreenLockChanged {
                    locked: is_showing && is_device_secure,
                },
                MessageOptions::default(),
            )
            .map_err(|error| error.to_string())
    }

    /// UsbService's original user-unlocking callback. The user argument is informational in
    /// API-34; UsbDeviceManager routes it through the same `onKeyguardStateChanged(false)` path.
    pub fn on_unlock_user(&self, _user_id: u32) -> Result<(), String> {
        self.inner
            .handler
            .send(
                Event::ScreenLockChanged { locked: false },
                MessageOptions::default(),
            )
            .map_err(|error| error.to_string())
    }

    /// UsbService's high-priority device-policy state broadcast callback. The live User owner is
    /// queried on android.fg; USB does not retain a duplicate restriction snapshot.
    pub fn update_user_restrictions(&self) -> Result<(), String> {
        self.inner
            .handler
            .send(Event::UserRestrictionsChanged, MessageOptions::default())
            .map_err(|error| error.to_string())
    }

    /// UsbDeviceManager's original public setter. Binder permission and settable-mask validation
    /// remain with UsbService; this owner serializes persistence and the function transition.
    pub fn set_screen_unlocked_functions(&self, functions: i64) -> Result<(), String> {
        self.inner
            .handler
            .send(
                Event::SetScreenUnlockedFunctions { functions },
                MessageOptions::default(),
            )
            .map_err(|error| error.to_string())
    }
}

// Inner is the same complete original UsbDeviceManager state and owns its retirement.
// A selected UEvent keeps it alive through the entire batch; releasing the outer API handle
// cannot tear down gadget/ADB/observer resources under that already selected callback.
impl Drop for Inner {
    fn drop(&mut self) {
        let adb = self.adb_registration.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(adb);
        let observer = self.uevent.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        if let Some(observer) = observer { observer.stop_observing(); }
        let gadget = self.gadget.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(gadget);
        let retired = std::mem::take(self.dead_gadgets.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner));
        drop(retired);
    }
}

fn function_names(functions: i64) -> BTreeSet<String> {
    [
        (FUNCTION_MTP, "mtp"),
        (FUNCTION_PTP, "ptp"),
        (FUNCTION_RNDIS, "rndis"),
        (FUNCTION_MIDI, "midi"),
        (FUNCTION_ACCESSORY, "accessory"),
        (FUNCTION_AUDIO_SOURCE, "audio_source"),
        (FUNCTION_NCM, "ncm"),
        (FUNCTION_UVC, "uvc"),
        (FUNCTION_ADB, "adb"),
    ]
    .into_iter()
    .filter(|(function, _)| functions & function != 0)
    .map(|(_, name)| name.to_owned())
    .collect()
}

fn screen_unlocked_key(user_id: u32) -> String {
    format!("{UNLOCKED_CONFIG_PREF}{user_id}")
}

fn functions_from_string(functions: &str) -> Result<i64, String> {
    if functions.is_empty() || functions == "none" {
        return Ok(0);
    }
    functions.split(',').try_fold(0_i64, |mask, function| {
        let value = match function {
            "mtp" => FUNCTION_MTP,
            "ptp" => FUNCTION_PTP,
            "rndis" => FUNCTION_RNDIS,
            "midi" => FUNCTION_MIDI,
            "accessory" => FUNCTION_ACCESSORY,
            "audio_source" => FUNCTION_AUDIO_SOURCE,
            "adb" => FUNCTION_ADB,
            "ncm" => FUNCTION_NCM,
            "uvc" => FUNCTION_UVC,
            _ => return Err(format!("Invalid usb function {functions}")),
        };
        Ok(mask | value)
    })
}

fn functions_to_string(functions: i64) -> String {
    [
        (FUNCTION_MTP, "mtp"),
        (FUNCTION_PTP, "ptp"),
        (FUNCTION_RNDIS, "rndis"),
        (FUNCTION_MIDI, "midi"),
        (FUNCTION_ACCESSORY, "accessory"),
        (FUNCTION_AUDIO_SOURCE, "audio_source"),
        (FUNCTION_NCM, "ncm"),
        (FUNCTION_UVC, "uvc"),
        (FUNCTION_ADB, "adb"),
    ]
    .into_iter()
    .filter_map(|(mask, name)| (functions & mask != 0).then_some(name))
    .collect::<Vec<_>>()
    .join(",")
}
