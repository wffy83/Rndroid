// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! USB-reached state of API-34 `AdbDebuggingManager`.

#[cfg(native_services_image)]
use native_framework::native_system_properties;
use crate::{
    AdbConfirmationActivityError, AdbConfirmationHost, AdbConfirmationRequest,
    AdbConfirmationResource, AdbConfirmationServiceError,
};
use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine as _};
#[cfg(native_services_image)]
use native_framework::native_adb_manager_internal as native_adb_manager_internal_client;
use native_adb_manager_internal_client::AdbTransportType;
use native_atomic_file::{
    atomic_file_exists, delete_atomic_file, fail_atomic_write, finish_atomic_write,
    open_atomic_read, start_atomic_write,
};
use native_content_runtime::{
    ContentError, ContentObserverChange, ContentObserverRegistration,
    ContentObserverServiceEndpoint, ContentObserverTransport,
};
use native_content_settings_client::NativeAdbGlobalSettingsClient;
use native_handler_runtime::{
    Handler, MessageOptions, TypedEventDispatcher, TypedHandler,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::CString,
    io::{Read, Write},
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex, MutexGuard, Weak,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use xml::{
    reader::{EventReader, XmlEvent as ReaderEvent},
    writer::{EmitterConfig, XmlEvent as WriterEvent},
};

const TAG: &str = "AdbDebuggingManager";
const ADBD_SOCKET_PATH: &str = "/dev/socket/adbd";
const ADB_DIRECTORY: &str = "/data/misc/adb";
const ADB_KEYS_FILE: &str = "adb_keys";
const ADB_TEMP_KEYS_FILE: &str = "adb_temp_keys.xml";
const SYSTEM_KEY_FILE: &str = "/adb_keys";
const ADB_ALLOWED_CONNECTION_TIME_URI: &str =
    "content://settings/global/adb_allowed_connection_time";
const UPDATE_KEYSTORE_JOB_INTERVAL: i64 = 86_400_000;
const UPDATE_KEYSTORE_MIN_JOB_INTERVAL: i64 = 60_000;
const MSG_UPDATE_KEYSTORE: i32 = 9;
const AWAITING_USER_APPROVAL: i32 = 1;
const USER_ALLOWED: i32 = 2;
const USER_DENIED: i32 = 3;
const AUTOMATICALLY_ALLOWED: i32 = 4;
const DENIED_INVALID_KEY: i32 = 5;
const DISCONNECTED: i32 = 7;

extern "C" {
    fn native_adb_connection_changed_stats_write(
        last_connection_time_millis: i64,
        auth_window_millis: i64,
        state: i32,
        always_allow: bool,
    );
    fn native_adb_md5(data: *const u8, length: usize, digest: *mut u8) -> bool;
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Concrete dependencies retained by the same AdbDebuggingManager owner.
pub(super) struct AdbDebuggingDependencies {
    /// Original android.fg Handler; the manager creates its distinct Handler on that Looper.
    pub foreground_handler: Handler,
    /// Shared ContentResolver projection for auth-time read/observation.
    pub settings: NativeAdbGlobalSettingsClient,
    /// Sole ContentService observer endpoint.
    pub content_service: Arc<dyn ContentObserverServiceEndpoint>,
    /// System Context target SDK for ContentService registration.
    pub target_sdk: i32,
    /// Original Context/Package/AMS/ATMS confirmation route.
    pub confirmation_host: Arc<dyn AdbConfirmationHost>,
}

enum Event {
    SetEnabled {
        enabled: bool,
        transport_type: AdbTransportType,
    },
    SocketConnected,
    SocketDisconnected,
    PublicKey(String),
    AllowDebugging { always_allow: bool, key: String },
    DenyDebugging,
    ClearDebuggingKeys,
    ConnectedKey(String),
    DisconnectedKey(String),
    PersistKeyStore,
    UpdateKeyStore,
    AuthWindowChanged,
}

struct SocketWorker {
    stopped: Arc<AtomicBool>,
    socket: Arc<Mutex<Option<i32>>>,
    thread: Option<JoinHandle<()>>,
}

impl SocketWorker {
    fn start(events: TypedHandler<Event>) -> Result<Self, String> {
        let stopped = Arc::new(AtomicBool::new(false));
        let socket = Arc::new(Mutex::new(None));
        let thread_stopped = Arc::clone(&stopped);
        let thread_socket = Arc::clone(&socket);
        let thread = thread::Builder::new()
            .name(TAG.to_owned())
            .spawn(move || socket_loop(thread_stopped, thread_socket, events))
            .map_err(|error| format!("start AdbDebuggingManager socket thread: {error}"))?;
        Ok(Self {
            stopped,
            socket,
            thread: Some(thread),
        })
    }

    fn stop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        if let Some(fd) = *lock(&self.socket) {
            unsafe {
                libc::shutdown(fd, libc::SHUT_RDWR);
            }
        }
    }

    fn send_response(&self, response: &[u8]) {
        let Some(fd) = *lock(&self.socket) else {
            return;
        };
        let result = unsafe {
            libc::send(
                fd,
                response.as_ptr().cast(),
                response.len(),
                libc::MSG_NOSIGNAL,
            )
        };
        if result < 0 {
            log::error!(target: TAG, "Failed to write response: {}", std::io::Error::last_os_error());
        }
    }
}

impl Drop for SocketWorker {
    fn drop(&mut self) {
        self.stop();
        if let Some(thread) = self.thread.take() {
            if thread.thread().id() != thread::current().id() {
                let _ = thread.join();
            }
        }
    }
}

#[derive(Default)]
struct KeyStore {
    user_file: Option<PathBuf>,
    temp_file: Option<PathBuf>,
    system_keys: BTreeSet<String>,
    keys: BTreeMap<String, i64>,
}

impl KeyStore {
    fn load() -> (Self, bool) {
        let directory = Path::new(ADB_DIRECTORY);
        let user_file = directory.exists().then(|| directory.join(ADB_KEYS_FILE));
        let temp_file = directory.exists().then(|| directory.join(ADB_TEMP_KEYS_FILE));
        let mut store = Self {
            user_file,
            temp_file,
            system_keys: read_keys(Path::new(SYSTEM_KEY_FILE), true),
            keys: BTreeMap::new(),
        };
        store.read_temp_file();
        let existing = store
            .user_file
            .as_deref()
            .map(|path| read_keys(path, false))
            .unwrap_or_default();
        let now = wall_time_millis();
        let mut migrated_user_keys = false;
        for key in existing {
            if let std::collections::btree_map::Entry::Vacant(entry) = store.keys.entry(key) {
                entry.insert(now);
                migrated_user_keys = true;
            }
        }
        (store, migrated_user_keys)
    }

    fn read_temp_file(&mut self) {
        let Some(path) = self.temp_file.as_deref() else {
            return;
        };
        if !atomic_file_exists(path).unwrap_or(false) {
            return;
        }
        let mut input = match open_atomic_read(path) {
            Ok(input) => input,
            Err(error) => {
                log::error!(target: TAG, "Caught an IOException parsing the XML key file: {error}");
                return;
            }
        };
        let mut bytes = Vec::new();
        if let Err(error) = input.read_to_end(&mut bytes) {
            log::error!(target: TAG, "Caught an IOException parsing the XML key file: {error}");
            return;
        }
        for event in EventReader::new(bytes.as_slice()) {
            match event {
                Ok(ReaderEvent::StartElement {
                    name, attributes, ..
                }) if name.local_name == "adbKey" => {
                    let key = attributes
                        .iter()
                        .find(|attribute| attribute.name.local_name == "key")
                        .map(|attribute| attribute.value.clone());
                    let last = attributes
                        .iter()
                        .find(|attribute| attribute.name.local_name == "lastConnection")
                        .and_then(|attribute| attribute.value.parse::<i64>().ok());
                    if let (Some(key), Some(last)) = (key, last) {
                        self.keys.insert(key, last);
                    }
                }
                Ok(_) => {}
                Err(error) => {
                    log::error!(target: TAG, "Caught XML parser error in adb key file: {error}");
                    break;
                }
            }
        }
    }

    fn set_last_connection_time(&mut self, key: &str, when: i64) {
        if self.system_keys.contains(key) {
            return;
        }
        if self.keys.get(key).copied().unwrap_or(i64::MIN) < when {
            self.keys.insert(key.to_owned(), when);
        }
    }

    fn last_connection_time(&self, key: &str) -> i64 {
        self.keys.get(key).copied().unwrap_or(0)
    }

    fn filter_old_keys(&mut self, allowed_time: i64) -> bool {
        if allowed_time == 0 {
            return false;
        }
        let now = wall_time_millis();
        let before = self.keys.len();
        self.keys
            .retain(|_, last| now <= last.saturating_add(allowed_time));
        before != self.keys.len()
    }

    fn next_expiration(&self, allowed_time: i64) -> i64 {
        if allowed_time == 0 || self.keys.is_empty() {
            return -1;
        }
        let now = wall_time_millis();
        self.keys
            .values()
            .map(|last| last.saturating_add(allowed_time).saturating_sub(now).max(0))
            .min()
            .unwrap_or(-1)
    }

    fn persist(&mut self, allowed_time: i64) {
        self.filter_old_keys(allowed_time);
        if self.keys.is_empty() {
            if let Some(path) = self.user_file.as_deref() {
                let _ = delete_atomic_file(path);
            }
            if let Some(path) = self.temp_file.as_deref() {
                let _ = delete_atomic_file(path);
            }
            return;
        }
        if let Some(path) = self.temp_file.as_deref() {
            if let Err(error) = write_temp_keys(path, &self.keys) {
                log::error!(target: TAG, "Caught an exception writing the key map: {error}");
            }
        }
        if let Some(path) = self.user_file.as_deref() {
            if let Err(error) = write_user_keys(path, self.keys.keys()) {
                log::error!(target: TAG, "Error writing keys: {error}");
            }
        }
    }

    fn delete(&mut self) {
        self.keys.clear();
        if let Some(path) = self.user_file.as_deref() {
            let _ = delete_atomic_file(path);
        }
        if let Some(path) = self.temp_file.as_deref() {
            let _ = delete_atomic_file(path);
        }
    }
}

#[derive(Default)]
struct State {
    initialized: bool,
    usb_enabled: bool,
    wifi_enabled: bool,
    enabled_ref_count: i32,
    socket: Option<SocketWorker>,
    key_store: KeyStore,
    connected_keys: BTreeMap<String, i32>,
    pending_fingerprints: Option<String>,
    auth_registrations: Vec<ContentObserverRegistration>,
}

struct Inner {
    state: Mutex<State>,
    events: TypedHandler<Event>,
    settings: NativeAdbGlobalSettingsClient,
    content_service: Arc<dyn ContentObserverServiceEndpoint>,
    target_sdk: i32,
    confirmation_host: Arc<dyn AdbConfirmationHost>,
    auth_observer: Mutex<Option<Arc<AuthObserver>>>,
}

struct Dispatcher(Weak<Inner>);

impl TypedEventDispatcher<Event> for Dispatcher {
    fn dispatch(&self, event: Event) {
        let Some(inner) = self.0.upgrade() else {
            return;
        };
        if let Err(error) = inner.dispatch(event) {
            log::error!(target: TAG, "{error}");
        }
    }
}

impl Inner {
    fn dispatch(self: &Arc<Self>, event: Event) -> Result<(), String> {
        self.initialize_key_store();
        match event {
            Event::SetEnabled {
                enabled,
                transport_type: AdbTransportType::Usb,
            } => self.set_usb_enabled(enabled),
            Event::SetEnabled {
                enabled,
                transport_type: AdbTransportType::Wifi,
            } if !enabled => {
                let state = lock(&self.state);
                if !state.wifi_enabled {
                    Ok(())
                } else {
                    Err("active wireless AdbDebuggingManager disable is outside the USB path".to_owned())
                }
            }
            Event::SetEnabled {
                transport_type: AdbTransportType::Wifi,
                ..
            } => Err("wireless AdbDebuggingManager enable is outside the USB path".to_owned()),
            Event::SocketConnected | Event::SocketDisconnected => Ok(()),
            Event::ConnectedKey(key) => self.connected_key(key),
            Event::DisconnectedKey(key) => self.disconnected_key(key),
            Event::PersistKeyStore => self.persist_key_store(),
            Event::UpdateKeyStore => self.update_key_store(),
            Event::AuthWindowChanged => self.schedule_key_store_update(),
            Event::PublicKey(key) => self.confirm_public_key(key),
            Event::AllowDebugging { always_allow, key } => {
                self.allow_debugging(always_allow, key)
            }
            Event::DenyDebugging => self.deny_debugging(),
            Event::ClearDebuggingKeys => self.clear_debugging_keys(),
        }
    }

    fn initialize_key_store(&self) {
        let mut state = lock(&self.state);
        if !state.initialized {
            let (key_store, migrated_user_keys) = KeyStore::load();
            state.key_store = key_store;
            state.initialized = true;
            drop(state);
            if migrated_user_keys {
                self.send_persist_key_store();
            }
        }
    }

    fn set_usb_enabled(self: &Arc<Self>, enabled: bool) -> Result<(), String> {
        {
            let state = lock(&self.state);
            if state.usb_enabled == enabled {
                return Ok(());
            }
        }
        if enabled {
            self.start_debugging()?;
            lock(&self.state).usb_enabled = true;
        } else {
            self.stop_debugging()?;
            lock(&self.state).usb_enabled = false;
        }
        Ok(())
    }

    fn start_debugging(self: &Arc<Self>) -> Result<(), String> {
        {
            let mut state = lock(&self.state);
            state.enabled_ref_count += 1;
            if state.enabled_ref_count > 1 {
                return Ok(());
            }
        }
        let observer = lock(&self.auth_observer)
            .as_ref()
            .cloned()
            .ok_or_else(|| "AdbDebuggingManager auth observer unavailable".to_owned())?;
        let registration = match self.settings.register_allowed_connection_time_observer(
            self.content_service.clone(),
            observer,
            self.target_sdk,
        ) {
            Ok(registration) => registration,
            Err(error) => {
                lock(&self.state).enabled_ref_count -= 1;
                return Err(error);
            }
        };
        lock(&self.state).auth_registrations.push(registration);
        let socket = match SocketWorker::start(self.events.clone()) {
            Ok(socket) => socket,
            Err(error) => {
                lock(&self.state).enabled_ref_count -= 1;
                return Err(error);
            }
        };
        lock(&self.state).socket = Some(socket);
        self.update_key_store()
    }

    fn stop_debugging(&self) -> Result<(), String> {
        let mut state = lock(&self.state);
        state.enabled_ref_count -= 1;
        if state.enabled_ref_count > 0 {
            return Ok(());
        }
        if let Some(mut socket) = state.socket.take() {
            socket.stop();
            drop(socket);
        }
        if !state.connected_keys.is_empty() {
            let now = wall_time_millis();
            for key in state.connected_keys.keys().cloned().collect::<Vec<_>>() {
                state.key_store.set_last_connection_time(&key, now);
            }
            self.send_persist_key_store();
            state.connected_keys.clear();
        }
        drop(state);
        self.schedule_key_store_update()
    }

    fn connected_key(&self, key: String) -> Result<(), String> {
        if key.is_empty() {
            log::warn!(target: TAG, "Received a connected key message with an empty key");
            return Ok(());
        }
        let (last, always) = {
            let mut state = lock(&self.state);
            *state.connected_keys.entry(key.clone()).or_insert(0) += 1;
            state
                .key_store
                .set_last_connection_time(&key, wall_time_millis());
            (state.key_store.last_connection_time(&key), true)
        };
        self.send_persist_key_store();
        self.schedule_key_store_update()?;
        self.log_connection(last, AUTOMATICALLY_ALLOWED, always)
    }

    fn confirm_public_key(&self, key: String) -> Result<(), String> {
        let Some(fingerprints) = fingerprints(&key) else {
            let state = lock(&self.state);
            if let Some(socket) = state.socket.as_ref() {
                socket.send_response(b"NO");
            }
            drop(state);
            self.log_connection(0, DENIED_INVALID_KEY, false)?;
            return Ok(());
        };
        self.log_connection(0, AWAITING_USER_APPROVAL, false)?;
        lock(&self.state).pending_fingerprints = Some(fingerprints.clone());
        self.start_confirmation_for_key(&key, &fingerprints)
    }

    fn allow_debugging(&self, always_allow: bool, key: String) -> Result<(), String> {
        let Some(fingerprints) = fingerprints(&key) else {
            return Ok(());
        };
        let mut state = lock(&self.state);
        if state.pending_fingerprints.as_deref() != Some(fingerprints.as_str()) {
            log::error!(target: TAG, "Fingerprints do not match. Got {fingerprints}, expected {:?}", state.pending_fingerprints);
            return Ok(());
        }
        let Some(socket) = state.socket.as_ref() else {
            return Ok(());
        };
        socket.send_response(b"OK");
        if always_allow {
            state.connected_keys.entry(key.clone()).or_insert(1);
            state
                .key_store
                .set_last_connection_time(&key, wall_time_millis());
            self.send_persist_key_store();
            drop(state);
            self.schedule_key_store_update()?;
        } else {
            drop(state);
        }
        self.log_connection_for_key(&key, USER_ALLOWED, always_allow)
    }

    fn deny_debugging(&self) -> Result<(), String> {
        let state = lock(&self.state);
        let Some(socket) = state.socket.as_ref() else {
            return Ok(());
        };
        log::warn!(target: TAG, "Denying adb confirmation");
        socket.send_response(b"NO");
        drop(state);
        self.log_connection(0, USER_DENIED, false)
    }

    fn clear_debugging_keys(&self) -> Result<(), String> {
        let mut state = lock(&self.state);
        state.connected_keys.clear();
        state.key_store.delete();
        self.events.handler().remove_messages(MSG_UPDATE_KEYSTORE);
        let usb_enabled = state.usb_enabled;
        drop(state);
        if self.settings.disconnect_sessions_on_revoke()? && usb_enabled {
            match cycle_adbd() {
                Ok(()) => {}
                Err(CycleAdbdError::Timeout(error)) => {
                    log::error!(target: TAG, "Timeout occurred waiting for adbd to cycle: {error}");
                    self.settings
                        .put_usb_enabled(false)
                        .map_err(|error| error.to_string())?;
                }
                Err(CycleAdbdError::Property(error)) => return Err(error),
            }
        }
        Ok(())
    }

    fn start_confirmation_for_key(
        &self,
        key: &str,
        fingerprints: &str,
    ) -> Result<(), String> {
        let user_id = self.confirmation_host.current_user_id()?;
        let resource = if self.confirmation_host.user_is_admin(user_id)? {
            AdbConfirmationResource::AdminUser
        } else {
            AdbConfirmationResource::SecondaryUser
        };
        let flattened = self.confirmation_host.configured_component(resource)?;
        let (package_name, class_name) = parse_component(&flattened).ok_or_else(|| {
            format!("invalid ADB confirmation component {flattened}")
        })?;
        let request = AdbConfirmationRequest {
            package_name: &package_name,
            class_name: &class_name,
            user_id,
            public_key: key,
            fingerprints,
        };
        if self.confirmation_host.resolve_activity(&request)? {
            match self.confirmation_host.start_activity(&request) {
                Ok(()) => return Ok(()),
                Err(AdbConfirmationActivityError::NotFound(error)) => {
                    log::error!(target: TAG, "unable to start adb whitelist activity: {flattened}: {error}");
                }
                Err(AdbConfirmationActivityError::Other(error)) => return Err(error),
            }
        }
        match self.confirmation_host.start_service(&request) {
            Ok(true) => Ok(()),
            Ok(false) => {
                log::error!(target: TAG, "unable to start customAdbPublicKeyConfirmation[SecondaryUser]Component {flattened} as an Activity or a Service");
                Ok(())
            }
            Err(AdbConfirmationServiceError::Security(error)) => {
                log::error!(target: TAG, "unable to start adb whitelist service: {flattened}: {error}");
                log::error!(target: TAG, "unable to start customAdbPublicKeyConfirmation[SecondaryUser]Component {flattened} as an Activity or a Service");
                Ok(())
            }
            Err(AdbConfirmationServiceError::Other(error)) => Err(error),
        }
    }

    fn disconnected_key(&self, key: String) -> Result<(), String> {
        if key.is_empty() {
            log::warn!(target: TAG, "Received a disconnected key message with an empty key");
            return self.log_connection(0, DISCONNECTED, false);
        }
        let (last, always, persist) = {
            let mut state = lock(&self.state);
            let Some(ref_count) = state.connected_keys.get_mut(&key) else {
                return self.log_connection(
                    state.key_store.last_connection_time(&key),
                    DISCONNECTED,
                    false,
                );
            };
            *ref_count -= 1;
            let persist = *ref_count == 0;
            if persist {
                state.connected_keys.remove(&key);
                state
                    .key_store
                    .set_last_connection_time(&key, wall_time_millis());
            }
            (state.key_store.last_connection_time(&key), true, persist)
        };
        if persist {
            self.send_persist_key_store();
            self.schedule_key_store_update()?;
        }
        self.log_connection(last, DISCONNECTED, always)
    }

    fn send_persist_key_store(&self) {
        if let Err(error) = self
            .events
            .send(Event::PersistKeyStore, MessageOptions::default())
        {
            log::error!(target: TAG, "AdbDebuggingManager Handler rejected key persistence: {error}");
        }
    }

    fn persist_key_store(&self) -> Result<(), String> {
        let allowed = self.settings.allowed_connection_time_millis()?;
        lock(&self.state).key_store.persist(allowed);
        Ok(())
    }

    fn update_key_store(&self) -> Result<(), String> {
        let mut state = lock(&self.state);
        if !state.connected_keys.is_empty() {
            let now = wall_time_millis();
            for key in state.connected_keys.keys().cloned().collect::<Vec<_>>() {
                state.key_store.set_last_connection_time(&key, now);
            }
            self.send_persist_key_store();
        } else if !state.key_store.keys.is_empty() {
            let allowed = self.settings.allowed_connection_time_millis()?;
            if state.key_store.filter_old_keys(allowed) {
                self.send_persist_key_store();
            }
        }
        drop(state);
        self.schedule_key_store_update()
    }

    fn schedule_key_store_update(&self) -> Result<(), String> {
        self.events.handler().remove_messages(MSG_UPDATE_KEYSTORE);
        let allowed = self.settings.allowed_connection_time_millis()?;
        let expiration = lock(&self.state).key_store.next_expiration(allowed);
        if expiration < 0 {
            return Ok(());
        }
        let delay = if expiration == 0 {
            0
        } else {
            expiration
                .min(UPDATE_KEYSTORE_JOB_INTERVAL)
                .max(UPDATE_KEYSTORE_MIN_JOB_INTERVAL)
        };
        self.events
            .send_delayed(
                Event::UpdateKeyStore,
                delay as u64,
                MessageOptions {
                    what: MSG_UPDATE_KEYSTORE,
                    ..MessageOptions::default()
                },
            )
            .map_err(|error| format!("schedule AdbDebuggingManager key update: {error}"))
    }

    fn log_connection(&self, last: i64, state: i32, always: bool) -> Result<(), String> {
        let window = self.settings.allowed_connection_time_millis()?;
        unsafe { native_adb_connection_changed_stats_write(last, window, state, always) };
        Ok(())
    }

    fn log_connection_for_key(
        &self,
        key: &str,
        connection_state: i32,
        always_allow: bool,
    ) -> Result<(), String> {
        let last = lock(&self.state).key_store.last_connection_time(key);
        self.log_connection(last, connection_state, always_allow)
    }
}

static NEXT_OBSERVER_ID: AtomicU64 = AtomicU64::new(1 << 32);

struct AuthObserver {
    id: u64,
    binder: native_content_runtime::ContentObserverBinderState,
    dispatch: Arc<AuthObserverDispatch>,
}

struct AuthObserverDispatch {
    inner: Weak<Inner>,
}

impl ContentObserverTransport for AuthObserver {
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

impl native_content_runtime::ContentObserverDispatch for AuthObserverDispatch {
    fn dispatch(&self, change: ContentObserverChange) -> Result<(), ContentError> {
        let Some(inner) = self.inner.upgrade() else {
            return Ok(());
        };
        if change
            .uris
            .iter()
            .any(|uri| uri.encoded() == ADB_ALLOWED_CONNECTION_TIME_URI)
        {
            inner
                .events
                .send(Event::AuthWindowChanged, MessageOptions::default())
                .map_err(|error| ContentError::Operation(format!(
                    "AdbDebuggingManager Handler rejected auth-time change: {error}"
                )))?;
        }
        Ok(())
    }

}

/// Same-owner secure debugging manager used by AdbService's boot and live USB transitions.
pub(super) struct NativeAdbDebuggingManager {
    inner: Arc<Inner>,
}

impl NativeAdbDebuggingManager {
    /// Constructs the original distinct Handler; key files remain lazy until its first message.
    pub(super) fn new(dependencies: AdbDebuggingDependencies) -> Arc<Self> {
        let handler = dependencies
            .foreground_handler
            .create_handler(false, false);
        let inner = Arc::new_cyclic(|weak| Inner {
            state: Mutex::new(State::default()),
            events: handler.clone().typed(Arc::new(Dispatcher(weak.clone()))),
            settings: dependencies.settings,
            content_service: dependencies.content_service,
            target_sdk: dependencies.target_sdk,
            confirmation_host: dependencies.confirmation_host,
            auth_observer: Mutex::new(None),
        });
        *lock(&inner.auth_observer) = Some(Arc::new(AuthObserver {
            id: NEXT_OBSERVER_ID.fetch_add(1, Ordering::Relaxed),
            binder: native_content_runtime::ContentObserverBinderState::default(),
            dispatch: Arc::new(AuthObserverDispatch {
                inner: Arc::downgrade(&inner),
            }),
        }));
        Arc::new(Self { inner })
    }

    /// Enqueues the original transport-specific Handler message.
    pub(super) fn set_adb_enabled(
        &self,
        enabled: bool,
        transport_type: AdbTransportType,
    ) -> Result<(), String> {
        self.inner
            .events
            .send(
                Event::SetEnabled {
                    enabled,
                    transport_type,
                },
                MessageOptions::default(),
            )
            .map_err(|error| format!("AdbDebuggingManager Handler rejected enable: {error}"))
    }

    pub(super) fn allow_debugging(
        &self,
        always_allow: bool,
        key: String,
    ) -> Result<(), String> {
        self.inner
            .events
            .send(
                Event::AllowDebugging { always_allow, key },
                MessageOptions::default(),
            )
            .map_err(|error| format!("AdbDebuggingManager Handler rejected allow: {error}"))
    }

    pub(super) fn deny_debugging(&self) -> Result<(), String> {
        self.inner
            .events
            .send(Event::DenyDebugging, MessageOptions::default())
            .map_err(|error| format!("AdbDebuggingManager Handler rejected deny: {error}"))
    }

    pub(super) fn clear_debugging_keys(&self) -> Result<(), String> {
        self.inner
            .events
            .send(Event::ClearDebuggingKeys, MessageOptions::default())
            .map_err(|error| format!("AdbDebuggingManager Handler rejected clear: {error}"))
    }
}

fn socket_loop(
    stopped: Arc<AtomicBool>,
    socket_slot: Arc<Mutex<Option<i32>>>,
    events: TypedHandler<Event>,
) {
    while !stopped.load(Ordering::Acquire) {
        let socket = match connect_adbd_socket() {
            Ok(socket) => socket,
            Err(error) => {
                log::error!(target: TAG, "Caught an exception opening the socket: {error}");
                thread::sleep(Duration::from_secs(1));
                continue;
            }
        };
        *lock(&socket_slot) = Some(socket.as_raw_fd());
        let _ = events.send(Event::SocketConnected, MessageOptions::default());
        listen_to_socket(&socket, &events);
        *lock(&socket_slot) = None;
        let _ = events.send(Event::SocketDisconnected, MessageOptions::default());
        if !stopped.load(Ordering::Acquire) {
            thread::sleep(Duration::from_secs(1));
        }
    }
}

fn connect_adbd_socket() -> std::io::Result<OwnedFd> {
    let fd = unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC, 0) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let socket = unsafe { OwnedFd::from_raw_fd(fd) };
    let mut address: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    address.sun_family = libc::AF_UNIX as libc::sa_family_t;
    let path = CString::new(ADBD_SOCKET_PATH).expect("fixed adbd socket path");
    if path.as_bytes_with_nul().len() > address.sun_path.len() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "adbd socket path exceeds sockaddr_un",
        ));
    }
    unsafe {
        std::ptr::copy_nonoverlapping(
            path.as_ptr(),
            address.sun_path.as_mut_ptr(),
            path.as_bytes_with_nul().len(),
        );
    }
    let length = (std::mem::size_of::<libc::sa_family_t>() + path.as_bytes_with_nul().len())
        as libc::socklen_t;
    let result = unsafe {
        libc::connect(
            socket.as_raw_fd(),
            (&address as *const libc::sockaddr_un).cast(),
            length,
        )
    };
    if result != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(socket)
}

