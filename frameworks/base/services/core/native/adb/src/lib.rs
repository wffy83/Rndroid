// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native owner for the USB-reached `AdbService` and `AdbManagerInternal` path.

#[cfg(native_services_image)]
use native_framework::native_system_properties;
mod binder_service;
mod debugging;

#[cfg(native_services_image)]
use native_framework::native_adb_manager_internal as native_adb_manager_internal_client;
use native_adb_manager_internal_client::{
    publish, AdbManagerInternalTable, AdbTransportType, TransportCallback,
};
use native_content_runtime::{
    ContentError, ContentObserverChange, ContentObserverRegistration,
    ContentObserverServiceEndpoint, ContentObserverTransport,
};
use native_content_settings_client::NativeAdbGlobalSettingsClient;
use native_framework::native_context_impl::NativeApplicationContext;
use native_handler_runtime::{
    Handler, MessageOptions, TypedEventDispatcher, TypedHandler,
};
use native_system_service::{
    SystemService, PHASE_ACTIVITY_MANAGER_READY, PHASE_BOOT_COMPLETED,
};
use native_remote_callback_list::RemoteCallbackList;
use android_debug_aidl::aidl::android::debug::IAdbManager::IAdbManager;
use android_debug_aidl::aidl::android::debug::AdbTransportType::AdbTransportType as AidlAdbTransportType;
use android_debug_aidl::aidl::android::debug::IAdbCallback::IAdbCallback;
use binder::{FromIBinder, Strong};
use std::{
    collections::BTreeMap,
    ffi::c_void,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, MutexGuard, Weak,
    },
};

/// Which original framework resource AdbDebuggingManager selected for the current user.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdbConfirmationResource {
    /// `config_customAdbPublicKeyConfirmationComponent`.
    AdminUser,
    /// `config_customAdbPublicKeyConfirmationSecondaryUserComponent`.
    SecondaryUser,
}

/// Component and extras constructed by AdbDebuggingManager before Context dispatch.
pub struct AdbConfirmationRequest<'a> {
    /// Explicit package from the flattened configured component.
    pub package_name: &'a str,
    /// Explicit class, with a leading-dot class expanded against `package_name`.
    pub class_name: &'a str,
    /// Current foreground user selected through ActivityManager.
    pub user_id: u32,
    /// Original `key` Intent extra.
    pub public_key: &'a str,
    /// Original `fingerprints` Intent extra.
    pub fingerprints: &'a str,
}

/// Typed failures that AdbDebuggingManager catches only on the Activity branch.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AdbConfirmationActivityError {
    /// `ActivityNotFoundException`: continue to the Service fallback.
    NotFound(String),
    /// Any other thrown failure escapes the original Handler callback.
    Other(String),
}

/// Typed failures that AdbDebuggingManager catches only on the Service branch.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AdbConfirmationServiceError {
    /// `SecurityException`: log and report that neither component started.
    Security(String),
    /// Any other thrown failure escapes the original Handler callback.
    Other(String),
}

/// Primitive original Context/Package/User/AMS/ATMS operations; policy remains in ADB.
pub trait AdbConfirmationHost: Send + Sync + 'static {
    /// `ActivityManager.getCurrentUser()`.
    fn current_user_id(&self) -> Result<u32, String>;
    /// `UserManager.getUserInfo(userId).isAdmin()`; null remains an error, not false.
    fn user_is_admin(&self, user_id: u32) -> Result<bool, String>;
    /// Reads exactly the system resource selected by AdbDebuggingManager.
    fn configured_component(&self, resource: AdbConfirmationResource) -> Result<String, String>;
    /// PackageManager `resolveActivity(MATCH_DEFAULT_ONLY)` for the explicit Intent.
    fn resolve_activity(&self, request: &AdbConfirmationRequest<'_>) -> Result<bool, String>;
    /// Context `startActivityAsUser` with `FLAG_ACTIVITY_NEW_TASK`.
    fn start_activity(
        &self,
        request: &AdbConfirmationRequest<'_>,
    ) -> Result<(), AdbConfirmationActivityError>;
    /// Context `startServiceAsUser`; `true` means its ComponentName return was non-null.
    fn start_service(
        &self,
        request: &AdbConfirmationRequest<'_>,
    ) -> Result<bool, AdbConfirmationServiceError>;
}

