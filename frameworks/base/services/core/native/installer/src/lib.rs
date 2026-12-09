// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/pm/Installer.java
// Copyright (C) 2008 The Android Open Source Project

//! Native form of API-34 `com.android.server.pm.Installer`.
//!
//! The mature installd process remains the authority. This owner retains Android's one
//! death-linked `IInstalld` client, ten-second readiness gate, immediate death reconnect and
//! one-second failed-connect retry on the process-shared `android.bg` Handler.

use native_framework::native_handler_runtime::{Handler, MessageOptions, TypedHandler};
use std::ffi::{c_char, c_void, CStr, CString};
use std::ptr;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const CONNECT_RETRY_DELAY_MILLIS: u64 = 1_000;
const CONNECT_WAIT_MILLIS: u64 = 10_000;
const ERROR_CAPACITY: usize = 512;
const EVENT_DISCONNECTED: i32 = 1;
const EVENT_CONNECTED: i32 = 2;
const EVENT_RETRY_REQUIRED: i32 = 3;

#[repr(C)]
struct NativeInstallerBridge {
    _private: [u8; 0],
}

#[derive(Clone, Copy)]
struct Reconnect;

#[derive(Default)]
struct ReadinessState {
    connected: bool,
    stopped: bool,
    scheduling_error: Option<String>,
}

struct Readiness {
    state: Mutex<ReadinessState>,
    changed: Condvar,
}

impl Readiness {
    fn new() -> Self {
        Self {
            state: Mutex::new(ReadinessState::default()),
            changed: Condvar::new(),
        }
    }
}

#[derive(Default)]
struct BridgeSlotState {
    bridge: usize,
    reconnect_calls: usize,
    stopping: bool,
}

struct BridgeSlot {
    state: Mutex<BridgeSlotState>,
    idle: Condvar,
}

impl BridgeSlot {
    fn new() -> Self {
        Self {
            state: Mutex::new(BridgeSlotState::default()),
            idle: Condvar::new(),
        }
    }

    fn publish(&self, bridge: *mut NativeInstallerBridge) {
        lock_unpoisoned(&self.state).bridge = bridge as usize;
    }

    fn acquire_reconnect(&self) -> Option<*mut NativeInstallerBridge> {
        let mut state = lock_unpoisoned(&self.state);
        if state.stopping || state.bridge == 0 {
            return None;
        }
        state.reconnect_calls += 1;
        Some(state.bridge as *mut NativeInstallerBridge)
    }

    fn release_reconnect(&self) {
        let mut state = lock_unpoisoned(&self.state);
        state.reconnect_calls -= 1;
        if state.reconnect_calls == 0 {
            self.idle.notify_all();
        }
    }

    fn begin_stop(&self) -> *mut NativeInstallerBridge {
        let mut state = lock_unpoisoned(&self.state);
        state.stopping = true;
        while state.reconnect_calls != 0 {
            state = self
                .idle
                .wait(state)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        let bridge = state.bridge as *mut NativeInstallerBridge;
        state.bridge = 0;
        bridge
    }
}

struct CallbackContext {
    readiness: Arc<Readiness>,
    retry_handler: TypedHandler<Reconnect>,
}

/// Six counters returned by API-34 `Installer.getUserSize` in `PackageStats` field order.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct InstallerUserSize {
    /// Installed code bytes.
    pub code_bytes: i64,
    /// Internal application-data bytes.
    pub data_bytes: i64,
    /// Internal cache bytes.
    pub cache_bytes: i64,
    /// External code/OBB bytes.
    pub external_code_bytes: i64,
    /// External application-data bytes.
    pub external_data_bytes: i64,
    /// External cache bytes.
    pub external_cache_bytes: i64,
}

/// Process-shared Installer lifecycle and its narrow current installd method surface.
pub struct NativeInstaller {
    bridge: *mut NativeInstallerBridge,
    bridge_slot: Arc<BridgeSlot>,
    readiness: Arc<Readiness>,
    _callback_context: Box<CallbackContext>,
}