fn listen_to_socket(socket: &OwnedFd, events: &TypedHandler<Event>) {
    let mut buffer = vec![0_u8; 65_536];
    loop {
        let count = unsafe {
            libc::recv(
                socket.as_raw_fd(),
                buffer.as_mut_ptr().cast(),
                buffer.len(),
                0,
            )
        };
        if count < 2 {
            log::warn!(target: TAG, "Read failed with count {count}");
            break;
        }
        let bytes = &buffer[..count as usize];
        let event = match &bytes[..2] {
            b"PK" => Some(Event::PublicKey(String::from_utf8_lossy(&bytes[2..]).into_owned())),
            b"DC" => Some(Event::DisconnectedKey(
                String::from_utf8_lossy(&bytes[2..]).into_owned(),
            )),
            b"CK" => Some(Event::ConnectedKey(
                String::from_utf8_lossy(&bytes[2..]).into_owned(),
            )),
            b"WE" | b"WF" if bytes.len() >= 3 && bytes[2] == AdbTransportType::Usb as u8 => {
                let key = String::from_utf8_lossy(&bytes[3..]).into_owned();
                if &bytes[..2] == b"WE" {
                    Some(Event::ConnectedKey(key))
                } else {
                    Some(Event::DisconnectedKey(key))
                }
            }
            b"WE" | b"WF" => None,
            _ => {
                log::error!(target: TAG, "Wrong message: {}", String::from_utf8_lossy(&bytes[..2]));
                break;
            }
        };
        if let Some(event) = event {
            if events.send(event, MessageOptions::default()).is_err() {
                break;
            }
        }
    }
}