const TAG: &str = "AdbService";
const OK: i32 = 0;
const BAD_ARGUMENT: i32 = 1;
const HANDLER_REJECTED: i32 = 2;
const USB_PERSISTENT_CONFIG_PROPERTY: &str = "persist.sys.usb.config";
const WIFI_PERSISTENT_CONFIG_PROPERTY: &str = "persist.adb.tls_server.enable";
const TEST_HARNESS_MODE_PROPERTY: &str = "persist.sys.test_harness";
const CTL_START: &str = "ctl.start";
const CTL_STOP: &str = "ctl.stop";
const ADBD: &str = "adbd";
const USB_FUNCTION_ADB: &str = "adb";
const ADB_ENABLED_URI: &str = "content://settings/global/adb_enabled";
const ADB_WIFI_ENABLED_URI: &str = "content://settings/global/adb_wifi_enabled";

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

struct RegisteredTransport(TransportCallback);

unsafe impl Send for RegisteredTransport {}
unsafe impl Sync for RegisteredTransport {}

impl Drop for RegisteredTransport {
    fn drop(&mut self) {
        unsafe { (self.0.destroy)(self.0.context) };
    }
}

#[derive(Default)]
struct State {
    usb_enabled: bool,
    wifi_enabled: bool,
    local_service_published: bool,
    binder_published: bool,
    next_transport_id: u64,
    transports: BTreeMap<u64, Arc<RegisteredTransport>>,
}

enum Event {
    SettingChanged {
        enabled: bool,
        transport_type: AdbTransportType,
    },
    SetAdbdForTransport {
        enabled: bool,
        transport_type: AdbTransportType,
    },
    BootCompleted,
}

struct Inner {
    state: Mutex<State>,
    events: TypedHandler<Event>,
    settings: NativeAdbGlobalSettingsClient,
    context: NativeApplicationContext,
    debugging: Arc<debugging::NativeAdbDebuggingManager>,
    callbacks: Arc<RemoteCallbackList>,
    observer_registrations: Mutex<Vec<ContentObserverRegistration>>,
}

struct EventDispatcher {
    inner: Weak<Inner>,
}

impl TypedEventDispatcher<Event> for EventDispatcher {
    fn dispatch(&self, event: Event) {
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        if let Err(error) = inner.dispatch(event) {
            log::error!(target: TAG, "{error}");
        }
    }
}

impl Inner {
    fn dispatch(&self, event: Event) -> Result<(), String> {
        match event {
            Event::SettingChanged {
                enabled,
                transport_type,
            } => self.set_adb_enabled(enabled, transport_type),
            Event::SetAdbdForTransport {
                enabled,
                transport_type,
            } => self.set_adbd_enabled_for_transport(enabled, transport_type),
            Event::BootCompleted => {
                let (usb, wifi) = {
                    let state = lock(&self.state);
                    (state.usb_enabled, state.wifi_enabled)
                };
                // API-34 sends both messages in this order on android.fg.
                for (enabled, transport_type) in [
                    (usb, AdbTransportType::Usb),
                    (wifi, AdbTransportType::Wifi),
                ] {
                    if let Err(error) = self.debugging.set_adb_enabled(enabled, transport_type) {
                        log::error!(target: TAG, "{error}");
                    }
                }
                Ok(())
            }
        }
    }