// SAFETY: the C++ state serializes its connection and Binder references; Rust readiness and
// teardown state use Mutex/Condvar, and Drop waits for an in-flight Handler reconnect call.
unsafe impl Send for NativeInstaller {}
// SAFETY: all shared operations use the synchronization described above and IInstalld is a
// thread-safe Binder proxy.
unsafe impl Sync for NativeInstaller {}

impl NativeInstaller {
    /// Constructs Installer on the already-owned process `android.bg` Handler; no thread is made.
    pub fn new(background_handler: &Handler) -> Result<Self, String> {
        let readiness = Arc::new(Readiness::new());
        let bridge_slot = Arc::new(BridgeSlot::new());
        let retry_slot = Arc::clone(&bridge_slot);
        let retry_handler = background_handler.typed(Arc::new(move |Reconnect| {
                let Some(bridge) = retry_slot.acquire_reconnect() else {
                    return;
                };
                let mut error = [0 as c_char; ERROR_CAPACITY];
                // SAFETY: acquire_reconnect pins bridge teardown until this synchronous call returns.
                unsafe {
                    native_installer_connect(bridge, error.as_mut_ptr(), error.len());
                }
                retry_slot.release_reconnect();
            }));
        let mut callback_context = Box::new(CallbackContext {
            readiness: Arc::clone(&readiness),
            retry_handler,
        });
        let mut bridge = ptr::null_mut();
        let mut error = [0 as c_char; ERROR_CAPACITY];
        // SAFETY: callback_context is boxed and remains live at the stable address until Drop
        // first stops the bridge, which synchronizes with every lifecycle callback.
        let result = unsafe {
            native_installer_create(
                installer_lifecycle_callback,
                (&mut *callback_context as *mut CallbackContext).cast(),
                &mut bridge,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        bridge_result("construct", result, &error)?;
        if bridge.is_null() {
            return Err("Native Installer construction returned a null bridge".to_owned());
        }
        bridge_slot.publish(bridge);
        Ok(Self {
            bridge,
            bridge_slot,
            readiness,
            _callback_context: callback_context,
        })
    }

    /// Starts the initial synchronous service-manager lookup, matching `Installer.onStart`.
    ///
    /// An unavailable daemon is not a start failure: the lifecycle posts its one-second retry and
    /// direct calls enforce the independent ten-second readiness bound.
    pub fn start(&self) {
        let mut error = [0 as c_char; ERROR_CAPACITY];
        // SAFETY: self owns the live bridge for this synchronous call.
        unsafe {
            native_installer_connect(self.bridge, error.as_mut_ptr(), error.len());
        }
    }

    /// Refreshes installd's vold mount snapshot after waiting at most ten seconds for readiness.
    pub fn invalidate_mounts(&self) -> Result<(), String> {
        self.await_ready()?;
        let mut error = [0 as c_char; ERROR_CAPACITY];
        // SAFETY: self owns the live bridge and initialized output buffer.
        let result = unsafe {
            native_installer_invalidate_mounts(self.bridge, error.as_mut_ptr(), error.len())
        };
        bridge_result("invalidateMounts", result, &error)
    }

    /// Returns installd's live quota support decision for one exact volume UUID.
    pub fn is_quota_supported(&self, volume_uuid: Option<&str>) -> Result<bool, String> {
        self.await_ready()?;
        let volume_uuid = optional_c_string(volume_uuid)?;
        let mut supported = false;
        let mut error = [0 as c_char; ERROR_CAPACITY];
        // SAFETY: all pointers remain live for the synchronous transaction.
        let result = unsafe {
            native_installer_is_quota_supported(
                self.bridge,
                optional_ptr(volume_uuid.as_ref()),
                &mut supported,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        bridge_result("isQuotaSupported", result, &error)?;
        Ok(supported)
    }

    /// Returns installd's six exact per-user size counters for the supplied app IDs and flags.
    pub fn get_user_size(
        &self,
        volume_uuid: Option<&str>,
        user_id: i32,
        flags: i32,
        app_ids: &[i32],
    ) -> Result<InstallerUserSize, String> {
        self.await_ready()?;
        let volume_uuid = optional_c_string(volume_uuid)?;
        let mut sizes = [0_i64; 6];
        let mut error = [0 as c_char; ERROR_CAPACITY];
        // SAFETY: input slices and the fixed six-element result remain live for the synchronous
        // Binder transaction, and the bridge validates their lengths before access.
        let result = unsafe {
            native_installer_get_user_size(
                self.bridge,
                optional_ptr(volume_uuid.as_ref()),
                user_id,
                flags,
                if app_ids.is_empty() {
                    ptr::null()
                } else {
                    app_ids.as_ptr()
                },
                app_ids.len(),
                sizes.as_mut_ptr(),
                sizes.len(),
                error.as_mut_ptr(),
                error.len(),
            )
        };
        bridge_result("getUserSize", result, &error)?;
        Ok(InstallerUserSize {
            code_bytes: sizes[0],
            data_bytes: sizes[1],
            cache_bytes: sizes[2],
            external_code_bytes: sizes[3],
            external_data_bytes: sizes[4],
            external_cache_bytes: sizes[5],
        })
    }

    /// CacheQuotaStrategy's exact Installer.setAppQuota call. Its caller supplies the Java
    /// UserHandle-derived user/app IDs in the original order and retains quota-map authority.
    pub fn set_app_quota(&self, volume_uuid: Option<&str>, user_id: i32, app_id: i32,
        cache_quota: i64) -> Result<(), String> {
        self.await_ready()?;
        let volume_uuid = optional_c_string(volume_uuid)?;
        let mut error = [0 as c_char; ERROR_CAPACITY];
        let result = unsafe { native_installer_set_app_quota(self.bridge,
            optional_ptr(volume_uuid.as_ref()), user_id, app_id, cache_quota,
            error.as_mut_ptr(), error.len()) };
        bridge_result("setAppQuota", result, &error)
    }

    /// Deletes cache on one volume until installd observes `target_free_bytes` available.
    ///
    /// Flag interpretation remains entirely with API-34 installd. Package owns the ordered
    /// free-storage policy and decides which invocations are best-effort.
    pub fn free_cache(
        &self,
        volume_uuid: Option<&str>,
        target_free_bytes: i64,
        flags: i32,
    ) -> Result<(), String> {
        self.await_ready()?;
        let volume_uuid = optional_c_string(volume_uuid)?;
        let mut error = [0 as c_char; ERROR_CAPACITY];
        // SAFETY: the optional UUID and error buffer remain live for the synchronous Binder call.
        let result = unsafe {
            native_installer_free_cache(
                self.bridge,
                optional_ptr(volume_uuid.as_ref()),
                target_free_bytes,
                flags,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        bridge_result("freeCache", result, &error)
    }

    fn await_ready(&self) -> Result<(), String> {
        let deadline = Instant::now() + Duration::from_millis(CONNECT_WAIT_MILLIS);
        let mut state = lock_unpoisoned(&self.readiness.state);
        loop {
            if state.connected {
                return Ok(());
            }
            if state.stopped {
                return Err("Installer lifecycle is stopped".to_owned());
            }
            if let Some(error) = state.scheduling_error.as_ref() {
                return Err(error.clone());
            }
            let now = Instant::now();
            if now >= deadline {
                return Err("time out waiting for the installer to be ready".to_owned());
            }
            let (next, timed_out) = self
                .readiness
                .changed
                .wait_timeout(state, deadline.saturating_duration_since(now))
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state = next;
            if timed_out.timed_out() && !state.connected {
                return Err("time out waiting for the installer to be ready".to_owned());
            }
        }
    }
}

impl Drop for NativeInstaller {
    fn drop(&mut self) {
        {
            let mut state = lock_unpoisoned(&self.readiness.state);
            state.connected = false;
            state.stopped = true;
            self.readiness.changed.notify_all();
        }
        let bridge = self.bridge_slot.begin_stop();
        if bridge.is_null() {
            return;
        }
        // SAFETY: begin_stop excludes Handler reconnect calls; stop synchronizes with death
        // callbacks before destroy releases the final C++ state and callback context reference.
        unsafe {
            native_installer_stop(bridge);
            native_installer_destroy(bridge);
        }
        self.bridge = ptr::null_mut();
    }
}

extern "C" fn installer_lifecycle_callback(context: *mut c_void, event: i32) {
    if context.is_null() {
        return;
    }
    // SAFETY: the bridge owns this callback only while NativeInstaller's boxed context is live;
    // its Stop operation serializes callback removal with this invocation.
    let context = unsafe { &*(context as *const CallbackContext) };
    match event {
        EVENT_DISCONNECTED => {
            let mut state = lock_unpoisoned(&context.readiness.state);
            state.connected = false;
            context.readiness.changed.notify_all();
        }
        EVENT_CONNECTED => {
            let mut state = lock_unpoisoned(&context.readiness.state);
            state.connected = true;
            state.scheduling_error = None;
            context.readiness.changed.notify_all();
        }
        EVENT_RETRY_REQUIRED => {
            if let Err(error) = context.retry_handler.send_delayed(
                Reconnect,
                CONNECT_RETRY_DELAY_MILLIS,
                MessageOptions::default(),
            ) {
                let mut state = lock_unpoisoned(&context.readiness.state);
                state.scheduling_error =
                    Some(format!("android.bg rejected Installer reconnect: {error}"));
                context.readiness.changed.notify_all();
            }
        }
        _ => {}
    }
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn optional_c_string(value: Option<&str>) -> Result<Option<CString>, String> {
    value
        .map(|value| {
            CString::new(value)
                .map_err(|_| "installd volume UUID contains an embedded NUL".to_owned())
        })
        .transpose()
}

fn optional_ptr(value: Option<&CString>) -> *const c_char {
    value.map_or(ptr::null(), |value| value.as_ptr())
}

fn bridge_result(operation: &str, result: i32, error: &[c_char]) -> Result<(), String> {
    if result == 0 {
        return Ok(());
    }
    // SAFETY: every bridge writer NUL-terminates the initialized fixed-capacity buffer.
    let message = unsafe { CStr::from_ptr(error.as_ptr()) }.to_string_lossy();
    Err(format!("installd {operation} failed ({result}): {message}"))
}

extern "C" {
    fn native_installer_create(
        callback: extern "C" fn(*mut c_void, i32),
        callback_context: *mut c_void,
        bridge: *mut *mut NativeInstallerBridge,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_installer_destroy(bridge: *mut NativeInstallerBridge);
    fn native_installer_connect(
        bridge: *mut NativeInstallerBridge,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_installer_stop(bridge: *mut NativeInstallerBridge);
    fn native_installer_invalidate_mounts(
        bridge: *mut NativeInstallerBridge,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_installer_is_quota_supported(
        bridge: *mut NativeInstallerBridge,
        volume_uuid: *const c_char,
        supported: *mut bool,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_installer_get_user_size(
        bridge: *mut NativeInstallerBridge,
        volume_uuid: *const c_char,
        user_id: i32,
        flags: i32,
        app_ids: *const i32,
        app_id_count: usize,
        sizes: *mut i64,
        size_count: usize,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_installer_set_app_quota(
        bridge: *mut NativeInstallerBridge,
        volume_uuid: *const c_char,
        user_id: i32,
        app_id: i32,
        cache_quota: i64,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_installer_free_cache(
        bridge: *mut NativeInstallerBridge,
        volume_uuid: *const c_char,
        target_free_bytes: i64,
        flags: i32,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
}