fn read_keys(path: &Path, trim: bool) -> BTreeSet<String> {
    let mut keys = BTreeSet::new();
    let Ok(contents) = std::fs::read_to_string(path) else {
        return keys;
    };
    for line in contents.lines() {
        let key = if trim { line.trim() } else { line };
        if !key.is_empty() {
            keys.insert(key.to_owned());
        }
    }
    keys
}

fn fingerprints(key: &str) -> Option<String> {
    let encoded = key.split_whitespace().next()?;
    let decoded = BASE64_STANDARD.decode(encoded.as_bytes()).ok()?;
    let mut digest = [0_u8; 16];
    if !unsafe { native_adb_md5(decoded.as_ptr(), decoded.len(), digest.as_mut_ptr()) } {
        return None;
    }
    Some(
        digest
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect::<Vec<_>>()
            .join(":"),
    )
}

fn parse_component(flattened: &str) -> Option<(String, String)> {
    let (package_name, class_name) = flattened.split_once('/')?;
    if package_name.is_empty() || class_name.is_empty() {
        return None;
    }
    let class_name = if class_name.starts_with('.') {
        format!("{package_name}{class_name}")
    } else {
        class_name.to_owned()
    };
    Some((package_name.to_owned(), class_name))
}

fn write_temp_keys(path: &Path, keys: &BTreeMap<String, i64>) -> std::io::Result<()> {
    let (mut output, _) = start_atomic_write(path)?;
    let result = (|| {
        let mut writer = EmitterConfig::new()
            .write_document_declaration(true)
            .create_writer(&mut output);
        writer
            .write(WriterEvent::start_element("keyStore").attr("version", "1"))
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::Other, error))?;
        for (key, last) in keys {
            let last = last.to_string();
            writer
                .write(
                    WriterEvent::start_element("adbKey")
                        .attr("key", key)
                        .attr("lastConnection", &last),
                )
                .map_err(|error| std::io::Error::new(std::io::ErrorKind::Other, error))?;
            writer
                .write(WriterEvent::end_element())
                .map_err(|error| std::io::Error::new(std::io::ErrorKind::Other, error))?;
        }
        writer
            .write(WriterEvent::end_element())
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::Other, error))
    })();
    match result {
        Ok(()) => finish_atomic_write(path, &output),
        Err(error) => {
            let _ = fail_atomic_write(path, &output);
            Err(error)
        }
    }
}