    fn set_adbd_enabled_for_transport(
        &self,
        enabled: bool,
        transport_type: AdbTransportType,
    ) -> Result<(), String> {
        let mut state = lock(&self.state);
        *enabled_slot(&mut state, transport_type) = enabled;
        if enabled {
            native_framework::native_system_properties_values_owner::SystemProperties::set_str(CTL_START, ADBD).map_err(|error| error.to_string())
        } else if !state.usb_enabled && !state.wifi_enabled {
            native_framework::native_system_properties_values_owner::SystemProperties::set_str(CTL_STOP, ADBD).map_err(|error| error.to_string())
        } else {
            Ok(())
        }
    }

    fn set_adb_enabled(
        &self,
        enabled: bool,
        transport_type: AdbTransportType,
    ) -> Result<(), String> {
        let transports = {
            let mut state = lock(&self.state);
            let slot = enabled_slot(&mut state, transport_type);
            if *slot == enabled {
                return Ok(());
            }
            *slot = enabled;
            if enabled {
                native_framework::native_system_properties_values_owner::SystemProperties::set_str(CTL_START, ADBD)
                    .map_err(|error| error.to_string())?;
            } else if !state.usb_enabled && !state.wifi_enabled {
                native_framework::native_system_properties_values_owner::SystemProperties::set_str(CTL_STOP, ADBD)
                    .map_err(|error| error.to_string())?;
            }
            state.transports.values().cloned().collect::<Vec<_>>()
        };

        for transport in transports {
            let result = unsafe {
                (transport.0.on_adb_enabled)(
                    transport.0.context,
                    u8::from(enabled),
                    transport_type as u8,
                )
            };
            if result != OK {
                // The Java owner catches each RemoteException, logs, and continues the snapshot.
                log::warn!(target: TAG, "Unable to send onAdbEnabled to transport");
            }
        }
        if let Err(error) = self.debugging.set_adb_enabled(enabled, transport_type) {
            log::error!(target: TAG, "{error}");
        }
        self.notify_callbacks(enabled, transport_type);
        Ok(())
    }

    fn notify_callbacks(&self, enabled: bool, transport_type: AdbTransportType) {
        let snapshot = match self.callbacks.begin_broadcast() {
            Ok(snapshot) => snapshot,
            Err(error) => {
                log::error!(target: TAG, "ADB callback broadcast failed: {error}");
                return;
            }
        };
        let transport_type = match transport_type {
            AdbTransportType::Usb => AidlAdbTransportType::USB,
            AdbTransportType::Wifi => AidlAdbTransportType::WIFI,
        };
        for callback in snapshot.callbacks() {
            let callback = match <dyn IAdbCallback as FromIBinder>::try_from(callback.clone()) {
                Ok(callback) => callback,
                Err(error) => {
                    log::debug!(target: TAG, "Unable to recover IAdbCallback: {error}");
                    continue;
                }
            };
            let _ = callback.r#onDebuggingChanged(enabled, transport_type);
        }
        if let Err(error) = snapshot.finish() {
            log::error!(target: TAG, "ADB callback broadcast finish failed: {error}");
        }
    }
}

fn enabled_slot(state: &mut State, transport_type: AdbTransportType) -> &mut bool {
    match transport_type {
        AdbTransportType::Usb => &mut state.usb_enabled,
        AdbTransportType::Wifi => &mut state.wifi_enabled,
    }
}

static NEXT_OBSERVER_ID: AtomicU64 = AtomicU64::new(1);

struct SettingsObserver {
    id: u64,
    binder: native_content_runtime::ContentObserverBinderState,
    dispatch: Arc<SettingsObserverDispatch>,
}

struct SettingsObserverDispatch {
    inner: Weak<Inner>,
    settings: NativeAdbGlobalSettingsClient,
}

impl ContentObserverTransport for SettingsObserver {
    fn observer_id(&self) -> u64 {
        self.id
    }

    fn dispatch(&self, change: ContentObserverChange) -> Result<(), ContentError> {
        native_content_runtime::ContentObserverDispatch::dispatch(self.dispatch.as_ref(), change)
    }

    fn get_content_observer(&self,
        create: &dyn Fn(Arc<native_content_runtime::ContentObserverDispatchFactory>)
            -> Arc<dyn native_content_runtime::ContentObserverBinder>)
        -> Result<Arc<dyn native_content_runtime::ContentObserverBinder>, ContentError> {
        Ok(self.binder.get_or_create(self.dispatch.clone(), create))
    }

    fn release(&self) -> Option<Arc<dyn native_content_runtime::ContentObserverBinder>> {
        self.binder.release()
    }
}

impl native_content_runtime::ContentObserverDispatch for SettingsObserverDispatch {
    fn dispatch(&self, change: ContentObserverChange) -> Result<(), ContentError> {
        let Some(inner) = self.inner.upgrade() else {
            return Ok(());
        };
        for uri in change.uris {
            let transition = match uri.encoded() {
                ADB_ENABLED_URI => Some((
                    self.settings.usb_enabled().map_err(ContentError::Operation)?,
                    AdbTransportType::Usb,
                )),
                ADB_WIFI_ENABLED_URI => Some((
                    self.settings.wifi_enabled().map_err(ContentError::Operation)?,
                    AdbTransportType::Wifi,
                )),
                _ => None,
            };
            if let Some((enabled, transport_type)) = transition {
                inner
                    .events
                    .send(
                        Event::SettingChanged {
                            enabled,
                            transport_type,
                        },
                        MessageOptions::default(),
                    )
                    .map_err(|error| ContentError::Operation(format!(
                        "AdbService android.fg Handler rejected setting change: {error}"
                    )))?;
            }
        }
        Ok(())
    }

}

/// Construction inputs that remain owned by their original system-server authorities.
pub struct AdbServiceDependencies {
    /// Original global android.fg Handler, not a private Adb queue.
    pub foreground_handler: Handler,
    /// Shared ActivityThread ContentResolver projection for AdbService's Global settings.
    pub settings: NativeAdbGlobalSettingsClient,
    /// The same system Context used for Binder permission and Package feature checks.
    pub context: NativeApplicationContext,
    /// Sole ContentService observer endpoint used by the system resolver.
    pub content_service: Arc<dyn ContentObserverServiceEndpoint>,
    /// System Context target SDK supplied to ContentService registration.
    pub target_sdk: i32,
    /// Narrow forwarding handle to the original current-user component-launch authorities.
    pub confirmation_host: Arc<dyn AdbConfirmationHost>,
}

/// Original AdbService owner reached by UsbDeviceManager.
pub struct NativeAdbService {
    inner: Arc<Inner>,
    binder: Strong<dyn IAdbManager>,
}

impl NativeAdbService {
    /// Constructs AdbService and performs its original best-effort observer registration.
    pub fn new(dependencies: AdbServiceDependencies) -> Self {
        let settings = dependencies.settings;
        let debugging = debugging::NativeAdbDebuggingManager::new(
            debugging::AdbDebuggingDependencies {
                foreground_handler: dependencies.foreground_handler.clone(),
                settings: settings.clone(),
                content_service: dependencies.content_service.clone(),
                target_sdk: dependencies.target_sdk,
                confirmation_host: dependencies.confirmation_host,
            },
        );
        let inner = Arc::new_cyclic(|weak| Inner {
            state: Mutex::new(State::default()),
            events: dependencies.foreground_handler.clone().typed(Arc::new(EventDispatcher {
                inner: weak.clone(),
            })),
            settings: settings.clone(),
            context: dependencies.context,
            debugging,
            callbacks: RemoteCallbackList::new(),
            observer_registrations: Mutex::new(Vec::new()),
        });
        let binder = binder_service::new_binder(Arc::clone(&inner));
        let observer = Arc::new(SettingsObserver {
            id: NEXT_OBSERVER_ID.fetch_add(1, Ordering::Relaxed),
            binder: native_content_runtime::ContentObserverBinderState::default(),
            dispatch: Arc::new(SettingsObserverDispatch {
                inner: Arc::downgrade(&inner),
                settings: settings.clone(),
            }),
        });
        // Java retains a successful first registration if the second register throws.
        match settings.register_usb_observer(
            dependencies.content_service.clone(),
            observer.clone(),
            dependencies.target_sdk,
        ) {
            Ok(registration) => lock(&inner.observer_registrations).push(registration),
            Err(error) => {
                log::error!(target: TAG, "Error in registerContentObservers: {error}");
                return Self { inner, binder };
            }
        }
        match settings.register_wifi_observer(
            dependencies.content_service,
            observer,
            dependencies.target_sdk,
        ) {
            Ok(registration) => lock(&inner.observer_registrations).push(registration),
            Err(error) => log::error!(target: TAG, "Error in registerContentObservers: {error}"),
        }
        Self { inner, binder }
    }