fn write_user_keys<'a>(path: &Path, keys: impl Iterator<Item = &'a String>) -> std::io::Result<()> {
    let (mut output, _) = start_atomic_write(path)?;
    let result = (|| {
        for key in keys {
            output.write_all(key.as_bytes())?;
            output.write_all(b"\n")?;
        }
        Ok(())
    })();
    match result {
        Ok(()) => {
            finish_atomic_write(path, &output)?;
            use std::os::unix::ffi::OsStrExt;
            let path = CString::new(path.as_os_str().as_bytes())
                .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, error))?;
            if unsafe { libc::chmod(path.as_ptr(), 0o640) } != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        }
        Err(error) => {
            let _ = fail_atomic_write(path, &output);
            Err(error)
        }
    }
}

fn wall_time_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(i64::MAX as u128) as i64
}

enum CycleAdbdError {
    Timeout(String),
    Property(String),
}

fn cycle_adbd() -> Result<(), CycleAdbdError> {
    native_framework::native_system_properties_values_owner::SystemProperties::set_str("ctl.stop", "adbd")
        .map_err(|error| CycleAdbdError::Property(error.to_string()))?;
    wait_for_adbd_state("stopped")?;
    native_framework::native_system_properties_values_owner::SystemProperties::set_str("ctl.start", "adbd")
        .map_err(|error| CycleAdbdError::Property(error.to_string()))?;
    wait_for_adbd_state("running")
}

fn wait_for_adbd_state(expected: &str) -> Result<(), CycleAdbdError> {
    let multiplier = native_system_properties::get_int("ro.hw_timeout_multiplier", 1)
        .map_err(|error| CycleAdbdError::Property(error.to_string()))?
        .max(1) as u64;
    let timeout = Duration::from_millis(5_000_u64.saturating_mul(multiplier));
    let start = Instant::now();
    loop {
        let state = native_system_properties::get("init.svc.adbd")
            .map_err(|error| CycleAdbdError::Property(error.to_string()))?;
        if state == expected {
            return Ok(());
        }
        if start.elapsed() >= timeout {
            return Err(CycleAdbdError::Timeout(format!(
                "Service adbd currently {state}; waited {timeout:?} for {expected}"
            )));
        }
        thread::sleep(Duration::from_millis(50));
    }
}