    fn system_ready(&self) -> Result<(), String> {
        let persistent_usb = native_system_properties::get(USB_PERSISTENT_CONFIG_PROPERTY)
            .map_err(|error| error.to_string())?;
        let usb_enabled = contains_function(&persistent_usb, USB_FUNCTION_ADB);
        let test_harness = property_boolean(
            &native_system_properties::get(TEST_HARNESS_MODE_PROPERTY)
                .map_err(|error| error.to_string())?,
            false,
        );
        let wifi_enabled = native_system_properties::get(WIFI_PERSISTENT_CONFIG_PROPERTY)
            .map_err(|error| error.to_string())?
            == "1";
        {
            let mut state = lock(&self.inner.state);
            state.usb_enabled = usb_enabled;
            state.wifi_enabled = wifi_enabled;
        }
        // One Java try/catch encloses these writes: any first failure skips the Wi-Fi write.
        if let Err(error) = self
            .inner
            .settings
            .put_usb_enabled(usb_enabled || test_harness)
        {
            return match error {
                ContentError::PermissionDenied(_) => {
                    log::debug!(target: TAG, "ADB_ENABLED is restricted.");
                    Ok(())
                }
                error => Err(format!("AdbService Settings write failed: {error}")),
            };
        }
        if let Err(error) = self.inner.settings.put_wifi_enabled(wifi_enabled) {
            return match error {
                ContentError::PermissionDenied(_) => {
                    log::debug!(target: TAG, "ADB_ENABLED is restricted.");
                    Ok(())
                }
                error => Err(format!("AdbService Settings write failed: {error}")),
            };
        }
        Ok(())
    }

}

impl SystemService for NativeAdbService {
    fn name(&self) -> &'static str {
        "com.android.server.adb.AdbService$Lifecycle"
    }

    fn on_start(&self) -> Result<(), String> {
        let mut state = lock(&self.inner.state);
        if state.local_service_published {
            if state.binder_published {
                return Ok(());
            }
        } else {
            let context = Box::into_raw(Box::new(Arc::clone(&self.inner))).cast();
            unsafe { publish(context, &ADB_MANAGER_INTERNAL_TABLE, release_service) }
                .map_err(|error| error.to_string())?;
            state.local_service_published = true;
        }
        binder::add_service("adb", self.binder.as_binder())
            .map_err(|error| format!("publish adb Binder: {error}"))?;
        state.binder_published = true;
        Ok(())
    }

    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        match phase {
            PHASE_ACTIVITY_MANAGER_READY => self.system_ready(),
            PHASE_BOOT_COMPLETED => self
                .inner
                .events
                .send(Event::BootCompleted, MessageOptions::default())
                .map_err(|error| format!("AdbService android.fg rejected bootCompleted: {error}")),
            _ => Ok(()),
        }
    }
}

fn contains_function(functions: &str, function: &str) -> bool {
    let Some(index) = functions.find(function) else {
        return false;
    };
    if index > 0 && functions.as_bytes()[index - 1] != b',' {
        return false;
    }
    let after = index + function.len();
    after == functions.len() || functions.as_bytes()[after] == b','
}

fn property_boolean(value: &str, fallback: bool) -> bool {
    if value.eq_ignore_ascii_case("1")
        || value.eq_ignore_ascii_case("y")
        || value.eq_ignore_ascii_case("yes")
        || value.eq_ignore_ascii_case("true")
        || value.eq_ignore_ascii_case("on")
    {
        true
    } else if value.eq_ignore_ascii_case("0")
        || value.eq_ignore_ascii_case("n")
        || value.eq_ignore_ascii_case("no")
        || value.eq_ignore_ascii_case("false")
        || value.eq_ignore_ascii_case("off")
    {
        false
    } else {
        fallback
    }
}

struct TransportRegistration {
    owner: Weak<Inner>,
    id: u64,
}

impl Drop for TransportRegistration {
    fn drop(&mut self) {
        if let Some(owner) = self.owner.upgrade() {
            lock(&owner.state).transports.remove(&self.id);
        }
    }
}

unsafe extern "C" fn is_adb_enabled(
    context: *mut c_void,
    transport_type: u8,
    enabled: *mut u8,
) -> i32 {
    let (Some(owner), Some(enabled)) = (
        context.cast::<Arc<Inner>>().as_ref(),
        enabled.as_mut(),
    ) else {
        return BAD_ARGUMENT;
    };
    let transport_type = match parse_transport_type(transport_type) {
        Some(kind) => kind,
        None => return BAD_ARGUMENT,
    };
    let state = lock(&owner.state);
    *enabled = u8::from(match transport_type {
        AdbTransportType::Usb => state.usb_enabled,
        AdbTransportType::Wifi => state.wifi_enabled,
    });
    OK
}

unsafe extern "C" fn register_transport(
    context: *mut c_void,
    callback: TransportCallback,
    registration: *mut *mut c_void,
) -> i32 {
    let (Some(owner), Some(registration)) = (
        context.cast::<Arc<Inner>>().as_ref(),
        registration.as_mut(),
    ) else {
        return BAD_ARGUMENT;
    };
    *registration = std::ptr::null_mut();
    if callback.context.is_null() {
        return BAD_ARGUMENT;
    }
    let mut state = lock(&owner.state);
    state.next_transport_id = state.next_transport_id.wrapping_add(1).max(1);
    let id = state.next_transport_id;
    state
        .transports
        .insert(id, Arc::new(RegisteredTransport(callback)));
    *registration = Box::into_raw(Box::new(TransportRegistration {
        owner: Arc::downgrade(owner),
        id,
    }))
    .cast();
    OK
}

unsafe extern "C" fn unregister_transport(_context: *mut c_void, registration: *mut c_void) {
    if !registration.is_null() {
        drop(Box::from_raw(registration.cast::<TransportRegistration>()));
    }
}

unsafe extern "C" fn set_adbd_enabled_for_transport(
    context: *mut c_void,
    enabled: u8,
    transport_type: u8,
) -> i32 {
    let Some(owner) = context.cast::<Arc<Inner>>().as_ref() else {
        return BAD_ARGUMENT;
    };
    let Some(transport_type) = parse_transport_type(transport_type) else {
        return BAD_ARGUMENT;
    };
    match owner.events.send(
        Event::SetAdbdForTransport {
            enabled: enabled != 0,
            transport_type,
        },
        MessageOptions::default(),
    ) {
        Ok(()) => OK,
        Err(_) => HANDLER_REJECTED,
    }
}

fn parse_transport_type(value: u8) -> Option<AdbTransportType> {
    match value {
        0 => Some(AdbTransportType::Usb),
        1 => Some(AdbTransportType::Wifi),
        _ => None,
    }
}

unsafe extern "C" fn release_service(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Arc<Inner>>()));
}

static ADB_MANAGER_INTERNAL_TABLE: AdbManagerInternalTable = AdbManagerInternalTable {
    is_adb_enabled,
    register_transport,
    unregister_transport,
    set_adbd_enabled_for_transport,
};
