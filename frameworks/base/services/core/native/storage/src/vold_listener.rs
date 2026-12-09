// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! StorageManager's direct API-34 `IVold` producer.
//!
//! The C++ bridge owns only Binder lifetime. Listener facts enter under the Storage owner lock;
//! asynchronous effects use Storage's Handler. Startup connects inline and delayed connection
//! retries use the existing shared BackgroundThread Handler, never a new worker thread.
//! The final VolumeInfo/FUSE replay boundary is supplied by StorageManager's existing lifecycle:
//! IVold has no query that can reconstruct either of those complete facts after `setListener`.

#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
#[cfg(native_services_image)]
use crate::native_user_manager_internal as native_user_manager_internal_client;
#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::storage_session_controller::{
    ExternalStorageServiceResetFailureKiller, ExternalStorageSessionResetBinder,
    NativeStorageSessionControllerResetAdapter, NativeStorageSessionControllerResetAttachment,
    StorageSessionControllerResetSessionSink, StorageSessionVolumeMount,
};
use super::settings::StorageSettings;
use super::system_server::{
    StorageManagerMutationEndpoint, StorageManagerMutationError, StorageVoldReplayWaker,
    VoldStorageRecoverySnapshot,
};
use super::{ApplicationDataPrivateVolumeMount, ProcessStorageError, StorageRecoveryAction};
use native_framework::native_handler_runtime::{Handler, HandlerExecutor, MessageOptions, TypedEventDispatcher, TypedHandler};
use crate::native_package_service::{
    PackageLegacyObbMigrationCompletion, PackageLegacyObbMigrationRequest,
    PackageLegacyObbMigrationSource,
};
use crate::native_user_storage_reset_facts::{
    UserStorageResetFactsSnapshot, UserStorageResetFactsSource, UserStorageResetUserFact,
};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{c_char, c_void, CStr, CString};
use std::ptr::{self, NonNull};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, Weak};
use native_monitor_client::{Guard as MonitorGuard, Monitor};
#[path = "user_unlocking.rs"]
mod user_unlocking;
#[path = "vold_mount_callback.rs"]
mod vold_mount_callback;
use vold_mount_callback::VolumeMountCallback;

const ERROR_CAPACITY: usize = 512;
const VOLD_ID_CAPACITY: usize = 256;
const VOLD_PATH_CAPACITY: usize = 4096;
const VOLD_RECONNECT_DELAY_MILLIS: u64 = 1_000;
const BRIDGE_PROTOCOL_ERROR_STATUS: i32 = -1;

// API-34 IVold.aidl values.  These are used only to reduce the Binder listener's VolumeInfo
// fields; the source of truth remains vold's callback stream.
const VOLUME_TYPE_PRIVATE: i32 = 1;
const VOLUME_TYPE_EMULATED: i32 = 2;
const VOLUME_TYPE_PUBLIC: i32 = 0;
const VOLUME_TYPE_STUB: i32 = 5;
const VOLUME_STATE_MOUNTED: i32 = 2;
const VOLUME_ID_PRIVATE_INTERNAL: &str = "private";
const MOUNT_FLAG_PRIMARY: i32 = 1;
const MOUNT_FLAG_VISIBLE_FOR_READ: i32 = 2;
const MOUNT_FLAG_VISIBLE_FOR_WRITE: i32 = 4;
const H_VOLUME_MOUNT: i32 = 5;
pub(crate) const H_RESET: i32 = 10;
const FAILED_MOUNT_RESET_DELAY_MILLIS: u64 = 10_000;

const EVENT_DIED: i32 = 2;
const EVENT_PROTOCOL_ERROR: i32 = 3;
const EVENT_VOLUME_CREATED: i32 = 4;
const EVENT_VOLUME_STATE_CHANGED: i32 = 5;
const EVENT_VOLUME_METADATA_CHANGED: i32 = 6;
const EVENT_VOLUME_PATH_CHANGED: i32 = 7;
const EVENT_VOLUME_DESTROYED: i32 = 8;
const EVENT_STORAGED_DIED: i32 = 9;
const EVENT_VOLUME_INTERNAL_PATH_CHANGED: i32 = 10;
const EVENT_DISK_CREATED: i32 = 11;
const EVENT_DISK_METADATA_CHANGED: i32 = 12;
const EVENT_DISK_SCANNED: i32 = 13;
const EVENT_DISK_DESTROYED: i32 = 14;
const EVENT_CONNECTION_ACQUIRED: i32 = 15;

#[repr(C)]
struct NativeStorageVoldEvent {
    connection_generation: u64,
    kind: i32,
    volume_type: i32,
    volume_state: i32,
    mount_user_id: i32,
    volume_id: [c_char; VOLD_ID_CAPACITY],
    fs_uuid: [c_char; VOLD_ID_CAPACITY],
    path: [c_char; VOLD_PATH_CAPACITY],
    disk_id: [c_char; VOLD_ID_CAPACITY],
    part_guid: [c_char; VOLD_ID_CAPACITY],
    fs_type: [c_char; VOLD_ID_CAPACITY],
    fs_label: [c_char; VOLD_ID_CAPACITY],
    disk_size: i64,
    disk_flags: i32,
    disk_label: [c_char; VOLD_ID_CAPACITY],
}

#[repr(C)]
struct NativeStorageVoldReplay {
    connection_generation: u64,
    unlocked_users: *mut i32,
    unlocked_user_count: usize,
}

#[repr(C)]
#[derive(Default)]
struct NativeStorageStoragedUserStartedReceipt {
    connection_generation: u64,
    storaged_lease_generation: u64,
}

impl Default for NativeStorageVoldReplay {
    fn default() -> Self {
        Self {
            connection_generation: 0,
            unlocked_users: ptr::null_mut(),
            unlocked_user_count: 0,
        }
    }
}

#[repr(C)]
struct NativeStorageVoldObserver {
    _private: [u8; 0],
}

type NativeStorageVoldEventCallback =
    Option<unsafe extern "C" fn(*mut c_void, *const NativeStorageVoldEvent)>;

extern "C" {
    fn native_storage_vold_observer_checkpoint(observer: *mut NativeStorageVoldObserver,
        operation: i32, tries: i32, message: *const c_char, retry: i32,
        context: *mut c_void, receive: unsafe extern "C" fn(*mut c_void, *const u8, usize)) -> i32;
    fn native_storage_vold_secure_keyguard_state_changed(
        observer: *mut NativeStorageVoldObserver,
        generation: u64,
        showing: i32,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_storaged_connect(
        observer: *mut NativeStorageVoldObserver,
        lease_generation: *mut u64,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_vold_observer_create(
        callback: NativeStorageVoldEventCallback,
        callback_context: *mut c_void,
        retain_context: unsafe extern "C" fn(*mut c_void),
        release_context: unsafe extern "C" fn(*mut c_void),
        observer: *mut *mut NativeStorageVoldObserver,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    // Language boundary only: one owned AIBinder for this observer's original mVold.
    fn native_storage_vold_observer_monitor_binder(
        observer: *mut NativeStorageVoldObserver,
    ) -> *mut c_void;
    fn native_storage_vold_observer_connect(
        observer: *mut NativeStorageVoldObserver,
        connected_generation: *mut u64,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_read_file_encrypted(
        file_encrypted: *mut i32,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_vold_observer_get_unlocked_users(
        observer: *mut NativeStorageVoldObserver,
        connection_generation: u64,
        replay: *mut NativeStorageVoldReplay,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_vold_observer_reset(
        observer: *mut NativeStorageVoldObserver,
        connection_generation: u64,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_vold_observer_on_user_added(
        observer: *mut NativeStorageVoldObserver,
        connection_generation: u64,
        user_id: i32,
        user_serial: i32,
        shares_storage_with_user_id: i32,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_vold_observer_on_user_started(
        observer: *mut NativeStorageVoldObserver,
        connection_generation: u64,
        user_id: i32,
        binder_exception: *mut i32,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_vold_observer_create_user_key(
        observer: *mut NativeStorageVoldObserver,
        connection_generation: u64,
        user_id: i32,
        user_serial: i32,
        ephemeral: i32,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_vold_observer_unlock_user_key(
        observer: *mut NativeStorageVoldObserver,
        connection_generation: u64,
        user_id: i32,
        user_serial: i32,
        secret_hex: *const u8,
        secret_hex_len: usize,
        context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u8, usize),
    ) -> i32;
    fn native_storage_vold_observer_set_user_key_protection(
        observer: *mut NativeStorageVoldObserver,
        connection_generation: u64,
        user_id: i32,
        secret_hex: *const u8,
        secret_hex_len: usize,
        context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u8, usize),
    ) -> i32;
    fn native_storage_vold_observer_destroy_user_key(
        observer: *mut NativeStorageVoldObserver,
        connection_generation: u64,
        user_id: i32,
        key_unavailable: *mut i32,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_vold_observer_prepare_user_storage(
        observer: *mut NativeStorageVoldObserver,
        connection_generation: u64,
        volume_uuid: *const c_char,
        user_id: i32,
        user_serial: i32,
        storage_flags: i32,
        binder_exception: *mut i32,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_vold_observer_destroy_user_storage(
        observer: *mut NativeStorageVoldObserver,
        connection_generation: u64,
        volume_uuid: *const c_char,
        user_id: i32,
        storage_flags: i32,
        binder_exception: *mut i32,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_vold_observer_unmount(
        observer: *mut NativeStorageVoldObserver,
        connection_generation: u64,
        session_id: *const c_char,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_vold_observer_mount(
        observer: *mut NativeStorageVoldObserver,
        connection_generation: u64,
        volume_id: *const c_char,
        mount_flags: i32,
        mount_user_id: i32,
        callback: *mut c_void,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_vold_observer_storaged_on_user_started(
        observer: *mut NativeStorageVoldObserver,
        connection_generation: u64,
        user_id: i32,
        receipt: *mut NativeStorageStoragedUserStartedReceipt,
        binder_exception: *mut i32,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_vold_observer_is_current_generation(
        observer: *mut NativeStorageVoldObserver,
        connection_generation: u64,
        current: *mut i32,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_vold_observer_storaged_receipt_is_current(
        observer: *mut NativeStorageVoldObserver,
        connection_generation: u64,
        storaged_lease_generation: u64,
        current: *mut i32,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_vold_read_device_initial_sdk(
        device_initial_sdk: *mut i32,
        error: *mut c_char,
        error_size: usize,
    ) -> i32;
    fn native_storage_vold_observer_disconnect(
        observer: *mut NativeStorageVoldObserver,
        connection_generation: u64,
    );
    fn native_storage_vold_observer_release_replay(replay: *mut NativeStorageVoldReplay);
    fn native_storage_vold_observer_destroy(observer: *mut NativeStorageVoldObserver);
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

// The original StorageManagerService.mLock. Its short Rust field borrow is separate
// from the reentrant monitor, so a local Binder getter can re-enter without a live
// exclusive field reference. Every existing state access below uses this same owner.
struct VoldState {
    monitor: Monitor,
    fields: Mutex<VoldProducerState>,
}
impl VoldState {
    fn new(fields: VoldProducerState) -> Self {
        Self { monitor: Monitor::new(), fields: Mutex::new(fields) }
    }
}
struct VoldStateGuard<'a> {
    fields: MutexGuard<'a, VoldProducerState>,
    _monitor: MonitorGuard<'a>,
}
impl std::ops::Deref for VoldStateGuard<'_> {
    type Target = VoldProducerState;
    fn deref(&self) -> &Self::Target { &self.fields }
}
impl std::ops::DerefMut for VoldStateGuard<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target { &mut self.fields }
}
fn lock_state(state: &VoldState) -> VoldStateGuard<'_> {
    let monitor = state.monitor.enter();
    let fields = lock_unpoisoned(&state.fields);
    VoldStateGuard { fields, _monitor: monitor }
}

/// Immutable construction facts used by the exact API-34 legacy-OBB branch.  Neither value is
/// a readiness or completion fact: Package supplies the durable migration proof, while Storage
/// retains the VolumeInfo/FUSE lifecycle and current IVold generation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct LegacyObbMigrationFacts {
    device_initial_sdk_int: i32,
    vold_app_data_isolation_enabled: bool,
}

fn read_legacy_obb_migration_facts(
    vold_app_data_isolation_enabled: bool,
) -> Result<LegacyObbMigrationFacts, StorageManagerMutationError> {
    let mut device_initial_sdk_int = 0;
    let mut error = [0 as c_char; ERROR_CAPACITY];
    // SAFETY: the owner supplies writable fixed output buffers and this runs once during
    // StorageManager construction, never from a Binder callback.
    let status = unsafe {
        native_storage_vold_read_device_initial_sdk(
            &mut device_initial_sdk_int,
            error.as_mut_ptr(),
            error.len(),
        )
    };
    if status != 0 {
        return Err(bridge_error(status, &error).mutation_error());
    }
    Ok(LegacyObbMigrationFacts {
        device_initial_sdk_int,
        vold_app_data_isolation_enabled,
    })
}

#[derive(Debug)]
pub(crate) struct VoldBridgeError {
    pub(crate) status: i32,
    pub(crate) message: String,
}

impl VoldBridgeError {
    fn mutation_error(&self) -> StorageManagerMutationError {
        StorageManagerMutationError::Bridge(format!(
            "vold bridge status {}: {}",
            self.status, self.message
        ))
    }
}

fn bridge_error(status: i32, error: &[c_char]) -> VoldBridgeError {
    // SAFETY: the caller zero-initializes this fixed buffer and the bridge only writes it with
    // snprintf.  A malformed bridge error is still represented rather than trusted as state.
    let message = unsafe { CStr::from_ptr(error.as_ptr()) }
        .to_string_lossy()
        .into_owned();
    VoldBridgeError { status, message }
}

struct VoldCallbackIngress {
    commands: TypedHandler<StorageVoldCommand>,
    owner: Weak<VoldState>,
}

unsafe extern "C" fn retain_vold_context(context: *mut c_void) {
    // SAFETY: the bridge holds its callback lock; destroy cannot release the base reference.
    unsafe { Arc::increment_strong_count(context as *const VoldCallbackIngress) };
}

unsafe extern "C" fn release_vold_context(context: *mut c_void) {
    // SAFETY: consumes exactly the per-callback reference acquired before unlocking the bridge.
    unsafe { Arc::decrement_strong_count(context as *const VoldCallbackIngress) };
}

/// Every invocation owns a retained ingress reference, including nested Binder callbacks.
unsafe extern "C" fn on_native_vold_event(
    callback_context: *mut c_void,
    raw_event: *const NativeStorageVoldEvent,
) {
    if callback_context.is_null() || raw_event.is_null() {
        return;
    }
    // SAFETY: C++ retains a per-invocation Arc until this callback returns. Owner lifetime is
    // independently acquired through Weak; no bridge lock spans the owner invocation.
    let ingress = unsafe { &*(callback_context as *const VoldCallbackIngress) };
    // SAFETY: C++ provides this stack-backed event for the duration of the callback.
    let raw_event = unsafe { &*raw_event };
    let event = decode_native_event(raw_event).unwrap_or({
        // A malformed fixed event cannot be allowed to leave a live generation authoritative.
        NativeVoldEvent::ProtocolError {
            generation: raw_event.connection_generation,
        }
    });
    match &event {
        NativeVoldEvent::StoragedDied { generation } => {
            if let Some(owner) = ingress.owner.upgrade() {
                log::warn!("storaged lease {generation} died; reconnecting");
                connect_storaged(&owner);
            }
            return;
        }
        NativeVoldEvent::Died { generation } => {
            if let Some(owner) = ingress.owner.upgrade() {
                handle_vold_death(&owner, *generation);
            }
            return;
        }
        NativeVoldEvent::ConnectionAcquired { .. }
        | NativeVoldEvent::DiskCreated { .. }
        | NativeVoldEvent::DiskMetadataChanged { .. }
        | NativeVoldEvent::DiskScanned { .. }
        | NativeVoldEvent::DiskDestroyed { .. }
        | NativeVoldEvent::VolumeCreated { .. }
        | NativeVoldEvent::VolumeStateChanged { .. }
        | NativeVoldEvent::VolumeMetadataChanged { .. }
        | NativeVoldEvent::VolumePathChanged { .. }
        | NativeVoldEvent::VolumeInternalPathChanged { .. }
        | NativeVoldEvent::VolumeDestroyed { .. } => {
            if let Some(owner) = ingress.owner.upgrade() {
                // These branches mutate only the same owner state and enqueue effects. They
                // must never synchronously wait for the Storage Handler or call back into vold.
                handle_native_event(&owner, event);
            }
            return;
        }
        _ => {}
    }
    let _ = ingress
        .commands
        .send(StorageVoldCommand::Native(event), MessageOptions::default());
}

/// Thin owning FFI handle.  It has no Storage state and does not start a thread.
pub(crate) struct VoldObserverBridge {
    observer: NonNull<NativeStorageVoldObserver>,
    ingress_raw: *const VoldCallbackIngress,
}

// C++ synchronizes the observer's binder state and callback lifetime; every public operation is
// safe from a Storage Handler or shutdown thread.
unsafe impl Send for VoldObserverBridge {}
unsafe impl Sync for VoldObserverBridge {}

impl VoldObserverBridge {
    fn secure_keyguard_state_changed(
        &self,
        generation: u64,
        showing: bool,
    ) -> Result<(), VoldBridgeError> {
        let mut error = [0 as c_char; ERROR_CAPACITY];
        // SAFETY: this handle retains the transport; C++ checks the exact vold lease.
        let status = unsafe {
            native_storage_vold_secure_keyguard_state_changed(
                self.observer.as_ptr(),
                generation,
                i32::from(showing),
                error.as_mut_ptr(),
                error.len(),
            )
        };
        if status != 0 {
            return Err(bridge_error(status, &error));
        }
        Ok(())
    }

    fn connect_storaged(&self) -> Result<u64, VoldBridgeError> {
        let mut generation = 0;
        let mut error = [0 as c_char; ERROR_CAPACITY];
        // SAFETY: the bridge is retained during this synchronous transport operation.
        let status = unsafe {
            native_storage_storaged_connect(
                self.observer.as_ptr(),
                &mut generation,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        if status != 0 || generation == 0 {
            return Err(bridge_error(
                if status == 0 {
                    BRIDGE_PROTOCOL_ERROR_STATUS
                } else {
                    status
                },
                &error,
            ));
        }
        Ok(generation)
    }

    fn new(
        commands: TypedHandler<StorageVoldCommand>,
        owner: Weak<VoldState>,
    ) -> Result<Self, VoldBridgeError> {
        let ingress_raw = Arc::into_raw(Arc::new(VoldCallbackIngress { commands, owner }));
        let mut observer = ptr::null_mut();
        let mut error = [0 as c_char; ERROR_CAPACITY];
        // SAFETY: all pointers remain valid for the call.  On success C++ retains only the raw
        // ingress context and returns an owned opaque observer.
        let status = unsafe {
            native_storage_vold_observer_create(
                Some(on_native_vold_event),
                ingress_raw.cast_mut().cast(),
                retain_vold_context,
                release_vold_context,
                &mut observer,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        if status != 0 || observer.is_null() {
            if !observer.is_null() {
                // SAFETY: C++ returned this handle to this caller.
                unsafe { native_storage_vold_observer_destroy(observer) };
            }
            // SAFETY: create failed before taking ownership of this raw Arc reference.
            unsafe { drop(Arc::from_raw(ingress_raw)) };
            return Err(bridge_error(
                if status == 0 {
                    BRIDGE_PROTOCOL_ERROR_STATUS
                } else {
                    status
                },
                &error,
            ));
        }
        Ok(Self {
            // SAFETY: checked non-null above.
            observer: unsafe { NonNull::new_unchecked(observer) },
            ingress_raw,
        })
    }

    fn connect(&self) -> Result<u64, (Option<u64>, VoldBridgeError)> {
        let mut connected_generation = 0;
        let mut error = [0 as c_char; ERROR_CAPACITY];
        // SAFETY: this bridge owns the opaque observer and output storage for the duration.
        let status = unsafe {
            native_storage_vold_observer_connect(
                self.observer.as_ptr(),
                &mut connected_generation,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        let generation = (connected_generation != 0).then_some(connected_generation);
        if status != 0 || generation.is_none() {
            return Err((
                generation,
                bridge_error(
                    if status == 0 {
                        BRIDGE_PROTOCOL_ERROR_STATUS
                    } else {
                        status
                    },
                    &error,
                ),
            ));
        }
        Ok(connected_generation)
    }

    fn get_unlocked_users(
        &self,
        connection_generation: u64,
    ) -> Result<NativeVoldReplay, VoldBridgeError> {
        let mut replay = NativeStorageVoldReplay::default();
        let mut error = [0 as c_char; ERROR_CAPACITY];
        // SAFETY: this bridge owns the observer and output storage. C++ invokes
        // IVold.getUnlockedUsers on the already death-linked generation, rechecks that lease,
        // and returns a separately-owned replay allocation.
        let status = unsafe {
            native_storage_vold_observer_get_unlocked_users(
                self.observer.as_ptr(),
                connection_generation,
                &mut replay,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        if status != 0 {
            // SAFETY: release accepts both zero-initialized and partially-filled replay values.
            unsafe { native_storage_vold_observer_release_replay(&mut replay) };
            return Err(bridge_error(status, &error));
        }
        let result = decode_replay(&replay).and_then(|decoded| {
            if decoded.generation == connection_generation {
                Ok(decoded)
            } else {
                Err(VoldBridgeError {
                    status: BRIDGE_PROTOCOL_ERROR_STATUS,
                    message: "vold unlocked-user query crossed connection generations".to_owned(),
                })
            }
        });
        // SAFETY: the query allocation belongs to the bridge independently of Rust decoding.
        unsafe { native_storage_vold_observer_release_replay(&mut replay) };
        result
    }

    fn disconnect(&self, connection_generation: u64) {
        // SAFETY: this bridge owns the opaque observer.
        unsafe {
            native_storage_vold_observer_disconnect(self.observer.as_ptr(), connection_generation)
        };
    }

    fn reset(&self, connection_generation: u64) -> Result<(), VoldBridgeError> {
        let mut error = [0 as c_char; ERROR_CAPACITY];
        // SAFETY: this bridge owns the opaque observer and the C++ bridge does the active-
        // generation check immediately before and after this synchronous IVold transaction.
        let status = unsafe {
            native_storage_vold_observer_reset(
                self.observer.as_ptr(),
                connection_generation,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        if status == 0 {
            Ok(())
        } else {
            Err(bridge_error(status, &error))
        }
    }

    fn on_user_added(
        &self,
        connection_generation: u64,
        user: UserStorageResetUserFact,
    ) -> Result<(), VoldBridgeError> {
        let user_id = i32::try_from(user.user_id).map_err(|_| VoldBridgeError {
            status: BRIDGE_PROTOCOL_ERROR_STATUS,
            message: "User reset facts contain an Android user ID outside IVold's signed range"
                .to_owned(),
        })?;
        let mut error = [0 as c_char; ERROR_CAPACITY];
        // SAFETY: this bridge owns the opaque observer; all signed IVold arguments come from the
        // validated, still-current User snapshot.
        let status = unsafe {
            native_storage_vold_observer_on_user_added(
                self.observer.as_ptr(),
                connection_generation,
                user_id,
                user.serial_number,
                user.shares_storage_with_user_id,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        if status == 0 {
            Ok(())
        } else {
            Err(bridge_error(status, &error))
        }
    }

    fn on_user_started(
        &self,
        connection_generation: u64,
        user_id: u32,
        binder_exception: &mut i32,
    ) -> Result<(), VoldBridgeError> {
        let user_id = i32::try_from(user_id).map_err(|_| VoldBridgeError {
            status: BRIDGE_PROTOCOL_ERROR_STATUS,
            message: "StorageManager mSystemUnlockedUsers contains an Android user ID outside \
                      IVold's signed range"
                .to_owned(),
        })?;
        let mut error = [0 as c_char; ERROR_CAPACITY];
        // SAFETY: this bridge owns the opaque observer and C++ checks the supplied generation.
        let status = unsafe {
            native_storage_vold_observer_on_user_started(
                self.observer.as_ptr(),
                connection_generation,
                user_id,
                binder_exception,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        if status == 0 {
            Ok(())
        } else {
            Err(bridge_error(status, &error))
        }
    }

    fn create_user_key(
        &self,
        connection_generation: u64,
        user_id: i32,
        user_serial: i32,
        ephemeral: bool,
    ) -> Result<(), VoldBridgeError> {
        let mut error = [0 as c_char; ERROR_CAPACITY];
        // SAFETY: this bridge owns the observer; C++ calls the active IVold generation
        // synchronously and rechecks that generation before returning success.
        let status = unsafe {
            native_storage_vold_observer_create_user_key(
                self.observer.as_ptr(),
                connection_generation,
                user_id,
                user_serial,
                i32::from(ephemeral),
                error.as_mut_ptr(),
                error.len(),
            )
        };
        if status == 0 {
            Ok(())
        } else {
            Err(bridge_error(status, &error))
        }
    }

    fn destroy_user_key(
        &self,
        connection_generation: u64,
        user_id: i32,
    ) -> Result<(), VoldDestroyUserKeyBridgeError> {
        let mut key_unavailable = 0;
        let mut error = [0 as c_char; ERROR_CAPACITY];
        // SAFETY: this bridge owns the observer and both output buffers remain valid for the
        // synchronous active-generation IVold transaction.
        let status = unsafe {
            native_storage_vold_observer_destroy_user_key(
                self.observer.as_ptr(),
                connection_generation,
                user_id,
                &mut key_unavailable,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        if status == 0 {
            Ok(())
        } else {
            let error = bridge_error(status, &error);
            if key_unavailable != 0 {
                Err(VoldDestroyUserKeyBridgeError::KeyUnavailable(error))
            } else {
                Err(VoldDestroyUserKeyBridgeError::Failure(error))
            }
        }
    }

    fn unlock_user_key(&self, connection_generation: u64, user_id: i32,
        user_serial: i32, secret_hex: &[u8]) -> binder::Result<()> {
        Self::user_key_status(|context, receive| unsafe {
            native_storage_vold_observer_unlock_user_key(
                self.observer.as_ptr(), connection_generation, user_id, user_serial,
                secret_hex.as_ptr(), secret_hex.len(), context, receive)
        })
    }

    fn set_user_key_protection(&self, connection_generation: u64, user_id: i32,
        secret_hex: &[u8]) -> binder::Result<()> {
        Self::user_key_status(|context, receive| unsafe {
            native_storage_vold_observer_set_user_key_protection(
                self.observer.as_ptr(), connection_generation, user_id,
                secret_hex.as_ptr(), secret_hex.len(), context, receive)
        })
    }

    fn user_key_status(
        call: impl FnOnce(*mut c_void, unsafe extern "C" fn(*mut c_void, *const u8, usize)) -> i32,
    ) -> binder::Result<()> {
        unsafe extern "C" fn receive(context: *mut c_void, bytes: *const u8, len: usize) {
            let result = (|| {
                let parcel = binder::binder_impl::Parcel::unmarshal(
                    std::slice::from_raw_parts(bytes, len))?;
                let status: binder::Status = parcel.read()?;
                if status.is_ok() { Ok(()) } else { Err(status) }
            })();
            *context.cast::<Option<binder::Result<()>>>() = Some(result);
        }
        let mut result: Option<binder::Result<()>> = None;
        let status = call((&mut result as *mut Option<binder::Result<()>>).cast(), receive);
        if status != 0 { return Err(binder::Status::from(status)); }
        result.ok_or_else(|| binder::Status::from(binder::StatusCode::UNEXPECTED_NULL))?
    }

    fn prepare_user_storage(
        &self,
        connection_generation: u64,
        volume_uuid: Option<&str>,
        user_id: i32,
        user_serial: i32,
        storage_flags: i32,
    ) -> Result<(), StorageUserDataError> {
        let volume_uuid = optional_c_string(volume_uuid, "prepareUserStorage volume UUID")
            .map_err(|error| StorageUserDataError::NativeBoundary(error.mutation_error()))?;
        let mut error = [0 as c_char; ERROR_CAPACITY];
        let mut binder_exception = 0;
        // SAFETY: the optional CString remains alive for the synchronous IVold call. A null
        // pointer is the internal private volume exactly as in IVold.aidl.
        let status = unsafe {
            native_storage_vold_observer_prepare_user_storage(
                self.observer.as_ptr(),
                connection_generation,
                volume_uuid
                    .as_ref()
                    .map_or(ptr::null(), |value| value.as_ptr()),
                user_id,
                user_serial,
                storage_flags,
                &mut binder_exception,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        if status == 0 {
            Ok(())
        } else {
            Err(user_data_bridge_error(status, binder_exception, &error))
        }
    }

    fn destroy_user_storage(
        &self,
        connection_generation: u64,
        volume_uuid: Option<&str>,
        user_id: i32,
        storage_flags: i32,
    ) -> Result<(), StorageUserDataError> {
        let volume_uuid = optional_c_string(volume_uuid, "destroyUserStorage volume UUID")
            .map_err(|error| StorageUserDataError::NativeBoundary(error.mutation_error()))?;
        let mut error = [0 as c_char; ERROR_CAPACITY];
        let mut binder_exception = 0;
        // SAFETY: the optional CString remains alive for the synchronous IVold call. C++
        // preserves null versus non-null and reports the real Binder failure category.
        let status = unsafe {
            native_storage_vold_observer_destroy_user_storage(
                self.observer.as_ptr(),
                connection_generation,
                volume_uuid
                    .as_ref()
                    .map_or(ptr::null(), |value| value.as_ptr()),
                user_id,
                storage_flags,
                &mut binder_exception,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        if status == 0 {
            Ok(())
        } else {
            Err(user_data_bridge_error(status, binder_exception, &error))
        }
    }

    pub(crate) fn unmount(
        &self,
        connection_generation: u64,
        session_id: &str,
    ) -> Result<(), VoldBridgeError> {
        let session_id = CString::new(session_id).map_err(|_| VoldBridgeError {
            status: BRIDGE_PROTOCOL_ERROR_STATUS,
            message: "StorageSessionController session ID contains an interior NUL".to_owned(),
        })?;
        if session_id.as_bytes().is_empty() {
            return Err(VoldBridgeError {
                status: BRIDGE_PROTOCOL_ERROR_STATUS,
                message: "StorageSessionController session ID is empty".to_owned(),
            });
        }
        let mut error = [0 as c_char; ERROR_CAPACITY];
        // SAFETY: this bridge owns the observer and `session_id` remains NUL-terminated and
        // valid for the whole synchronous IVold transaction.  C++ rechecks the active
        // connection generation both before and after `IVold.unmount`.
        let status = unsafe {
            native_storage_vold_observer_unmount(
                self.observer.as_ptr(),
                connection_generation,
                session_id.as_ptr(),
                error.as_mut_ptr(),
                error.len(),
            )
        };
        if status == 0 {
            Ok(())
        } else {
            Err(bridge_error(status, &error))
        }
    }

    fn mount(&self, connection_generation: u64, volume_id: &str, mount_flags: i32,
        mount_user_id: i32, callback: Arc<VolumeMountCallback>) -> Result<(), MountCallFailure> {
        let volume_id = CString::new(volume_id).map_err(|_| VoldBridgeError {
            status: BRIDGE_PROTOCOL_ERROR_STATUS,
            message: "Storage VolumeInfo ID contains an interior NUL".to_owned(),
        }).map_err(MountCallFailure::Native)?;
        let binder = callback.as_binder().map_err(MountCallFailure::Original)?;
        let mut error = [0 as c_char; ERROR_CAPACITY];
        // This strong native peer and callback cover the whole call; any remote strong peer
        // independently retains the same complete callback via its existing Binder root.
        use binder::unstable_api::AsNative;
        let status = unsafe { native_storage_vold_observer_mount(
            self.observer.as_ptr(), connection_generation, volume_id.as_ptr(), mount_flags,
            mount_user_id, binder.as_native().cast_mut().cast(), error.as_mut_ptr(), error.len()) };
        if status == 0 { Ok(()) } else { Err(MountCallFailure::Native(bridge_error(status, &error))) }
    }

    pub(crate) fn is_current_generation(
        &self,
        connection_generation: u64,
    ) -> Result<bool, VoldBridgeError> {
        let mut current = 0;
        let mut error = [0 as c_char; ERROR_CAPACITY];
        // SAFETY: this bridge owns the opaque observer.  Currentness is a C++ mutex-protected
        // read of the exact active IVold lease, not a service lookup or a lifecycle inference.
        let status = unsafe {
            native_storage_vold_observer_is_current_generation(
                self.observer.as_ptr(),
                connection_generation,
                &mut current,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        if status == 0 {
            Ok(current != 0)
        } else {
            Err(bridge_error(status, &error))
        }
    }

    fn storaged_on_user_started(
        &self,
        connection_generation: u64,
        user_id: u32,
        binder_exception: &mut i32,
    ) -> Result<u64, VoldBridgeError> {
        let user_id = i32::try_from(user_id).map_err(|_| VoldBridgeError {
            status: BRIDGE_PROTOCOL_ERROR_STATUS,
            message: "StorageManager mSystemUnlockedUsers contains an Android user ID outside \
                      IStoraged's signed range"
                .to_owned(),
        })?;
        let mut receipt = NativeStorageStoragedUserStartedReceipt::default();
        let mut error = [0 as c_char; ERROR_CAPACITY];
        // SAFETY: this bridge owns the opaque observer.  C++ resolves and leases IStoraged only
        // for `connection_generation`, checks it after the synchronous Binder transaction, and
        // returns no user or readiness fact beyond its transport lease generation.
        let status = unsafe {
            native_storage_vold_observer_storaged_on_user_started(
                self.observer.as_ptr(),
                connection_generation,
                user_id,
                &mut receipt,
                binder_exception,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        if status != 0 {
            return Err(bridge_error(status, &error));
        }
        if connection_generation != 0 && (receipt.connection_generation != connection_generation
            || receipt.storaged_lease_generation == 0
        ) {
            return Err(VoldBridgeError {
                status: BRIDGE_PROTOCOL_ERROR_STATUS,
                message: "storaged bridge returned a malformed onUserStarted receipt".to_owned(),
            });
        }
        Ok(receipt.storaged_lease_generation)
    }

    fn storaged_receipt_is_current(
        &self,
        connection_generation: u64,
        storaged_lease_generation: u64,
    ) -> Result<bool, VoldBridgeError> {
        let mut current = 0;
        let mut error = [0 as c_char; ERROR_CAPACITY];
        // SAFETY: this bridge owns the opaque observer.  The C++ bridge compares both lease
        // generations and the current service-manager IStoraged Binder before returning true.
        let status = unsafe {
            native_storage_vold_observer_storaged_receipt_is_current(
                self.observer.as_ptr(),
                connection_generation,
                storaged_lease_generation,
                &mut current,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        if status == 0 {
            Ok(current != 0)
        } else {
            Err(bridge_error(status, &error))
        }
    }
}

enum VoldDestroyUserKeyBridgeError {
    KeyUnavailable(VoldBridgeError),
    Failure(VoldBridgeError),
}

fn optional_c_string(
    value: Option<&str>,
    field: &'static str,
) -> Result<Option<CString>, VoldBridgeError> {
    value
        .map(|value| {
            CString::new(value).map_err(|_| VoldBridgeError {
                status: BRIDGE_PROTOCOL_ERROR_STATUS,
                message: format!("{field} contains an interior NUL"),
            })
        })
        .transpose()
}

impl Drop for VoldObserverBridge {
    fn drop(&mut self) {
        // SAFETY: destroy prevents new callback borrows under the bridge callback lock.
        unsafe { native_storage_vold_observer_destroy(self.observer.as_ptr()) };
        // SAFETY: consumes the base Arc::into_raw reference. In-flight invocations own separate
        // retained references, so even destruction from within a callback is safe.
        unsafe { drop(Arc::from_raw(self.ingress_raw)) };
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct NativeVoldReplay {
    generation: u64,
    unlocked_users: Vec<u32>,
}

/// One Storage-owned credential fact row obtained from its live local unlocked-user authority.
///
/// This raw owner type deliberately does not implement Rollback's consumer trait. The
/// owner-local adapter crate performs that mapping without adding a Rollback dependency to the
/// Storage authority crate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StorageManagerCredentialFact {
    pub user_id: i32,
    pub file_encrypted: bool,
    pub user_key_unlocked: bool,
    pub vold_connection_generation: u64,
}

fn read_file_encrypted() -> Result<bool, StorageManagerMutationError> {
    let mut file_encrypted = 0;
    let mut error = [0 as c_char; ERROR_CAPACITY];
    // SAFETY: both fixed output buffers remain writable for this synchronous read of the two
    // read-only Android system properties.
    let status = unsafe {
        native_storage_read_file_encrypted(&mut file_encrypted, error.as_mut_ptr(), error.len())
    };
    if status == 0 {
        Ok(file_encrypted != 0)
    } else {
        Err(bridge_error(status, &error).mutation_error())
    }
}

fn decode_replay(replay: &NativeStorageVoldReplay) -> Result<NativeVoldReplay, VoldBridgeError> {
    if replay.connection_generation == 0
        || (replay.unlocked_user_count != 0 && replay.unlocked_users.is_null())
    {
        return Err(VoldBridgeError {
            status: BRIDGE_PROTOCOL_ERROR_STATUS,
            message: "vold bridge returned a malformed unlocked-user replay".to_owned(),
        });
    }
    let users: &[i32] = if replay.unlocked_user_count == 0 {
        &[]
    } else {
        // SAFETY: C++ owns exactly `unlocked_user_count` i32s until release_replay is called,
        // and the null case was rejected above for a nonempty reply.
        unsafe { std::slice::from_raw_parts(replay.unlocked_users, replay.unlocked_user_count) }
    };
    let mut unlocked_users = Vec::new();
    for user_id in users {
        let user_id = u32::try_from(*user_id).map_err(|_| VoldBridgeError {
            status: BRIDGE_PROTOCOL_ERROR_STATUS,
            message: "vold returned a negative unlocked user ID".to_owned(),
        })?;
        unlocked_users.push(user_id);
    }
    Ok(NativeVoldReplay {
        generation: replay.connection_generation,
        unlocked_users,
    })
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum NativeVoldEvent {
    ConnectionAcquired {
        generation: u64,
    },
    DiskCreated {
        generation: u64,
        disk_id: String,
        flags: i32,
    },
    DiskMetadataChanged {
        generation: u64,
        disk_id: String,
        size: i64,
        label: String,
        sys_path: String,
    },
    DiskScanned {
        generation: u64,
        disk_id: String,
    },
    DiskDestroyed {
        generation: u64,
        disk_id: String,
    },
    Died {
        generation: u64,
    },
    StoragedDied {
        generation: u64,
    },
    ProtocolError {
        generation: u64,
    },
    VolumeCreated {
        generation: u64,
        volume_id: String,
        volume_type: i32,
        disk_id: String,
        part_guid: String,
        mount_user_id: i32,
    },
    VolumeStateChanged {
        generation: u64,
        volume_id: String,
        volume_state: i32,
    },
    VolumeMetadataChanged {
        generation: u64,
        volume_id: String,
        fs_type: String,
        fs_uuid: String,
        fs_label: String,
    },
    VolumePathChanged {
        generation: u64,
        volume_id: String,
        path: String,
    },
    VolumeInternalPathChanged {
        generation: u64,
        volume_id: String,
        path: String,
    },
    VolumeDestroyed {
        generation: u64,
        volume_id: String,
    },
}

fn decode_native_event(raw: &NativeStorageVoldEvent) -> Option<NativeVoldEvent> {
    let generation = raw.connection_generation;
    match raw.kind {
        EVENT_CONNECTION_ACQUIRED if generation != 0 => {
            Some(NativeVoldEvent::ConnectionAcquired { generation })
        }
        EVENT_DISK_CREATED if generation != 0 => Some(NativeVoldEvent::DiskCreated {
            generation,
            disk_id: decode_fixed_string(&raw.disk_id)?,
            flags: raw.disk_flags,
        }),
        EVENT_DISK_METADATA_CHANGED if generation != 0 => {
            Some(NativeVoldEvent::DiskMetadataChanged {
                generation,
                disk_id: decode_fixed_string(&raw.disk_id)?,
                size: raw.disk_size,
                label: decode_fixed_string(&raw.disk_label)?,
                sys_path: decode_fixed_string(&raw.path)?,
            })
        }
        EVENT_DISK_SCANNED if generation != 0 => Some(NativeVoldEvent::DiskScanned {
            generation,
            disk_id: decode_fixed_string(&raw.disk_id)?,
        }),
        EVENT_DISK_DESTROYED if generation != 0 => Some(NativeVoldEvent::DiskDestroyed {
            generation,
            disk_id: decode_fixed_string(&raw.disk_id)?,
        }),
        EVENT_DIED if generation != 0 => Some(NativeVoldEvent::Died { generation }),
        EVENT_STORAGED_DIED if generation != 0 => {
            Some(NativeVoldEvent::StoragedDied { generation })
        }
        EVENT_PROTOCOL_ERROR if generation != 0 => {
            Some(NativeVoldEvent::ProtocolError { generation })
        }
        EVENT_VOLUME_CREATED if generation != 0 => Some(NativeVoldEvent::VolumeCreated {
            generation,
            volume_id: decode_fixed_string(&raw.volume_id)?,
            volume_type: raw.volume_type,
            disk_id: decode_fixed_string(&raw.disk_id)?,
            part_guid: decode_fixed_string(&raw.part_guid)?,
            mount_user_id: raw.mount_user_id,
        }),
        EVENT_VOLUME_STATE_CHANGED if generation != 0 => {
            Some(NativeVoldEvent::VolumeStateChanged {
                generation,
                volume_id: decode_fixed_string(&raw.volume_id)?,
                volume_state: raw.volume_state,
            })
        }
        EVENT_VOLUME_METADATA_CHANGED if generation != 0 => {
            Some(NativeVoldEvent::VolumeMetadataChanged {
                generation,
                volume_id: decode_fixed_string(&raw.volume_id)?,
                fs_uuid: decode_fixed_string(&raw.fs_uuid)?,
                fs_type: decode_fixed_string(&raw.fs_type)?,
                fs_label: decode_fixed_string(&raw.fs_label)?,
            })
        }
        EVENT_VOLUME_PATH_CHANGED if generation != 0 => Some(NativeVoldEvent::VolumePathChanged {
            generation,
            volume_id: decode_fixed_string(&raw.volume_id)?,
            path: decode_fixed_string(&raw.path)?,
        }),
        EVENT_VOLUME_INTERNAL_PATH_CHANGED if generation != 0 => {
            Some(NativeVoldEvent::VolumeInternalPathChanged {
                generation,
                volume_id: decode_fixed_string(&raw.volume_id)?,
                path: decode_fixed_string(&raw.path)?,
            })
        }
        EVENT_VOLUME_DESTROYED if generation != 0 => Some(NativeVoldEvent::VolumeDestroyed {
            generation,
            volume_id: decode_fixed_string(&raw.volume_id)?,
        }),
        _ => None,
    }
}

fn decode_fixed_string(bytes: &[c_char]) -> Option<String> {
    let bytes: Vec<u8> = bytes.iter().map(|byte| *byte as u8).collect();
    let nul = bytes.iter().position(|byte| *byte == 0)?;
    std::str::from_utf8(&bytes[..nul]).ok().map(str::to_owned)
}

// All reads and mutations stay under VoldProducerState's existing owner lock. The inner mutex
// provides safe Rust access to a shared DiskInfo allocation; it is never an alternate authority.
#[derive(Clone, Debug)]
struct DiskReference(Arc<Mutex<native_framework::native_storage_listener_client::StorageDiskInfo>>);

impl PartialEq for DiskReference {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for DiskReference {}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct VoldVolumeFacts {
    volume_type: Option<i32>,
    volume_state: Option<i32>,
    mount_flags: i32,
    mount_user_id: Option<i32>,
    // The original mDisks lookup result is shared, not re-looked-up or reconstructed by ID.
    disk: Option<DiskReference>,
    part_guid: Option<String>,
    fs_type: Option<String>,
    fs_uuid: Option<String>,
    fs_label: Option<String>,
    path: Option<String>,
    internal_path: Option<String>,
    // This becomes true only after Storage's actual emulated mounted-volume branch has either
    // completed Package's required legacy-OBB migration or established that no such migration
    // applies. It is not itself the global FUSE replay-complete signal.
    fuse_mounted_after_migration: bool,
}

impl VoldVolumeFacts {
    fn internal_from_environment() -> Result<Self, StorageManagerMutationError> {
        let internal = ApplicationDataPrivateVolumeMount::internal_from_environment()
            .map_err(StorageManagerMutationError::Storage)?;
        Ok(Self {
            volume_type: Some(VOLUME_TYPE_PRIVATE),
            volume_state: Some(VOLUME_STATE_MOUNTED),
            mount_user_id: Some(-10_000), // VolumeInfo's UserHandle.USER_NULL default.
            path: Some(internal.data_root),
            ..Self::default()
        })
    }

    fn is_private(&self) -> bool {
        self.volume_type == Some(VOLUME_TYPE_PRIVATE)
    }

    fn is_emulated(&self) -> bool {
        self.volume_type == Some(VOLUME_TYPE_EMULATED)
    }
}

/// The original VolumeInfo object, retained by the registry and queued volume work alike.
/// Acquire the Storage owner lock before this field-access lock; release both before IPC.
/// Removing a registry entry does not turn an outstanding reference into a different volume.
#[derive(Clone, Debug)]
pub(crate) struct VolumeReference(Arc<Mutex<VoldVolumeFacts>>);

enum MountCallFailure {
    Native(VoldBridgeError),
    Original(native_framework::native_handler_runtime::CallbackFailure),
}

struct ReturnedVolumeInfo { id: String, volume: VolumeReference }
impl native_framework::native_storage_listener_client::StorageVolumeInfo for ReturnedVolumeInfo {
    fn id(&self) -> &str { &self.id }
    fn volume_type(&self) -> Result<i32, native_framework::native_handler_runtime::CallbackFailure> {
        let value = lock_unpoisoned(&self.volume.0).volume_type;
        value.ok_or_else(||
            native_framework::native_handler_runtime::CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "NativeBoundary: VolumeInfo constructor type is unavailable")))
    }
    fn state(&self) -> Result<i32, native_framework::native_handler_runtime::CallbackFailure> {
        let value = lock_unpoisoned(&self.volume.0).volume_state;
        value.ok_or_else(||
            native_framework::native_handler_runtime::CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "NativeBoundary: VolumeInfo constructor state is unavailable")))
    }
    fn path(&self) -> Option<String> { lock_unpoisoned(&self.volume.0).path.clone() }
    fn fs_uuid(&self) -> Option<String> { lock_unpoisoned(&self.volume.0).fs_uuid.clone() }
    fn description(&self) -> Result<Option<String>, native_framework::native_handler_runtime::CallbackFailure> {
        let label = lock_unpoisoned(&self.volume.0).fs_label.clone();
        native_framework::native_storage_listener_client::volume_info_description(&self.id, label.as_deref())
    }
    fn disk_description(&self) -> Result<Option<String>, native_framework::native_handler_runtime::CallbackFailure> {
        let disk = lock_unpoisoned(&self.volume.0).disk.clone();
        match disk {
            Some(disk) => {
                let (flags, label) = {
                    let disk = lock_unpoisoned(&disk.0);
                    (disk.flags, disk.label.clone())
                };
                native_framework::native_storage_listener_client::storage_disk_description(flags, label.as_deref())
            }
            None => Ok(None),
        }
    }
    fn write_typed_object(&self, parcel: &mut binder::binder_impl::BorrowedParcel<'_>)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let fields = lock_unpoisoned(&self.volume.0).clone();
        let volume_type = fields.volume_type.ok_or_else(||
            native_framework::native_handler_runtime::CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "NativeBoundary: VolumeInfo constructor type is unavailable")))?;
        let disk = fields.disk.as_ref().map(|disk| lock_unpoisoned(&disk.0).clone());
        native_framework::native_storage_listener_client::StorageVolumeInfoParcel {
            id: self.id.clone(), volume_type, disk, part_guid: fields.part_guid,
            mount_flags: fields.mount_flags, mount_user_id: fields.mount_user_id.unwrap_or(-10_000),
            state: fields.volume_state.unwrap_or(0), fs_type: fields.fs_type,
            fs_uuid: fields.fs_uuid, fs_label: fields.fs_label, path: fields.path,
            internal_path: fields.internal_path,
        }.write_typed_object(parcel)
    }
}

impl PartialEq for VolumeReference {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for VolumeReference {}

/// Storage's one live VolumeInfo registry. Enumeration keeps AOSP ArrayMap signed UTF-16
/// hash order and stable collision insertion; replacing an ID retains its enumeration slot
/// but installs a new object. A clone shares objects, it is not a frozen facts snapshot.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct VoldVolumeFactsRegistry {
    by_id: BTreeMap<String, VolumeReference>,
    volume_order: Vec<String>,
}

impl VoldVolumeFactsRegistry {
    fn reference_snapshot(&self)
        -> Vec<Arc<dyn native_framework::native_storage_listener_client::StorageVolumeInfo>> {
        self.volume_order.iter().map(|id| {
            Arc::new(ReturnedVolumeInfo {
                id: id.clone(),
                volume: self.by_id.get(id).expect("VolumeInfo order retains its entry").clone(),
            }) as Arc<dyn native_framework::native_storage_listener_client::StorageVolumeInfo>
        }).collect()
    }

    fn clear(&mut self) {
        self.by_id.clear();
        self.volume_order.clear();
    }

    fn insert_created(
        &mut self,
        volume_id: String,
        facts: VoldVolumeFacts,
    ) -> Option<VolumeReference> {
        let previous = self.by_id.insert(
            volume_id.clone(),
            VolumeReference(Arc::new(Mutex::new(facts))),
        );
        if previous.is_none() {
            let hash = volume_id_order_key(&volume_id);
            let index = self
                .volume_order
                .iter()
                .position(|existing| volume_id_order_key(existing) > hash)
                .unwrap_or(self.volume_order.len());
            self.volume_order.insert(index, volume_id);
        }
        previous
    }

    fn get(&self, volume_id: &str) -> Option<MutexGuard<'_, VoldVolumeFacts>> {
        self.by_id
            .get(volume_id)
            .map(|volume| lock_unpoisoned(&volume.0))
    }

    fn iter_ordered(&self) -> impl Iterator<Item = (&String, MutexGuard<'_, VoldVolumeFacts>)> {
        self.volume_order.iter().map(|volume_id| {
            let volume = self
                .by_id
                .get(volume_id)
                .expect("live vold VolumeInfo order must retain every lookup row");
            (volume_id, lock_unpoisoned(&volume.0))
        })
    }

    fn get_mut(&mut self, volume_id: &str) -> Option<MutexGuard<'_, VoldVolumeFacts>> {
        self.get(volume_id)
    }

    fn remove(&mut self, volume_id: &str) -> Option<VolumeReference> {
        let removed = self.by_id.remove(volume_id)?;
        // Preserve the relative order of remaining equal-key-hash entries.
        self.volume_order.retain(|candidate| candidate != volume_id);
        Some(removed)
    }

    fn values(&self) -> impl Iterator<Item = MutexGuard<'_, VoldVolumeFacts>> {
        self.iter_ordered().map(|(_, volume)| volume)
    }

    fn values_mut(&mut self) -> impl Iterator<Item = MutexGuard<'_, VoldVolumeFacts>> {
        self.values()
    }

    fn validate_volume_order(&self) -> Result<(), ProcessStorageError> {
        if self.volume_order.len() != self.by_id.len() {
            return Err(ProcessStorageError::InvalidInput(
                "live vold VolumeInfo order does not cover its lookup registry".to_owned(),
            ));
        }
        let mut seen = BTreeSet::new();
        for volume_id in &self.volume_order {
            if !seen.insert(volume_id) || !self.by_id.contains_key(volume_id) {
                return Err(ProcessStorageError::InvalidInput(
                    "live vold VolumeInfo order is duplicate or no longer live".to_owned(),
                ));
            }
        }
        if self
            .volume_order
            .windows(2)
            .any(|pair| volume_id_order_key(&pair[0]) > volume_id_order_key(&pair[1]))
        {
            return Err(ProcessStorageError::InvalidInput(
                "VolumeInfo enumeration lost AOSP key order".to_owned(),
            ));
        }
        Ok(())
    }
}

fn volume_id_order_key(id: &str) -> i32 {
    // API-34 String.hashCode uses UTF-16 code units and signed 32-bit wrapping arithmetic.
    id.encode_utf16().fold(0_i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(unit))
    })
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct MountedEmulatedVolume {
    connection_generation: u64,
    volume_id: String,
    volume: VolumeReference,
    mount_user_id: i32,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct VolumeEventReduction {
    connection_generation: Option<u64>,
    affects_private: bool,
    changed: bool,
    mounted_emulated_volume: Option<MountedEmulatedVolume>,
}

/// The getVolumeList facts evaluated outside mLock, in their original Binder identity order.
pub(crate) struct VolumeListBuildRequest {
    pub user_id: i32,
    pub flags: i32,
    pub caller_is_media_store: bool,
    pub system_user_unlocked: bool,
    pub user_is_demo: bool,
    pub user_key_unlocked: bool,
    pub storage_permission: bool,
}

/// The exact IVold connection selected by StorageManager's current reset attempt.
///
/// Integration uses this only to bind its existing `StorageSessionController` IVold lease to the
/// same native connection.  It is not permission to resolve a second vold Binder or to infer a
/// connection from boot state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StorageSessionControllerResetRequest {
    pub vold_connection_generation: u64,
}

/// Opaque proof that the real `StorageSessionController.onReset` invocation ran its supplied
/// `resetHandlerRunnable` on StorageManager's existing Handler.
///
/// Only [`StorageSessionControllerResetHandlerCancellation::cancel_pending_messages`] can create
/// this receipt.  A source can return it to Storage but cannot manufacture a receipt for another
/// IVold connection or reset attempt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StorageSessionControllerResetHandlerCancellationReceipt {
    vold_connection_generation: u64,
    reset_attempt_generation: u64,
}

/// Narrow, single-use representation of the `Runnable` passed to
/// `StorageSessionController.onReset` in API 34.
///
/// The attached source must invoke [`Self::cancel_pending_messages`] synchronously from the
/// original `onReset` call at the point where Java runs `resetHandlerRunnable.run()`.  Calling it
/// from an `android.bg` continuation would wait on the blocked StorageManager Handler and is
/// rejected rather than creating a cross-Handler deadlock.  A retained or late handle is rejected
/// by both its reset-attempt token and the live IVold generation.
pub struct StorageSessionControllerResetHandlerCancellation {
    state: Weak<VoldState>,
    commands: TypedHandler<StorageVoldCommand>,
    vold_connection_generation: u64,
    reset_attempt_generation: u64,
}

impl StorageSessionControllerResetHandlerCancellation {
    /// Performs API-34's `mHandler.removeCallbacksAndMessages(null)` for this exact reset.
    pub fn cancel_pending_messages(
        &self,
    ) -> Result<StorageSessionControllerResetHandlerCancellationReceipt, StorageManagerMutationError>
    {
        if !self.commands.handler().is_current_thread() {
            return Err(StorageManagerMutationError::ResetEffects(
                "StorageSessionController reset handler callback must run synchronously on \
                 StorageManagerService's Handler"
                    .to_owned(),
            ));
        }
        let state = self
            .state
            .upgrade()
            .ok_or(StorageManagerMutationError::HandlerExited)?;
        let (sender, receiver) = mpsc::sync_channel(1);
        dispatch_command(
            &state,
            StorageVoldCommand::StorageSessionResetHandlerCancelled {
                vold_connection_generation: self.vold_connection_generation,
                reset_attempt_generation: self.reset_attempt_generation,
                response: sender,
            },
        ).map_err(StorageManagerMutationError::Original)?;
        receiver
            .recv()
            .map_err(|_| StorageManagerMutationError::HandlerExited)?
    }
}

/// Receipt for one real `StorageSessionController.onReset` invocation.
///
/// `effects_generation` is supplied by the external owner and must identify its current
/// session-controller/IVold pairing.  `handled` represents Java's `shouldHandle()` branch: the
/// handled constructor requires the opaque receipt returned by the supplied reset Runnable,
/// while `not_handled` represents the branch where API 34 returns without running that Runnable.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StorageSessionControllerResetReceipt {
    vold_connection_generation: u64,
    effects_generation: u64,
    handler_cancellation: Option<StorageSessionControllerResetHandlerCancellationReceipt>,
}

impl StorageSessionControllerResetReceipt {
    /// Builds the receipt for `StorageSessionController.shouldHandle() == false`.
    pub fn not_handled(vold_connection_generation: u64, effects_generation: u64) -> Self {
        Self {
            vold_connection_generation,
            effects_generation,
            handler_cancellation: None,
        }
    }

    /// Builds the receipt for the handled API-34 branch after the supplied Runnable completed.
    pub fn handled(
        vold_connection_generation: u64,
        effects_generation: u64,
        handler_cancellation: StorageSessionControllerResetHandlerCancellationReceipt,
    ) -> Self {
        Self {
            vold_connection_generation,
            effects_generation,
            handler_cancellation: Some(handler_cancellation),
        }
    }

    /// The exact native vold generation on which this external effect was performed.
    pub fn vold_connection_generation(&self) -> u64 {
        self.vold_connection_generation
    }

    /// The external `StorageSessionController`/IVold pairing generation.
    pub fn effects_generation(&self) -> u64 {
        self.effects_generation
    }
}

/// One ordered `mStoraged.onUserStarted` call derived from Storage's own
/// `mSystemUnlockedUsers` reset copy.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StoragedUserStartedRequest {
    pub vold_connection_generation: u64,
    pub storage_session_reset_effects_generation: u64,
    pub user_id: u32,
}

/// Generation-bound receipt for one successful `IStoraged.onUserStarted` transaction.
///
/// `storaged_effects_generation` must be the external source's real current storaged Binder
/// lease/receipt generation, never a guessed readiness value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StoragedUserStartedReceipt {
    vold_connection_generation: u64,
    storage_session_reset_effects_generation: u64,
    user_id: u32,
    storaged_effects_generation: u64,
}

impl StoragedUserStartedReceipt {
    /// Builds a receipt after the real `IStoraged.onUserStarted` Binder transaction succeeds.
    pub fn new(
        vold_connection_generation: u64,
        storage_session_reset_effects_generation: u64,
        user_id: u32,
        storaged_effects_generation: u64,
    ) -> Self {
        Self {
            vold_connection_generation,
            storage_session_reset_effects_generation,
            user_id,
            storaged_effects_generation,
        }
    }

    /// The exact native vold generation on which the storaged call was made.
    pub fn vold_connection_generation(&self) -> u64 {
        self.vold_connection_generation
    }

    /// The matching StorageSessionController reset-effects generation.
    pub fn storage_session_reset_effects_generation(&self) -> u64 {
        self.storage_session_reset_effects_generation
    }

    /// The mSystemUnlockedUsers entry replayed to storaged.
    pub fn user_id(&self) -> u32 {
        self.user_id
    }

    /// The external source's real current `IStoraged` Binder lease generation.
    pub fn storaged_effects_generation(&self) -> u64 {
        self.storaged_effects_generation
    }
}

/// The only external effect surface used by Storage's API-34 vold reset replay.
///
/// Lead Integration attaches this source exactly once after it has paired the existing
/// `StorageSessionController` and `IStoraged` authorities with the same live IVold connection.
/// The source keeps those external Binder owners and any existing `android.bg` placement in their
/// original owner; it owns no Storage state, creates no thread, and never resolves a second vold
/// Binder.  Every operation is invoked synchronously from StorageManager's sole Handler with no
/// Storage mutex held.  A missing pairing, Binder death, or stale receipt must be returned as an
/// error/false result so Storage can invalidate the connection and reconnect rather than publish
/// a partial reset.
pub trait StorageManagerVoldResetEffectsSource: Send + Sync + 'static {
    /// Invokes API-34 `StorageSessionController.onReset` for `request`'s exact IVold generation.
    /// On the handled branch, the source must call `handler_cancellation` from the original
    /// `resetHandlerRunnable` position before returning the handled receipt.
    fn storage_session_controller_on_reset(
        &self,
        request: StorageSessionControllerResetRequest,
        handler_cancellation: StorageSessionControllerResetHandlerCancellation,
    ) -> Result<StorageSessionControllerResetReceipt, native_framework::native_handler_runtime::CallbackFailure>;

    /// Verifies that the reset receipt still names the source's live controller/IVold pairing.
    fn storage_session_reset_receipt_is_current(
        &self,
        receipt: &StorageSessionControllerResetReceipt,
    ) -> Result<bool, String>;

    /// Invokes the real `IStoraged.onUserStarted` only after Storage has completed the preceding
    /// same-user `IVold.onUserStarted` transaction.
    fn storaged_on_user_started(
        &self,
        request: StoragedUserStartedRequest,
    ) -> Result<StoragedUserStartedReceipt, String>;

    /// Verifies that one successful storaged receipt remains current before Storage advances the
    /// reset replay.  A dead/replaced storaged Binder must return false/error rather than be
    /// treated as success.
    fn storaged_user_started_receipt_is_current(
        &self,
        receipt: &StoragedUserStartedReceipt,
    ) -> Result<bool, String>;
}

pub(crate) fn session_reset_failure(message: String)
    -> native_framework::native_handler_runtime::CallbackFailure {
    native_framework::native_handler_runtime::CallbackFailure::new(
        StorageManagerMutationError::ResetEffects(message))
}

/// Original controller invocation/CF, retaining its own session authority and reset Runnable.
/// A completed close is not a requirement that its deliberately unbound Binder remain alive.
pub trait StorageSessionControllerResetAdapter: Send + Sync + 'static {
    fn on_reset(
        &self,
        request: StorageSessionControllerResetRequest,
        handler_cancellation: StorageSessionControllerResetHandlerCancellation,
    ) -> Result<StorageSessionControllerResetReceipt, native_framework::native_handler_runtime::CallbackFailure>;

    fn reset_receipt_is_current(
        &self,
        receipt: &StorageSessionControllerResetReceipt,
    ) -> Result<bool, String>;
}

/// Storage's concrete production reset-effects source.
///
/// It delegates only the real StorageSessionController authority to the narrow adapter above.
/// IStoraged is resolved through the existing native Binder bridge for the exact active IVold
/// generation, with a bridge-owned death-linked lease receipt.  This object holds no VolumeInfo,
/// User, session, or completion state and is called only by StorageManager's existing Handler.
struct NativeStorageManagerVoldResetEffectsSource {
    storage_session_controller: Arc<dyn StorageSessionControllerResetAdapter>,
    bridge: Arc<VoldObserverBridge>,
}

impl NativeStorageManagerVoldResetEffectsSource {
    fn bridge_is_current(&self, connection_generation: u64) -> Result<bool, String> {
        self.bridge
            .is_current_generation(connection_generation)
            .map_err(|error| {
                format!(
                    "cannot read native IVold generation currentness ({}): {}",
                    error.status, error.message
                )
            })
    }

    fn require_bridge_current(&self, connection_generation: u64) -> Result<(), String> {
        if self.bridge_is_current(connection_generation)? {
            Ok(())
        } else {
            Err("native IVold connection generation is no longer current".to_owned())
        }
    }
}

impl StorageManagerVoldResetEffectsSource for NativeStorageManagerVoldResetEffectsSource {
    fn storage_session_controller_on_reset(
        &self,
        request: StorageSessionControllerResetRequest,
        handler_cancellation: StorageSessionControllerResetHandlerCancellation,
    ) -> Result<StorageSessionControllerResetReceipt, native_framework::native_handler_runtime::CallbackFailure> {
        if request.vold_connection_generation == 0 {
            return Err(session_reset_failure("StorageSessionController reset has no IVold generation".to_owned()));
        }
        self.require_bridge_current(request.vold_connection_generation).map_err(session_reset_failure)?;
        let receipt = self
            .storage_session_controller
            .on_reset(request, handler_cancellation)?;
        if receipt.vold_connection_generation() != request.vold_connection_generation
            || receipt.effects_generation() == 0
        {
            return Err(
                "StorageSessionController reset adapter returned a mismatched or zero generation"
                    .to_owned()).map_err(session_reset_failure);
        }
        if !self
            .storage_session_controller
            .reset_receipt_is_current(&receipt).map_err(session_reset_failure)?
        {
            return Err(session_reset_failure("StorageSessionController reset receipt is no longer current".to_owned()));
        }
        self.require_bridge_current(request.vold_connection_generation).map_err(session_reset_failure)?;
        Ok(receipt)
    }

    fn storage_session_reset_receipt_is_current(
        &self,
        receipt: &StorageSessionControllerResetReceipt,
    ) -> Result<bool, String> {
        if receipt.vold_connection_generation() == 0 || receipt.effects_generation() == 0 {
            return Ok(false);
        }
        if !self.bridge_is_current(receipt.vold_connection_generation())? {
            return Ok(false);
        }
        if !self
            .storage_session_controller
            .reset_receipt_is_current(receipt)?
        {
            return Ok(false);
        }
        self.bridge_is_current(receipt.vold_connection_generation())
    }

    fn storaged_on_user_started(
        &self,
        request: StoragedUserStartedRequest,
    ) -> Result<StoragedUserStartedReceipt, String> {
        if request.vold_connection_generation == 0
            || request.storage_session_reset_effects_generation == 0
        {
            return Err("storaged onUserStarted has no current reset generation".to_owned());
        }
        self.require_bridge_current(request.vold_connection_generation)?;
        let storaged_lease_generation = self
            .bridge
            .storaged_on_user_started(request.vold_connection_generation, request.user_id, &mut 0)
            .map_err(|error| {
                format!(
                    "IStoraged.onUserStarted failed ({}): {}",
                    error.status, error.message
                )
            })?;
        let receipt = StoragedUserStartedReceipt::new(
            request.vold_connection_generation,
            request.storage_session_reset_effects_generation,
            request.user_id,
            storaged_lease_generation,
        );
        if !self.storaged_user_started_receipt_is_current(&receipt)? {
            return Err("IStoraged.onUserStarted receipt is no longer current".to_owned());
        }
        Ok(receipt)
    }

    fn storaged_user_started_receipt_is_current(
        &self,
        receipt: &StoragedUserStartedReceipt,
    ) -> Result<bool, String> {
        if receipt.vold_connection_generation() == 0
            || receipt.storage_session_reset_effects_generation() == 0
            || receipt.storaged_effects_generation() == 0
        {
            return Ok(false);
        }
        self.bridge
            .storaged_receipt_is_current(
                receipt.vold_connection_generation(),
                receipt.storaged_effects_generation(),
            )
            .map_err(|error| {
                format!(
                    "cannot read IStoraged lease currentness ({}): {}",
                    error.status, error.message
                )
            })
    }
}

pub(crate) enum StorageVoldCommand {
    SystemReady,
    BootCompleted,
    SecureKeyguardStateChanged(bool),
    StoragedConnected,
    DisconnectedProjection,
    VolumeEffects(VolumeEventReduction),
    VolumeMount { generation: u64, volume_id: String, volume: VolumeReference },
    MountFailureReset,
    DiskScannedBroadcast(native_framework::native_storage_listener_client::StorageDiskScanned),
    DaemonConnected {
        generation: u64,
    },
    Native(NativeVoldEvent),
    KnownUsersChanged,
    AttachUserResetFactsSource {
        source: Arc<dyn UserStorageResetFactsSource>,
        response: mpsc::SyncSender<Result<(), StorageManagerMutationError>>,
    },
    AttachVoldResetEffectsSource {
        source: Arc<dyn StorageManagerVoldResetEffectsSource>,
        response: mpsc::SyncSender<Result<(), StorageManagerMutationError>>,
    },
    StorageSessionControllerInvalidated {
        controller: Arc<NativeStorageSessionControllerResetAdapter>,
    },
    AttachPackageLegacyObbMigrationSource {
        source: PackageLegacyObbMigrationSource,
        response: mpsc::SyncSender<Result<(), StorageManagerMutationError>>,
    },
    RecordSystemUserUnlocked {
        user_id: u32,
        response: mpsc::SyncSender<Result<(), StorageManagerMutationError>>,
    },
    RecordSystemUserCleanup {
        user_id: u32,
        response: mpsc::SyncSender<Result<(), StorageManagerMutationError>>,
    },
    CreateUserKey {
        user_id: i32,
        user_serial: i32,
        ephemeral: bool,
        response: mpsc::SyncSender<Result<(), StorageManagerMutationError>>,
    },
    DestroyUserKey {
        user_id: i32,
        response: mpsc::SyncSender<Result<(), StorageManagerDestroyUserKeyError>>,
    },
    CredentialProjectionBatch {
        user_ids: Vec<i32>,
        response: mpsc::SyncSender<
            Result<Vec<StorageManagerCredentialFact>, StorageManagerMutationError>,
        >,
    },
    RequireCredentialProjectionBatchCurrent {
        projections: Vec<StorageManagerCredentialFact>,
        response: mpsc::SyncSender<Result<(), StorageManagerMutationError>>,
    },
    StorageSessionResetHandlerCancelled {
        vold_connection_generation: u64,
        reset_attempt_generation: u64,
        response: mpsc::SyncSender<
            Result<
                StorageSessionControllerResetHandlerCancellationReceipt,
                StorageManagerMutationError,
            >,
        >,
    },
    CurrentConnectionGeneration {
        response: mpsc::SyncSender<Result<u64, StorageManagerMutationError>>,
    },
    CompleteReplay {
        connection_generation: u64,
        fuse_mounted_users: BTreeSet<u32>,
        response: mpsc::SyncSender<Result<u64, StorageManagerMutationError>>,
    },
    EmulatedFuseReplayed {
        connection_generation: u64,
        user_id: u32,
        mounted_after_migration: bool,
        response:
            mpsc::SyncSender<Result<Option<StorageRecoveryAction>, StorageManagerMutationError>>,
    },
}

struct VoldProducerState {
    private_volume_generation: u64,
    boot_completed: bool,
    daemon_connected: bool,
    uncaught_failure: fn(&str) -> !,
    disks: BTreeMap<String, DiskReference>,
    // StorageManagerService.mContext and its existing ActivityThread mH. The cached Framework
    // StorageManager is fetched only at the original volume-consumer call site, never eagerly.
    context: native_framework::native_context_impl::NativeApplicationContext,
    main_executor: HandlerExecutor,
    // Set during the existing pre-vold StorageSessionController attachment. The Handler mount
    // callback retains this same controller's session-registry ingress, never a new registry.
    session_sink: Option<StorageSessionControllerResetSessionSink>,
    // API-34 mCurrentUserId's initial USER_SYSTEM value. User-switch lifecycle remains gated.
    current_user_id: i32,
    callbacks: Arc<super::listener_registration::StorageManagerCallbacks>,
    broadcasts: Arc<dyn super::StorageInternalBroadcastSource>,
    endpoint: StorageManagerMutationEndpoint,
    bridge: Option<Arc<VoldObserverBridge>>,
    commands: Option<TypedHandler<StorageVoldCommand>>,
    connection_retries: TypedHandler<()>,
    storaged_retries: TypedHandler<()>,
    stopped: bool,
    connect_scheduled: bool,
    active_generation: Option<u64>,
    // API-34 mLocalUnlockedUsers: ordered, deduplicated local history retained across vold death.
    // restoreLocalUnlockedUsers appends; it never replaces this with a daemon snapshot.
    unlocked_users: Vec<u32>,
    // Write-once User authority attachment used only for the reset roster. It owns neither a
    // copied registry nor a lifecycle subscription.
    user_reset_facts_source: Option<Arc<dyn UserStorageResetFactsSource>>,
    // Write-once pairing owned by Integration for the two external API-34 reset effects:
    // StorageSessionController.onReset and IStoraged.onUserStarted.  It owns neither a volume
    // registry nor a second vold connection.
    vold_reset_effects_source: Option<Arc<dyn StorageManagerVoldResetEffectsSource>>,
    next_reset_effect_attempt_generation: u64,
    pending_storage_session_reset: Option<PendingStorageSessionReset>,
    // PackageManagerInternal's one-time legacy-OBB endpoint. It is attached by Integration
    // before Package Binder publication and is never a FUSE or VolumeInfo authority.
    package_legacy_obb_migration_source: Option<PackageLegacyObbMigrationSource>,
    // A Package proof is valid only for one Storage IVold connection generation. Death, reset,
    // and reconnect discard it; Package's durable installd marker remains Package-owned.
    package_legacy_obb_migration_completion: Option<PackageLegacyObbMigrationCompletion>,
    legacy_obb_migration_facts: LegacyObbMigrationFacts,
    // Java's `mSystemUnlockedUsers`, copied before every vold reset. ArrayUtils.appendInt keeps
    // insertion order, which is observable in the subsequent onUserStarted call order.
    system_unlocked_users: Vec<u32>,
    secure_keyguard_showing: bool,
    // Set only after this reset's synchronous vold/user/storaged/keyguard tail completes.
    // Queuing a recovered user's H14 does not mean its volume callbacks already completed.
    reset_replayed_generation: Option<u64>,
    // A caught reset failure is not a successful replay and does not invalidate the live Binder.
    // Only a real new reset trigger clears this derived publication receipt.
    reset_failed_generation: Option<u64>,
    // One live VolumeInfo registry: callback lookup remains by ID while the paired order index
    // preserves AOSP ArrayMap valueAt order for StorageManager.getVolumes and lifecycle loops.
    // UUID/path order, Rust map order, and Binder callback arrival order are not substitutes.
    volumes: VoldVolumeFactsRegistry,
    // StorageManagerService.mSettingsFile is read once before publishing this owner and before
    // addInternalVolumeLocked, when no other holder can observe the state. All later access is
    // under this owner lock. Later onVolumeCreated/getVolumeList work reads this authority;
    // those consumers remain gated until their full VolumeInfo/StorageVolume path is present.
    #[allow(dead_code)]
    settings: StorageSettings,
    // servicesReady assigns the original LocalServices PackageManagerInternal lease before
    // package/appops Binder lookup. tx29 consumes this same lease after its VolumeInfo path
    // is closed; an absent LocalService stays null, not a replacement Package authority.
    #[allow(dead_code)]
    package_manager_internal: Option<native_package_manager_internal_client::PackageManagerInternal>,
    // Present only after the real Storage volume/FUSE lifecycle has declared a complete replay.
    fuse_mounted_users: Option<BTreeSet<u32>>,
    roots_ready: bool,
    disconnected_published: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct PendingStorageSessionReset {
    vold_connection_generation: u64,
    reset_attempt_generation: u64,
    handler_cancellation_observed: bool,
}

/// Storage-owned producer.  Its command target is another Handler identity on the one existing
/// StorageManager Looper, not a thread or a shared cross-owner runtime.
pub struct StorageManagerVoldProducer {
    state: Arc<VoldState>,
    commands: TypedHandler<StorageVoldCommand>,
}

struct VoldCommandDispatcher(Weak<VoldState>);
impl TypedEventDispatcher<StorageVoldCommand> for VoldCommandDispatcher {
    fn dispatch(&self, command: StorageVoldCommand) {
        self.try_dispatch(command).expect("StorageManager Handler callback failed");
    }
    fn try_dispatch(&self, command: StorageVoldCommand)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        match self.0.upgrade() {
            Some(state) => dispatch_command(&state, command),
            None => Ok(()),
        }
    }
}

struct LiveVolumeQuery(Weak<VoldState>);

/// StorageManagerService.WatchedLockedUsers and UserManagerService.WatchedUserStates invalidate
/// one original PropertyInvalidatedCache property; Storage never owns a second cache.
fn invalidate_user_unlocked_cache() -> Result<(), String> {
    let property = std::ffi::CStr::from_bytes_with_nul(b"cache_key.is_user_unlocked\0")
        .expect("literal UserManager cache property");
    native_framework::native_property_invalidated_cache::invalidate(property)
        .map_err(|error| error.to_string())
}

impl super::StorageVolumeQuery for LiveVolumeQuery {
    fn mounted_private_volumes(&self) -> Result<super::StorageMountedWritablePrivateVolumeProjection, ProcessStorageError> {
        let state = self.0.upgrade().ok_or(ProcessStorageError::DependencyNotReady("StorageManager VolumeInfo owner released"))?;
        let state = lock_state(&state);
        if state.stopped {
            return Err(ProcessStorageError::DependencyNotReady("StorageManager VolumeInfo owner stopped"));
        }
        let mounts = private_volume_mounts_from_registry(&state.volumes)
            .map_err(|error| ProcessStorageError::InvalidInput(error.to_string()))?;
        Ok(super::StorageMountedWritablePrivateVolumeProjection {
            storage_generation: state.private_volume_generation,
            mounts,
        })
    }
}

impl StorageManagerVoldProducer {
    /// IStorageManager.getVolumeList's mLock section. This reads the same ordered mVolumes and
    /// mRecords allocations as vold callbacks; it never builds a parallel volume authority.
    pub(crate) fn get_volume_list(&self, request: VolumeListBuildRequest)
        -> Result<Vec<native_framework::native_storage_listener_client::FrameworkStorageVolumeValue>,
            native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::native_storage_listener_client::{
            FrameworkVolumeBuildFacts, FrameworkVolumeDescriptionFacts, FrameworkStorageVolumeValue};
        use native_framework::native_handler_runtime::CallbackFailure;
        use native_framework::native_binder_failure_sdk::status_to_callback_failure;
        let boundary = |message: String| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported, message));
        let m_lock = self.state.monitor.enter();
        let (context, executor) = {
            let state = lock_unpoisoned(&self.state.fields);
            if state.stopped { return Err(status_to_callback_failure(binder::StatusCode::DEAD_OBJECT.into())); }
            (state.context.clone(), state.main_executor.clone())
        };
        let for_write = request.flags & (1 << 8) != 0;
        let real_state = request.flags & (1 << 9) != 0;
        let include_invisible = request.flags & (1 << 10) != 0;
        let mut result: Vec<FrameworkStorageVolumeValue> = Vec::new();
        let mut found_primary = false;
        let mut index = 0;
        loop {
            // valueAt/size are read each iteration, under the original monitor. Retain the
            // actual object but end the Rust state/VolumeInfo borrow before external calls.
            let next = {
                let state = lock_unpoisoned(&self.state.fields);
                state.volumes.volume_order.get(index).map(|id| (id.clone(),
                    state.volumes.by_id.get(id).expect("VolumeInfo order retains its entry").clone()))
            };
            let Some((id, retained_volume)) = next else { break; };
            index += 1;
            let volume = lock_unpoisoned(&retained_volume.0).clone();
            let volume_type = match volume.volume_type {
                Some(kind) if matches!(kind,
                    VOLUME_TYPE_PUBLIC | VOLUME_TYPE_STUB | VOLUME_TYPE_EMULATED) => kind,
                _ => continue,
            };
            let mount_user = volume.mount_user_id.unwrap_or(-10_000);
            if volume_type == VOLUME_TYPE_EMULATED && mount_user != request.user_id { continue; }
            let visible = volume.mount_flags & (2 | 4) != 0;
            let supported = mount_user == request.user_id;
            let matches = if for_write {
                supported && volume.mount_flags & 4 != 0
            } else {
                (supported && visible)
                    || (!visible && include_invisible && volume.path.is_some())
                    || (volume_type == VOLUME_TYPE_PUBLIC && mount_user == -1 && visible)
            };
            if !matches { continue; }
            let report_unmounted = !request.caller_is_media_store &&
                (!request.system_user_unlocked
                    || (volume_type == VOLUME_TYPE_EMULATED && !request.user_key_unlocked)
                    || (!request.storage_permission && !real_state));
            if report_unmounted {
                let message = if !request.system_user_unlocked {
                    format!("Reporting {id} unmounted due to system locked")
                } else if volume_type == VOLUME_TYPE_EMULATED && !request.user_key_unlocked {
                    format!("Reporting {id}unmounted due to {} locked", request.user_id)
                } else { format!("Reporting {id}unmounted due to missing permissions") };
                native_framework::native_log_output::warning_nullable(
                    native_framework::native_log_output::SYSTEM,
                    Some(&"StorageManagerService".to_utf16_vec()),
                    Some(&message.to_utf16_vec()))?;
            }
            let volume_user = if mount_user >= 0 { mount_user } else { request.user_id };
            // VolumeInfo.buildStorageVolume obtains this cached manager even for PUBLIC/STUB.
            let manager = context.storage_manager(executor.clone())
                .map_err(boundary)?
                .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
            // buildStorageVolume reads state/path/fsUuid after getSystemService returns.
            let volume = lock_unpoisoned(&retained_volume.0).clone();
            let facts = FrameworkVolumeBuildFacts {
                description: FrameworkVolumeDescriptionFacts {
                    id: id.clone(), fs_uuid: volume.fs_uuid.clone(), fs_type: volume.fs_type.clone(),
                },
                volume_type, volume_state: volume.volume_state.unwrap_or(0),
                mount_flags: volume.mount_flags, path: volume.path.clone(), user_id: volume_user,
                report_unmounted, volume: Arc::new(ReturnedVolumeInfo {
                    id, volume: retained_volume.clone(),
                }),
            };
            let built = manager.build_storage_volume(facts)?;
            let (primary, current_user) = {
                let volume = lock_unpoisoned(&retained_volume.0);
                (volume.mount_flags & 1 != 0, volume.mount_user_id.unwrap_or(-10_000))
            };
            if primary && current_user == request.user_id {
                result.insert(0, built);
                found_primary = true;
            } else { result.push(built); }
        }
        if request.flags & (1 << 11) != 0 {
            return Err(boundary("Storage getVolumeList recent-record branch is unfinished".into()));
        }
        drop(m_lock); // Original synchronized(mLock) ends before demo/stub synthesis.
        // The original demo volume is appended after mLock and before the missing-primary
        // stub. Do not skip it or silently return an ordinary user's array.
        if request.user_is_demo {
            return Err(boundary("Storage getVolumeList demo preload branch is unfinished".into()));
        }
        if !found_primary {
            native_framework::native_log_output::warning_nullable(
                native_framework::native_log_output::SYSTEM,
                Some(&"StorageManagerService".to_utf16_vec()),
                Some(&"No primary storage defined yet; hacking together a stub".to_utf16_vec()))?;
            let primary_physical = rustutils::system_properties::read_bool(
                "ro.vold.primary_physical", false).map_err(|error|
                    boundary(error.to_string()))?;
            let path = native_framework::native_environment_root::legacy_external_storage_directory()
                .map_err(boundary)?;
            let file = native_file_path_client::FilePath::new(
                path.as_ref().map(|path| path.to_utf16_vec()).as_deref())
                .map_err(native_framework::native_storage_listener_client::file_path_failure)?;
            let description = native_framework::native_system_resources_client::system_string_classified(
                native_framework::native_system_resources_client::storage_volume_strings::UNKNOWNNAME)
                .map_err(native_framework::native_system_resources_client::ResourceReadError::into_callback_failure)?;
            result.insert(0, FrameworkStorageVolumeValue {
                id: Some("stub_primary".to_owned()), path: file.clone(), internal_path: file,
                description: Some(description), primary: true, removable: primary_physical,
                emulated: !primary_physical, externally_managed: false,
                allow_mass_storage: false, max_file_size: 0, owner_user_id: request.user_id,
                converted_uuid: None, fs_uuid: None, state: Some("removed".to_owned()),
            });
        }
        Ok(result)
    }

    #[allow(clippy::too_many_arguments)] // One original Storage constructor call, in evaluation order.
    pub(crate) fn new(
        handler: Handler,
        background_handler: Handler,
        endpoint: StorageManagerMutationEndpoint,
        vold_app_data_isolation_enabled: bool,
        context: native_framework::native_context_impl::NativeApplicationContext,
        main_executor: HandlerExecutor,
        callbacks: Arc<super::listener_registration::StorageManagerCallbacks>,
        broadcasts: Arc<dyn super::StorageInternalBroadcastSource>,
        uncaught_failure: fn(&str) -> !,
    ) -> Result<Arc<Self>, StorageManagerMutationError> {
        // WatchedLockedUsers' field construction invalidates UserManager's process-wide
        // isUserUnlocked/isUserUnlockingOrUnlocked cache before this owner starts.
        invalidate_user_unlocked_cache().map_err(StorageManagerMutationError::Bridge)?;
        let legacy_obb_migration_facts =
            read_legacy_obb_migration_facts(vold_app_data_isolation_enabled)?;
        let settings_path = native_framework::native_environment_root::data_system_platform_path()
            .map_err(|error| StorageManagerMutationError::Bridge(
                format!("Storage settings directory: {error}")))?
            .join("storage.xml");
        let mut settings = StorageSettings::default();
        if let Err(error) = settings.read_settings(&settings_path) {
            // readSettingsLocked catches IO/XML failures after retaining the parsed prefix.
            // The original Slog.wtf reports them without replacing that in-memory state.
            native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, "StorageManagerService",
                &format!("Failed reading metadata: {error}"),
                Some(&std::backtrace::Backtrace::force_capture().to_string()));
        }
        let mut volumes = VoldVolumeFactsRegistry::default();
        volumes.insert_created(
            VOLUME_ID_PRIVATE_INTERNAL.to_owned(),
            VoldVolumeFacts::internal_from_environment()?,
        );
        let state = Arc::new_cyclic(|weak_state: &Weak<VoldState>| {
            let weak_state = weak_state.clone();
            let storaged_weak_state = weak_state.clone();
            let connection_retries = background_handler.typed(Arc::new(move |()| {
                if let Some(state) = weak_state.upgrade() {
                    connect_vold(&state);
                }
            })
                as Arc<dyn TypedEventDispatcher<()>>);
            let storaged_retries = background_handler.typed(Arc::new(move |()| {
                if let Some(state) = storaged_weak_state.upgrade() {
                    connect_storaged(&state);
                }
            })
                as Arc<dyn TypedEventDispatcher<()>>);
            VoldState::new(VoldProducerState {
                private_volume_generation: 1,
                boot_completed: false,
                daemon_connected: false,
                uncaught_failure,
                disks: BTreeMap::new(),
                context,
                main_executor,
                session_sink: None,
                current_user_id: 0,
                callbacks,
                broadcasts,
                endpoint,
                bridge: None,
                commands: None,
                connection_retries,
                storaged_retries,
                stopped: false,
                connect_scheduled: false,
                active_generation: None,
                unlocked_users: Vec::new(),
                user_reset_facts_source: None,
                vold_reset_effects_source: None,
                next_reset_effect_attempt_generation: 0,
                pending_storage_session_reset: None,
                package_legacy_obb_migration_source: None,
                package_legacy_obb_migration_completion: None,
                legacy_obb_migration_facts,
                // API-34 initializes mSystemUnlockedUsers to EmptyArray.INT. This is local Storage
                // history, not a synthesized vold/FUSE completion fact.
                system_unlocked_users: Vec::new(),
                secure_keyguard_showing: true,
                reset_replayed_generation: None,
                reset_failed_generation: None,
                volumes,
                settings,
                package_manager_internal: None,
                fuse_mounted_users: None,
                roots_ready: false,
                disconnected_published: false,
            })
        });
        let weak_state = Arc::downgrade(&state);
        let commands = handler.typed(Arc::new(VoldCommandDispatcher(weak_state)));
        let bridge = Arc::new(
            VoldObserverBridge::new(commands.clone(), Arc::downgrade(&state))
                .map_err(|error| error.mutation_error())?,
        );
        {
            let mut state_guard = lock_state(&state);
            state_guard.endpoint.attach_volume_query(Arc::new(LiveVolumeQuery(Arc::downgrade(&state))))?;
            state_guard.commands = Some(commands.clone());
            state_guard.bridge = Some(bridge);
        }
        Ok(Arc::new(Self { state, commands }))
    }

    pub(crate) fn start(&self) {
        // StorageManagerService.start() invokes connectVold on its caller, not mHandler.
        connect_storaged(&self.state);
        connect_vold(&self.state);
    }

    pub(crate) fn set_package_manager_internal(
        &self,
        package_manager: Option<native_package_manager_internal_client::PackageManagerInternal>,
    ) {
        // The original volatile mPmInternal assignment occurs on the servicesReady caller.
        // It is not a Handler command and does not manufacture a lease if LocalServices is null.
        lock_state(&self.state).package_manager_internal = package_manager;
    }

    /// The servicesReady mPmInternal field read by getVolumeList before any identity clear.
    pub(crate) fn package_manager_internal(&self)
        -> Option<native_package_manager_internal_client::PackageManagerInternal> {
        lock_state(&self.state).package_manager_internal.clone()
    }

    /// Original isSystemUnlocked(USER_SYSTEM) read before getVolumeList clears Binder identity.
    pub(crate) fn system_user_unlocked(&self) -> bool {
        lock_state(&self.state).system_unlocked_users.contains(&0)
    }

    /// The original StorageManagerService.mContext, retained across Binder calls.
    pub(crate) fn context(&self) -> native_framework::native_context_impl::NativeApplicationContext {
        lock_state(&self.state).context.clone()
    }

    pub(crate) fn storage_session_user_stopping(&self, user_id: i32) -> Result<(), String> {
        let sink = lock_state(&self.state).session_sink.clone()
            .ok_or_else(|| "StorageSessionController is null".to_owned())?;
        sink.on_user_stopping(user_id)
    }

    /// Read mLocalUnlockedUsers at the original identity-cleared getVolumeList point.
    pub(crate) fn local_user_key_unlocked(&self, user_id: i32) -> binder::Result<bool> {
        let state = lock_state(&self.state);
        if state.stopped { return Err(binder::StatusCode::DEAD_OBJECT.into()); }
        Ok(u32::try_from(user_id).map_or(false,
            |user_id| state.unlocked_users.contains(&user_id)))
    }

    pub(crate) fn boot_completed(&self) {
        // AOSP writes volatile mBootCompleted on the phase caller before posting the Handler
        // message; this is not a Handler-only flag and not inferred from vold readiness.
        lock_state(&self.state).boot_completed = true;
        let _ = self.commands.send(StorageVoldCommand::BootCompleted, MessageOptions::default());
    }

    pub(crate) fn system_ready(&self) {
        // API-34 posts H_SYSTEM_READY to this existing Handler after registering the
        // ActivityTaskManagerInternal.ScreenObserver. Keep that ordering explicit.
        let _ = self.commands.send(StorageVoldCommand::SystemReady, MessageOptions::default());
    }

    pub(crate) fn secure_keyguard_state_changed(&self, showing: bool) {
        let _ = self.commands.send(
            StorageVoldCommand::SecureKeyguardStateChanged(showing),
            MessageOptions::default(),
        );
    }

    pub(crate) fn completion_sink(self: &Arc<Self>) -> StorageManagerVoldCompletionSink {
        StorageManagerVoldCompletionSink {
            producer: Arc::clone(self),
        }
    }

    pub(crate) fn attach_user_reset_facts_source(
        &self,
        source: Arc<dyn UserStorageResetFactsSource>,
    ) -> Result<(), StorageManagerMutationError> {
        self.send_or_dispatch(|response| StorageVoldCommand::AttachUserResetFactsSource {
            source,
            response,
        })
    }

    pub(crate) fn attach_vold_reset_effects_source(
        &self,
        source: Arc<dyn StorageManagerVoldResetEffectsSource>,
    ) -> Result<(), StorageManagerMutationError> {
        self.send_or_dispatch(
            |response| StorageVoldCommand::AttachVoldResetEffectsSource { source, response },
        )
    }

    /// Attaches Storage's production reset-effects source exactly once.
    ///
    /// The only foreign authority is the actual StorageSessionController adapter.  IStoraged is
    /// intentionally not supplied by Integration: the source leases its real Binder through this
    /// same observer's active IVold generation, so it cannot silently pair a second vold client
    /// or survive a Binder death/replacement.
    pub(crate) fn attach_native_vold_reset_effects_source(
        &self,
        storage_session_controller: Arc<dyn StorageSessionControllerResetAdapter>,
    ) -> Result<(), StorageManagerMutationError> {
        let bridge = {
            let state = lock_state(&self.state);
            if state.stopped {
                return Err(StorageManagerMutationError::HandlerExited);
            }
            state.bridge.clone().ok_or_else(|| {
                StorageManagerMutationError::Bridge(
                    "vold observer bridge is unavailable for reset-effects attachment".to_owned(),
                )
            })?
        };
        self.attach_vold_reset_effects_source(Arc::new(
            NativeStorageManagerVoldResetEffectsSource {
                storage_session_controller,
                bridge,
            },
        ))
    }

    /// Constructs Storage's native API-34 StorageSessionController reset authority and attaches
    /// it to the already-frozen reset-effects source exactly once.
    ///
    /// The only constructor input is the real ExternalStorageService Binder reset client.  Its
    /// death/replacement callback receives the returned sink during construction; all controller
    /// and session mutations remain on this existing StorageManager Handler.  This method is
    /// intentionally exported only as Storage's narrow pre-start composition attachment point.
    /// The producer itself exposes no mutable registry or second Handler.
    pub fn attach_native_storage_session_controller_reset_effects_source(
        &self,
        external_service: Arc<dyn ExternalStorageSessionResetBinder>,
        reset_failure_killer: Arc<dyn ExternalStorageServiceResetFailureKiller>,
        packages: Arc<dyn crate::native_package_service::activity_manager_consumer::PackageExternalStorageServiceFactsSource>,
        binding: Arc<dyn super::ExternalStorageServiceBindingSource>,
    ) -> Result<NativeStorageSessionControllerResetAttachment, StorageManagerMutationError> {
        let bridge = {
            let state = lock_state(&self.state);
            if state.stopped {
                return Err(StorageManagerMutationError::HandlerExited);
            }
            // Unlike the older generic adapter, the native controller owns the real
            // StorageUserConnection session registry.  Constructing it after any IVold connect
            // could silently begin from an invented empty registry, because neither VolumeInfo
            // nor a FUSE set describes the sessions already created by onVolumeMount.  The host
            // must therefore attach this exact controller before `start()` queues the first
            // connection, then route the real lifecycle mutations through its returned sink.
            if state.connect_scheduled || state.active_generation.is_some() {
                return Err(StorageManagerMutationError::ResetEffects(
                    "native StorageSessionController reset authority must attach before the first \
                     IVold connection"
                        .to_owned(),
                ));
            }
            if state.vold_reset_effects_source.is_some() {
                return Err(StorageManagerMutationError::ResetEffects(
                    "vold reset-effects source is already attached".to_owned(),
                ));
            }
            state.bridge.clone().ok_or_else(|| {
                StorageManagerMutationError::Bridge(
                    "vold observer bridge is unavailable for StorageSessionController attachment"
                        .to_owned(),
                )
            })?
        };
        let attachment = NativeStorageSessionControllerResetAdapter::attach(
            self.commands.clone(),
            bridge,
            external_service,
            reset_failure_killer,
            packages,
            binding,
        )
        .map_err(StorageManagerMutationError::ResetEffects)?;
        self.attach_native_vold_reset_effects_source(attachment.adapter.clone())?;
        lock_state(&self.state).session_sink = Some(attachment.session_sink.clone());
        Ok(attachment)
    }

    pub(crate) fn attach_package_legacy_obb_migration_source(
        &self,
        source: PackageLegacyObbMigrationSource,
    ) -> Result<(), StorageManagerMutationError> {
        self.send_or_dispatch(|response| {
            StorageVoldCommand::AttachPackageLegacyObbMigrationSource { source, response }
        })
    }

    pub(crate) fn system_unlocked_users_producer(
        self: &Arc<Self>,
    ) -> StorageManagerSystemUnlockedUsersProducer {
        StorageManagerSystemUnlockedUsersProducer {
            producer: Arc::clone(self),
        }
    }

    pub(crate) fn user_storage_producer(self: &Arc<Self>) -> StorageManagerUserStorageVoldProducer {
        StorageManagerUserStorageVoldProducer {
            producer: Arc::clone(self),
        }
    }

    pub(crate) fn replay_waker(&self) -> Arc<dyn StorageVoldReplayWaker> {
        Arc::new(StorageManagerVoldReplayWakeup {
            commands: self.commands.clone(),
        })
    }

    pub(crate) fn shutdown(&self) {
        let bridge = {
            let mut state = lock_state(&self.state);
            if state.stopped {
                return;
            }
            state.stopped = true;
            state.connect_scheduled = false;
            state.active_generation = None;
            state.unlocked_users.clear();
            state.user_reset_facts_source = None;
            state.vold_reset_effects_source = None;
            state.pending_storage_session_reset = None;
            state.package_legacy_obb_migration_source = None;
            state.package_legacy_obb_migration_completion = None;
            state.system_unlocked_users.clear();
            state.reset_replayed_generation = None;
            state.volumes.clear();
            state.disks.clear();
            state.fuse_mounted_users = None;
            state.roots_ready = false;
            state.bridge.take()
        };
        // Release transport ownership outside the Storage lock; callbacks retain their own
        // ingress references and observe stopped before performing owner work.
        drop(bridge);
    }

    fn dispatch_direct(&self, command: StorageVoldCommand)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        dispatch_command(&self.state, command)
    }

    fn send_or_dispatch<R>(
        &self,
        command: impl FnOnce(
            mpsc::SyncSender<Result<R, StorageManagerMutationError>>,
        ) -> StorageVoldCommand,
    ) -> Result<R, StorageManagerMutationError>
    where
        R: Send + 'static,
    {
        let (sender, receiver) = mpsc::sync_channel(1);
        let command = command(sender);
        if self.commands.handler().is_current_thread() {
            self.dispatch_direct(command).map_err(StorageManagerMutationError::Original)?;
        } else {
            self.commands
                .send(command, MessageOptions::default())
                .map_err(|error| StorageManagerMutationError::Handler(error.to_string()))?;
        }
        receiver
            .recv()
            .map_err(|_| StorageManagerMutationError::HandlerExited)?
    }
}

/// Storage's raw classification of API-34 `IVold.destroyUserKey` failure.
///
/// `KeyUnavailable` is reserved for vold's historical service-specific-zero result from
/// `translateBool(false)`. Binder death, stale generation, permission exceptions, malformed
/// replies, and non-zero service errors are `Failure`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StorageManagerDestroyUserKeyError {
    /// IVold reported its API-34 service-specific-zero result for a missing/partial key.
    KeyUnavailable(String),
    /// Transport, stale-generation, permission, or another IVold failure.
    Failure(String),
}

/// Active-generation producer for StorageManager's UserManager/UserDataPreparer IVold calls and
/// the matching `mLocalUnlockedUsers` query.
///
/// Key operations use the existing Handler. UserDataPreparer's synchronous prepare/destroy
/// calls and VolumeInfo query retain their original caller thread. This handle owns no Binder,
/// generation, cache, registry, or thread; its producer reuses the same death-linked IVold lease
/// as reset and VolumeInfo replay.
#[derive(Clone)]
pub struct StorageManagerUserStorageVoldProducer {
    producer: Arc<StorageManagerVoldProducer>,
}

impl StorageManagerUserStorageVoldProducer {
    /// Original mRecords.values under the same reentrant Storage mLock.
    pub(crate) fn get_volume_records(&self, _flags: i32)
        -> Result<native_framework::native_storage_listener_client::StorageVolumeRecordArray,
            native_framework::native_handler_runtime::CallbackFailure> {
        let state = lock_state(&self.producer.state);
        if state.stopped { return Err(native_framework::native_binder_failure_sdk::status_to_callback_failure(
            binder::StatusCode::DEAD_OBJECT.into())); }
        Ok(Some(state.settings.records().iter().map(|record| Some(record.clone()
            as Arc<dyn native_framework::native_storage_listener_client::StorageVolumeRecordInfo>)).collect()))
    }
    /// Original getVolumes ignores flags, captures the ArrayMap's references under mLock,
    /// then releases it. The in-process caller sees those very same VolumeInfo objects.
    pub(crate) fn get_volumes(&self, _flags: i32)
        -> Result<native_framework::native_storage_listener_client::StorageVolumeInfoArray,
            native_framework::native_handler_runtime::CallbackFailure> {
        let state = lock_state(&self.producer.state);
        if state.stopped { return Err(native_framework::native_binder_failure_sdk::status_to_callback_failure(
            binder::StatusCode::DEAD_OBJECT.into())); }
        Ok(Some(state.volumes.reference_snapshot().into_iter().map(Some).collect()))
    }
    /// StorageManagerService checkpoint methods run on the original caller thread. The shared
    /// producer retains mVold; neither its Handler nor a freshly resolved vold is substituted.
    pub(crate) fn checkpoint(&self, operation: i32, tries: i32, message: &str, retry: bool)
        -> binder::Result<bool> {
        let bridge = {
            let state = lock_state(&self.producer.state);
            if state.stopped { return Err(binder::StatusCode::DEAD_OBJECT.into()); }
            state.bridge.clone().ok_or_else(|| binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER, Some("StorageManager mVold is null")))?
        };
        let message = std::ffi::CString::new(message).map_err(|_| binder::Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_STATE, Some("checkpoint embedded-NUL transport is unfinished")))?;
        unsafe extern "C" fn receive(context: *mut c_void, bytes: *const u8, size: usize) {
            let result = (|| {
                let parcel = binder::binder_impl::Parcel::unmarshal(std::slice::from_raw_parts(bytes, size))?;
                let status: binder::Status = parcel.read()?;
                if !status.is_ok() { return Err(status); }
                Ok(if parcel.get_data_position() < parcel.get_data_size() { parcel.read()? } else { false })
            })();
            *context.cast::<Option<binder::Result<bool>>>() = Some(result);
        }
        let mut result: Option<binder::Result<bool>> = None;
        // The callback is synchronous; bridge and stack result outlive its one invocation.
        let status = unsafe { native_storage_vold_observer_checkpoint(bridge.observer.as_ptr(),
            operation, tries, message.as_ptr(), i32::from(retry),
            (&mut result as *mut Option<binder::Result<bool>>).cast(), receive) };
        if status != 0 { return Err(binder::Status::from(status)); }
        result.ok_or(binder::StatusCode::UNEXPECTED_NULL)?
    }
    /// Original getWritablePrivateVolumes/getFsUuid query on the caller thread under mLock.
    /// UserDataPreparer skips null UUIDs and handles internal storage explicitly. Neither path
    /// metadata nor reset/FUSE/AppData preparation is a prerequisite for this query.
    pub fn writable_private_volume_uuids(
        &self,
    ) -> Result<Vec<String>, StorageManagerMutationError> {
        let state = lock_state(&self.producer.state);
        if state.stopped {
            return Err(ProcessStorageError::DependencyNotReady(
                "StorageManager VolumeInfo owner stopped",
            ).into());
        }
        Ok(state.volumes.iter_ordered().filter_map(|(_, volume)| {
            if volume.is_private() && volume.volume_state == Some(VOLUME_STATE_MOUNTED) {
                volume.fs_uuid.clone()
            } else {
                None
            }
        }).collect())
    }

    /// Calls `IVold.createUserKey` on Storage's current death-linked generation.
    pub fn create_user_key(
        &self,
        user_id: i32,
        user_serial: i32,
        ephemeral: bool,
    ) -> Result<(), StorageManagerMutationError> {
        self.producer
            .send_or_dispatch(|response| StorageVoldCommand::CreateUserKey {
                user_id,
                user_serial,
                ephemeral,
                response,
            })
    }

    /// Calls `IVold.destroyUserKey` and preserves the missing-key error class.
    pub fn destroy_user_key(&self, user_id: i32) -> Result<(), StorageManagerDestroyUserKeyError> {
        if self.producer.commands.handler().is_current_thread() {
            // Same dispatch body on the same Handler. This response-only command has no
            // reset callback failure; retain its original typed destroy-user-key result.
            return destroy_user_key(&self.producer.state, user_id);
        }
        let (sender, receiver) = mpsc::sync_channel(1);
        let command = StorageVoldCommand::DestroyUserKey {
            user_id,
            response: sender,
        };
        if let Err(error) = self
            .producer
            .commands
            .send(command, MessageOptions::default())
        {
            return Err(StorageManagerDestroyUserKeyError::Failure(
                error.to_string(),
            ));
        }
        receiver.recv().map_err(|_| {
            StorageManagerDestroyUserKeyError::Failure(
                StorageManagerMutationError::HandlerExited.to_string(),
            )
        })?
    }

    /// Reads API-34's `mLocalUnlockedUsers` on the caller thread under the original mLock.
    pub fn is_user_key_unlocked(&self, user_id: i32) -> Result<bool, StorageManagerMutationError> {
        is_user_key_unlocked(&self.producer.state, user_id)
    }

    /// API-34 unlockUserKey executes IVold on the Binder caller thread, then appends to
    /// mLocalUnlockedUsers under StorageManager's original lock after IVold succeeded.
    pub fn unlock_user_key(&self, user_id: i32, user_serial: i32,
        secret: &[u8]) -> binder::Result<()> {
        let storage_user_id = u32::try_from(user_id).map_err(|_| binder::Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_ARGUMENT, Some("negative Android user ID")))?;
        let generation = self.with_user_key_secret(secret, |bridge, generation, secret|
            bridge.unlock_user_key(generation, user_id, user_serial, secret))?;
        let endpoint = {
            let mut state = lock_state(&self.producer.state);
            if state.stopped || state.active_generation != Some(generation) {
                return Err(binder::StatusCode::DEAD_OBJECT.into());
            }
            if !state.unlocked_users.contains(&storage_user_id) {
                state.unlocked_users.push(storage_user_id);
            }
            invalidate_user_unlocked_cache().map_err(|error|
                binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
                    Some(&error)))?;
            state.endpoint.clone()
        };
        endpoint.set_user_key_unlocked(storage_user_id, true).map(|_| ()).map_err(|error|
            binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
                Some(&error.to_string())))
    }

    /// Same active vold connection, on the caller's Binder thread. Successful
    /// protection changes the CE key's wrapping and leaves its unlocked state alone.
    pub fn set_user_key_protection(&self, user_id: i32, secret: &[u8]) -> binder::Result<()> {
        self.with_user_key_secret(secret, |bridge, generation, secret|
            bridge.set_user_key_protection(generation, user_id, secret)).map(|_| ())
    }

    fn with_user_key_secret(&self, secret: &[u8],
        operation: impl FnOnce(&VoldObserverBridge, u64, &[u8]) -> binder::Result<()>,
    ) -> binder::Result<u64> {
        let (bridge, generation) = {
            let state = lock_state(&self.producer.state);
            if state.stopped { return Err(binder::StatusCode::DEAD_OBJECT.into()); }
            let missing = || binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                Some("StorageManager mVold is null"));
            let generation = state.active_generation.ok_or_else(missing)?;
            let bridge = state.bridge.clone().ok_or_else(missing)?;
            (bridge, generation)
        };
        let mut secret_hex = Vec::with_capacity(secret.len() * 2);
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        for byte in secret {
            secret_hex.push(HEX[(byte >> 4) as usize]);
            secret_hex.push(HEX[(byte & 15) as usize]);
        }
        let result = operation(&bridge, generation, &secret_hex);
        for byte in &mut secret_hex {
            unsafe { std::ptr::write_volatile(byte, 0); }
        }
        result.map(|()| generation)
    }

    /// StorageManagerService still appends the user under mLock when FBE is disabled; it
    /// deliberately does not transact with IVold in that branch.
    pub fn mark_user_key_unlocked_without_vold(&self, user_id: i32) -> binder::Result<()> {
        let storage_user_id = u32::try_from(user_id).map_err(|_| binder::Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_ARGUMENT, Some("negative Android user ID")))?;
        let endpoint = {
            let mut state = lock_state(&self.producer.state);
            if state.stopped { return Err(binder::StatusCode::DEAD_OBJECT.into()); }
            if !state.unlocked_users.contains(&storage_user_id) {
                state.unlocked_users.push(storage_user_id);
            }
            invalidate_user_unlocked_cache().map_err(|error|
                binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
                    Some(&error)))?;
            state.endpoint.clone()
        };
        endpoint.set_user_key_unlocked(storage_user_id, true).map(|_| ()).map_err(|error|
            binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
                Some(&error.to_string())))
    }

    /// Reads one ordered credential projection batch on StorageManager's existing Handler.
    ///
    /// The producer performs exactly one live `IVold.getUnlockedUsers()` query for the complete
    /// input and stamps every row with that death-linked connection generation. It owns no
    /// Rollback or User state and retains no result after this call.
    pub fn credential_projection_batch(
        &self,
        user_ids: &[i32],
    ) -> Result<Vec<StorageManagerCredentialFact>, StorageManagerMutationError> {
        let user_ids = user_ids.to_vec();
        self.producer
            .send_or_dispatch(|response| StorageVoldCommand::CredentialProjectionBatch {
                user_ids,
                response,
            })
    }

    /// Atomically rechecks a complete credential projection batch on Storage's Handler.
    ///
    /// Currentness includes the nonzero IVold generation, the read-only file-encryption facts,
    /// and every requested user's current live-vold key state. An empty batch still requires a
    /// live death-linked IVold query, because absence of consumers is not Storage attachment.
    pub fn require_credential_projection_batch_current(
        &self,
        projections: &[StorageManagerCredentialFact],
    ) -> Result<(), StorageManagerMutationError> {
        let projections = projections.to_vec();
        self.producer.send_or_dispatch(|response| {
            StorageVoldCommand::RequireCredentialProjectionBatchCurrent {
                projections,
                response,
            }
        })
    }

    /// Calls `IVold.prepareUserStorage`; `None` denotes the internal private volume.
    pub fn prepare_user_storage(
        &self,
        volume_uuid: Option<&str>,
        user_id: i32,
        user_serial: i32,
        storage_flags: i32,
    ) -> Result<(), StorageUserDataError> {
        // Original local StorageManagerService call while Package's mInstallLock is held:
        // capture the current mVold under its short lock, then invoke Binder on this caller.
        prepare_user_storage(&self.producer.state, volume_uuid, user_id, user_serial, storage_flags)
    }

    /// Calls `IVold.destroyUserStorage`; `None` denotes the internal private volume.
    pub fn destroy_user_storage(
        &self,
        volume_uuid: Option<&str>,
        user_id: i32,
        storage_flags: i32,
    ) -> Result<(), StorageUserDataError> {
        destroy_user_storage(&self.producer.state, volume_uuid, user_id, storage_flags)
    }
}

impl crate::native_watchdog::Monitor for StorageManagerVoldProducer {
    fn name(&self) -> &'static str { "com.android.server.StorageManagerService" }

    fn monitor(&self) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::{native_binder_failure_sdk as failure,
            native_handler_runtime::CallbackFailure, native_log_wtf as log,
            native_throwable_sdk as throwable};
        // Java monitor() does NOT acquire mLock. This short Rust storage borrow only pins
        // the existing transport; no Storage monitor/storage guard spans IPC or reporting.
        let bridge = lock_unpoisoned(&self.state.fields).bridge.clone();
        let binder = bridge.as_ref().and_then(|bridge| unsafe {
            // The C++ observer copies its current IBinder under its own short storage lock,
            // then issues exactly one owned NDK reference outside that lock. No lookup,
            // descriptor probe, class association or connection-generation gate is added.
            binder::unstable_api::new_spibinder(
                native_storage_vold_observer_monitor_binder(bridge.observer.as_ptr()).cast())
        });
        let result = (|| -> Result<(), CallbackFailure> {
            let binder = binder.as_ref().ok_or_else(throwable::null_pointer_failure)?;
            // IVold.aidl: setListener, abortFuse, monitor. Original synchronous Java proxy:
            // same declared interface token, flags 0, no arguments or identity clear.
            let reply = failure::transact_with_descriptor(binder,
                &"android.os.IVold".to_utf16_vec(),
                binder::binder_impl::FIRST_CALL_TRANSACTION + 2, 0, true, |_| Ok(()))
                .map_err(|error| error.failure)?;
            let parcel = reply.parcel.as_ref().ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::InvalidData,
                    "IVold.monitor synchronous reply is absent")))?;
            failure::read_exception(parcel.borrowed_ref()).map_err(|error| error.failure)
        })();
        let Err(original) = result else { return Ok(()); };
        // A thrown completion may escape the checker. Retain the SAME old Binder/observer
        // and Storage fields through its final release RETURN, including concurrent shutdown.
        // The generic Throwable reader has a finite checked-Exception list. Binder's
        // original retained RemoteException family is an additional positive producer fact;
        // constructor Error/unknown failures still do not acquire catch membership.
        if !throwable::is_exception(&original) && !failure::is_remote_callback_failure(&original) {
            return Err(original);
        }
        let Some(readout) = throwable::borrowed_readout(&original) else { return Err(original); };
        let Some(root) = (unsafe { readout.root() }) else { return Err(original); };
        let Some(description) = (unsafe { root.description.as_ref() }) else { return Err(original); };
        let message = match description.nullable_message() {
            Ok(message) => message,
            Err(2) => return Err(throwable::out_of_memory_failure()),
            Err(_) => return Err(original),
        };
        let Some(cause) = throwable::retained_cause(&original) else { return Err(original); };
        // Exact Slog.wtf(TAG, e): original nullable getMessage plus the original Throwable.
        // Error/constructor failures above are not swallowed as Exception. A WTF/print failure
        // escapes unchanged, with this call's original completion/source retained to RETURN.
        match unsafe { log::wtf_exception_units(log::SYSTEM,
            "StorageManagerService", message, cause) } {
            Ok(_) => Ok(()),
            Err(error) => Err(error.into_callback_failure()),
        }
    }
}

impl Drop for StorageManagerVoldProducer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// The only external Storage/vold lifecycle surface. Its caller supplies facts only after an
/// actual complete VolumeInfo/FUSE lifecycle boundary and every required legacy-OBB migration;
/// one `TYPE_EMULATED`/`STATE_MOUNTED` callback, an empty set, boot completion, and
/// `getUnlockedUsers()` are not such a boundary. This sink supplies no defaults and rejects an
/// old vold connection generation.
#[derive(Clone)]
pub struct StorageManagerVoldCompletionSink {
    producer: Arc<StorageManagerVoldProducer>,
}

impl StorageManagerVoldCompletionSink {
    /// Returns the current live IVold connection generation through the Storage Handler.
    pub fn current_connection_generation(&self) -> Result<u64, StorageManagerMutationError> {
        self.producer
            .send_or_dispatch(|response| StorageVoldCommand::CurrentConnectionGeneration {
                response,
            })
    }

    /// Supplies the exact FUSE-mounted user set only after full VolumeInfo replay and every
    /// required legacy-OBB migration. Storage cross-checks this against its current per-volume
    /// lifecycle, but it cannot infer the caller's global replay-complete receipt from IVold.
    /// The producer derives mounted private roots solely from its same-generation IVold callbacks
    /// plus Environment's actual internal data root.
    pub fn complete_vold_replay(
        &self,
        connection_generation: u64,
        fuse_mounted_users: BTreeSet<u32>,
    ) -> Result<u64, StorageManagerMutationError> {
        self.producer
            .send_or_dispatch(|response| StorageVoldCommand::CompleteReplay {
                connection_generation,
                fuse_mounted_users,
                response,
            })
    }

    /// Publishes one post-migration emulated FUSE transition.  If a remount action is returned,
    /// the Storage/AMS integration executes it outside both owners' locks.
    pub fn on_emulated_fuse_replayed(
        &self,
        connection_generation: u64,
        user_id: u32,
        mounted_after_migration: bool,
    ) -> Result<Option<StorageRecoveryAction>, StorageManagerMutationError> {
        self.producer
            .send_or_dispatch(|response| StorageVoldCommand::EmulatedFuseReplayed {
                connection_generation,
                user_id,
                mounted_after_migration,
                response,
            })
    }
}

/// Narrow receipt sink for StorageManagerService's own `mSystemUnlockedUsers` history.
///
/// `record_complete_unlock` is called only when the existing `H_COMPLETE_UNLOCK_USER` handler
/// reaches `completeUnlockUser`; it is not an alias for User's `UNLOCKING` state or an IVold
/// success inference. `record_cleanup_user` is called at Storage's
/// `onCleanupUser` boundary. Both commands serialize with vold reset on StorageManager's one
/// Handler and preserve API-34 append/remove ordering across vold death and reconnect.
#[derive(Clone)]
pub struct StorageManagerSystemUnlockedUsersProducer {
    producer: Arc<StorageManagerVoldProducer>,
}

impl StorageManagerSystemUnlockedUsersProducer {
    /// Records the exact `completeUnlockUser(user_id)` handler edge. Duplicate completion is
    /// intentionally idempotent, matching API-34's already-unlocked guard.
    pub fn record_complete_unlock(&self, user_id: u32) -> Result<(), StorageManagerMutationError> {
        self.producer
            .send_or_dispatch(|response| StorageVoldCommand::RecordSystemUserUnlocked {
                user_id,
                response,
            })
    }

    /// Removes a user only after Storage's `onCleanupUser(user_id)` lifecycle edge.
    pub fn record_cleanup_user(&self, user_id: u32) -> Result<(), StorageManagerMutationError> {
        self.producer
            .send_or_dispatch(|response| StorageVoldCommand::RecordSystemUserCleanup {
                user_id,
                response,
            })
    }
}

struct StorageManagerVoldReplayWakeup {
    commands: TypedHandler<StorageVoldCommand>,
}

impl StorageVoldReplayWaker for StorageManagerVoldReplayWakeup {
    fn known_users_changed(&self) {
        let _ = self.commands.send(
            StorageVoldCommand::KnownUsersChanged,
            MessageOptions::default(),
        );
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum VoldResetReplayState {
    WaitingForBootOrDaemon,
    WaitingForUserFactsSource,
    WaitingForResetEffectsSource,
    ReportedFailure,
    Complete,
}

fn attach_user_reset_facts_source(
    state: &Arc<VoldState>,
    source: Arc<dyn UserStorageResetFactsSource>,
) -> Result<(), StorageManagerMutationError> {
    {
        let state = lock_state(state);
        if state.stopped {
            return Err(StorageManagerMutationError::HandlerExited);
        }
        if state.user_reset_facts_source.is_some() {
            return Err(StorageManagerMutationError::UserFacts(
                "User reset facts source is already attached".to_owned(),
            ));
        }
    }

    // A failed attachment must not become a retained, permanently unready source. This is a
    // readiness/currentness check only: it caches neither the roster nor an empty substitute.
    let snapshot = source
        .snapshot()
        .map_err(StorageManagerMutationError::UserFacts)?;
    validate_user_reset_snapshot(&snapshot)?;
    ensure_user_snapshot_current(&source, &snapshot)?;

    {
        let mut state = lock_state(state);
        if state.stopped {
            return Err(StorageManagerMutationError::HandlerExited);
        }
        if state.user_reset_facts_source.is_some() {
            return Err(StorageManagerMutationError::UserFacts(
                "User reset facts source was concurrently attached".to_owned(),
            ));
        }
        state.user_reset_facts_source = Some(source);
    }

    // The dispatcher acknowledges the one-time attachment before it drives a live generation.
    // This prevents a User/Integration caller from synchronously waiting on an external reset
    // effect that in turn needs the same Handler. `connect_vold` drives a source attached before
    // vold; a late source is driven after its response.
    Ok(())
}

/// Attaches the exact external reset effects exactly once.  Attachment itself is neither a
/// StorageSessionController reset nor a storaged success.  The dispatcher acknowledges ownership
/// before it drives a live generation so an Integration caller on its existing `android.bg`
/// cannot synchronously wait on itself through the StorageManager Handler.
fn attach_vold_reset_effects_source(
    state: &Arc<VoldState>,
    source: Arc<dyn StorageManagerVoldResetEffectsSource>,
) -> Result<(), StorageManagerMutationError> {
    let mut state = lock_state(state);
    if state.stopped {
        return Err(StorageManagerMutationError::HandlerExited);
    }
    if state.vold_reset_effects_source.is_some() {
        return Err(StorageManagerMutationError::ResetEffects(
            "Storage reset effects source is already attached".to_owned(),
        ));
    }
    state.vold_reset_effects_source = Some(source);
    Ok(())
}

fn drive_reset_after_source_attachment(state: &Arc<VoldState>)
    -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    match replay_vold_reset_if_needed(state) {
        Ok(VoldResetReplayState::WaitingForBootOrDaemon)
        | Ok(VoldResetReplayState::WaitingForUserFactsSource)
        | Ok(VoldResetReplayState::WaitingForResetEffectsSource)
        | Ok(VoldResetReplayState::ReportedFailure) => {}
        Ok(VoldResetReplayState::Complete) => {
            let complete_fuse_replay_exists = {
                let state = lock_state(state);
                !state.stopped && state.fuse_mounted_users.is_some()
            };
            if complete_fuse_replay_exists {
                let _ = publish_replay(state);
            }
        }
        Err(error) => return Err(error.into_callback_failure()),
    }
    Ok(())
}

/// Attaches PackageManagerInternal's unique legacy-OBB source without treating attachment as a
/// completed migration.  A late attachment may drive only a same-generation, post-reset mounted
/// VolumeInfo already reduced by this Handler; pre-reset callbacks were cleared before
/// `IVold.reset()` and can never be reused.
fn attach_package_legacy_obb_migration_source(
    state: &Arc<VoldState>,
    source: PackageLegacyObbMigrationSource,
) -> Result<(), StorageManagerMutationError> {
    {
        let state = lock_state(state);
        if state.stopped {
            return Err(StorageManagerMutationError::HandlerExited);
        }
        if state.package_legacy_obb_migration_source.is_some() {
            return Err(StorageManagerMutationError::PackageFacts(
                "Package legacy OBB migration source is already attached".to_owned(),
            ));
        }
    }

    {
        let mut state = lock_state(state);
        if state.stopped {
            return Err(StorageManagerMutationError::HandlerExited);
        }
        if state.package_legacy_obb_migration_source.is_some() {
            return Err(StorageManagerMutationError::PackageFacts(
                "Package legacy OBB migration source was concurrently attached".to_owned(),
            ));
        }
        state.package_legacy_obb_migration_source = Some(source);
    }

    // Attachment is one-time ownership, not a Package success receipt. The dispatcher sends the
    // attachment response before it drives a late mounted volume, so an Integration call made
    // from PackageHandler cannot synchronously wait on itself through Storage.
    Ok(())
}

fn drive_pending_mounted_emulated_volumes(state: &Arc<VoldState>) {
    let mounted_volumes = {
        let state = lock_state(state);
        let Some(connection_generation) = state.active_generation else {
            return;
        };
        if state.reset_replayed_generation != Some(connection_generation)
            || !state
                .legacy_obb_migration_facts
                .vold_app_data_isolation_enabled
        {
            return;
        }
        state
            .volumes
            .iter_ordered()
            .filter_map(|(volume_id, volume)| {
                if volume.is_emulated()
                    && volume.volume_state == Some(VOLUME_STATE_MOUNTED)
                    && !volume.fuse_mounted_after_migration
                {
                    volume
                        .mount_user_id
                        .map(|mount_user_id| MountedEmulatedVolume {
                            connection_generation,
                            volume_id: volume_id.clone(),
                            volume: state.volumes.by_id[volume_id].clone(),
                            mount_user_id,
                        })
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
    };
    for mounted_volume in mounted_volumes {
        // The Package source failure is deliberately not converted into a Storage completion or
        // a reconnect: its API-34 contract permits retry only after another real mounted event.
        let _ = complete_mounted_emulated_volume(state, &mounted_volume);
    }
}

fn ensure_current_mounted_emulated_volume(
    state: &VoldProducerState,
    mounted_volume: &MountedEmulatedVolume,
) -> Result<(), StorageManagerMutationError> {
    ensure_current_connection(state, mounted_volume.connection_generation)?;
    if state.reset_replayed_generation != Some(mounted_volume.connection_generation) {
        return Err(StorageManagerMutationError::Storage(
            ProcessStorageError::DependencyNotReady("vold reset replay"),
        ));
    }
    let same_volume =
        state.volumes.by_id.get(&mounted_volume.volume_id) == Some(&mounted_volume.volume);
    let is_current = same_volume
        && state
            .volumes
            .get(&mounted_volume.volume_id)
            .map(|volume| {
                volume.is_emulated()
                    && volume.volume_state == Some(VOLUME_STATE_MOUNTED)
                    && volume.mount_user_id == Some(mounted_volume.mount_user_id)
            })
            .unwrap_or(false);
    if !is_current {
        return Err(StorageManagerMutationError::Storage(
            ProcessStorageError::DependencyNotReady("current mounted emulated VolumeInfo"),
        ));
    }
    Ok(())
}

fn mark_emulated_fuse_mounted_if_current(
    state: &Arc<VoldState>,
    mounted_volume: &MountedEmulatedVolume,
    completion: Option<PackageLegacyObbMigrationCompletion>,
) -> Result<(), StorageManagerMutationError> {
    let mut state = lock_state(state);
    // This is the mandatory Storage-side revalidation immediately after Package validates its
    // completion. It checks both the IVold generation and the exact reduced VolumeInfo fields.
    ensure_current_mounted_emulated_volume(&state, mounted_volume)?;
    if let Some(completion) = completion {
        if completion.storage_vold_connection_generation() != mounted_volume.connection_generation
            || completion.package_migration_generation() == 0
        {
            return Err(StorageManagerMutationError::PackageFacts(
                "Package legacy OBB completion does not match the mounted vold generation"
                    .to_owned(),
            ));
        }
        state.package_legacy_obb_migration_completion = Some(completion);
    }
    let mut volume = state
        .volumes
        .get_mut(&mounted_volume.volume_id)
        .expect("current emulated VolumeInfo was checked before marking FUSE");
    volume.fuse_mounted_after_migration = true;
    Ok(())
}

fn clear_package_legacy_obb_completion_if_current(
    state: &Arc<VoldState>,
    connection_generation: u64,
    completion: &PackageLegacyObbMigrationCompletion,
) {
    let mut state = lock_state(state);
    if state.active_generation == Some(connection_generation)
        && state.package_legacy_obb_migration_completion.as_ref() == Some(completion)
    {
        // A later real mounted transition may call Package again. Keeping a known-stale receipt
        // would otherwise turn the one permitted retry edge into a permanent local dead end.
        state.package_legacy_obb_migration_completion = None;
    }
}

fn complete_mounted_emulated_volume(
    state: &Arc<VoldState>,
    mounted_volume: &MountedEmulatedVolume,
) -> Result<(), StorageManagerMutationError> {
    let (facts, source, existing_completion, session_sink) = {
        let state = lock_state(state);
        ensure_current_mounted_emulated_volume(&state, mounted_volume)?;
        let volume = state
            .volumes
            .get(&mounted_volume.volume_id)
            .expect("current emulated VolumeInfo was checked above");
        if volume.fuse_mounted_after_migration {
            return Ok(());
        }
        (
            state.legacy_obb_migration_facts,
            state.package_legacy_obb_migration_source.clone(),
            state.package_legacy_obb_migration_completion.clone(),
            state.session_sink.clone(),
        )
    };

    if session_sink.as_ref().map_or(false, |sink|
        sink.report_deferred_fuse_completion(mounted_volume.mount_user_id)) {
        // Keep the actual daemon VolumeInfo but do not infer FUSE/legacy-OBB completion from it.
        // Existing completion consumers continue to see the unchanged false/missing proof.
        return Ok(());
    }

    if !facts.vold_app_data_isolation_enabled {
        // API-34 leaves mFuseMountedUser unchanged when vold app-data isolation is disabled.
        return Ok(());
    }
    let mount_user_id = u32::try_from(mounted_volume.mount_user_id).map_err(|_| {
        StorageManagerMutationError::Storage(ProcessStorageError::InvalidInput(
            "mounted emulated VolumeInfo has a negative mount user ID".to_owned(),
        ))
    })?;
    let migration_required = mount_user_id == 0 && facts.device_initial_sdk_int < 29;
    if !migration_required {
        return mark_emulated_fuse_mounted_if_current(state, mounted_volume, None);
    }

    let source = source.ok_or_else(|| {
        StorageManagerMutationError::PackageFacts(
            "Package legacy OBB migration source attachment is required".to_owned(),
        )
    })?;
    let completion = match existing_completion {
        Some(completion) => completion,
        None => {
            let request = PackageLegacyObbMigrationRequest::from_mounted_emulated_volume(
                mounted_volume.connection_generation,
                mount_user_id,
                facts.device_initial_sdk_int,
                facts.vold_app_data_isolation_enabled,
            )
            .map_err(StorageManagerMutationError::PackageFacts)?;
            // Package posts to its existing PackageHandler and waits with no Storage state lock
            // held. Binder callbacks remain decode-and-post work and cannot mutate this state.
            source
                .migrate_legacy_obb_data(request)
                .map_err(StorageManagerMutationError::PackageFacts)?
        }
    };
    if completion.storage_vold_connection_generation() != mounted_volume.connection_generation
        || completion.package_migration_generation() == 0
    {
        return Err(StorageManagerMutationError::PackageFacts(
            "Package legacy OBB completion does not match the mounted vold generation".to_owned(),
        ));
    }
    // Package's proof must be current immediately before Storage marks FUSE or exposes it to the
    // final complete-replay sink. Storage independently revalidates its generation below.
    let completion_is_current = match source.completion_is_current(&completion) {
        Ok(completion_is_current) => completion_is_current,
        Err(error) => {
            clear_package_legacy_obb_completion_if_current(
                state,
                mounted_volume.connection_generation,
                &completion,
            );
            return Err(StorageManagerMutationError::PackageFacts(error));
        }
    };
    if !completion_is_current {
        clear_package_legacy_obb_completion_if_current(
            state,
            mounted_volume.connection_generation,
            &completion,
        );
        return Err(StorageManagerMutationError::PackageFacts(
            "Package legacy OBB migration completion is no longer current".to_owned(),
        ));
    }
    mark_emulated_fuse_mounted_if_current(state, mounted_volume, Some(completion))
}

fn record_system_user_unlocked(
    state: &Arc<VoldState>,
    user_id: u32,
) -> Result<(), StorageManagerMutationError> {
    if i32::try_from(user_id).is_err() {
        return Err(StorageManagerMutationError::Storage(
            ProcessStorageError::InvalidInput(
                "StorageManager mSystemUnlockedUsers user ID exceeds IVold's signed range"
                    .to_owned(),
            ),
        ));
    }
    let mut state = lock_state(state);
    if state.stopped {
        return Err(StorageManagerMutationError::HandlerExited);
    }
    // completeUnlockUser first calls onKeyguardStateChanged(false), even for a duplicate user.
    // The false branch short-circuits KeyguardManager.isDeviceSecure in AOSP.
    if state.secure_keyguard_showing {
        state.secure_keyguard_showing = false;
        let _ = state
            .commands
            .as_ref()
            .expect("Storage Handler absent")
            .send(
                StorageVoldCommand::SecureKeyguardStateChanged(false),
                MessageOptions::default(),
            );
    }
    if !state.system_unlocked_users.contains(&user_id) {
        // API 34's completeUnlockUser appends rather than sorts this array.
        state.system_unlocked_users.push(user_id);
    }
    Ok(())
}

fn record_system_user_cleanup(
    state: &Arc<VoldState>,
    user_id: u32,
) -> Result<(), StorageManagerMutationError> {
    if i32::try_from(user_id).is_err() {
        return Err(StorageManagerMutationError::Storage(
            ProcessStorageError::InvalidInput(
                "StorageManager mSystemUnlockedUsers user ID exceeds IVold's signed range"
                    .to_owned(),
            ),
        ));
    }
    let mut state = lock_state(state);
    if state.stopped {
        return Err(StorageManagerMutationError::HandlerExited);
    }
    // The Java array is unique, but retain is deliberately robust if an invalid old host somehow
    // supplied duplicates; it cannot leave one stale onUserStarted candidate behind.
    state
        .system_unlocked_users
        .retain(|known| *known != user_id);
    Ok(())
}

fn begin_storage_session_reset_attempt(
    state: &Arc<VoldState>,
    vold_connection_generation: u64,
) -> Result<(u64, StorageSessionControllerResetHandlerCancellation), StorageManagerMutationError> {
    let mut state_guard = lock_state(state);
    ensure_current_connection(&state_guard, vold_connection_generation)?;
    if state_guard.pending_storage_session_reset.is_some() {
        return Err(StorageManagerMutationError::ResetEffects(
            "StorageSessionController reset is already pending for the current vold connection"
                .to_owned(),
        ));
    }
    let reset_attempt_generation = state_guard
        .next_reset_effect_attempt_generation
        .checked_add(1)
        .ok_or_else(|| {
            StorageManagerMutationError::ResetEffects(
                "StorageSessionController reset attempt generation exhausted".to_owned(),
            )
        })?;
    state_guard.next_reset_effect_attempt_generation = reset_attempt_generation;
    state_guard.pending_storage_session_reset = Some(PendingStorageSessionReset {
        vold_connection_generation,
        reset_attempt_generation,
        handler_cancellation_observed: false,
    });
    let commands = state_guard.commands.clone().ok_or_else(|| {
        StorageManagerMutationError::Bridge("vold command Handler missing".to_owned())
    })?;
    Ok((
        reset_attempt_generation,
        StorageSessionControllerResetHandlerCancellation {
            state: Arc::downgrade(state),
            commands,
            vold_connection_generation,
            reset_attempt_generation,
        },
    ))
}

fn clear_pending_storage_session_reset_attempt(
    state: &Arc<VoldState>,
    vold_connection_generation: u64,
    reset_attempt_generation: u64,
) {
    let mut state = lock_state(state);
    if matches!(
        state.pending_storage_session_reset,
        Some(PendingStorageSessionReset {
            vold_connection_generation: pending_connection_generation,
            reset_attempt_generation: pending_attempt_generation,
            ..
        }) if pending_connection_generation == vold_connection_generation
            && pending_attempt_generation == reset_attempt_generation
    ) {
        state.pending_storage_session_reset = None;
    }
}

fn record_storage_session_reset_handler_cancellation(
    state: &Arc<VoldState>,
    vold_connection_generation: u64,
    reset_attempt_generation: u64,
) -> Result<StorageSessionControllerResetHandlerCancellationReceipt, StorageManagerMutationError> {
    let commands = {
        let mut state = lock_state(state);
        ensure_current_connection(&state, vold_connection_generation)?;
        let pending = state
            .pending_storage_session_reset
            .as_mut()
            .ok_or_else(|| {
                StorageManagerMutationError::ResetEffects(
                    "StorageSessionController reset handler callback has no active reset attempt"
                        .to_owned(),
                )
            })?;
        if pending.vold_connection_generation != vold_connection_generation
            || pending.reset_attempt_generation != reset_attempt_generation
        {
            return Err(StorageManagerMutationError::ResetEffects(
                "StorageSessionController reset handler callback belongs to a stale reset attempt"
                    .to_owned(),
            ));
        }
        if pending.handler_cancellation_observed {
            return Err(StorageManagerMutationError::ResetEffects(
                "StorageSessionController reset handler callback ran more than once".to_owned(),
            ));
        }
        pending.handler_cancellation_observed = true;
        state.commands.clone().ok_or_else(|| {
            StorageManagerMutationError::Bridge("vold command Handler missing".to_owned())
        })?
    };
    if let Err(error) = commands.handler().remove_callbacks_and_messages(None) {
        let mut state = lock_state(state);
        if let Some(pending) = state.pending_storage_session_reset.as_mut() {
            if pending.vold_connection_generation == vold_connection_generation
                && pending.reset_attempt_generation == reset_attempt_generation
            {
                pending.handler_cancellation_observed = false;
            }
        }
        return Err(StorageManagerMutationError::Handler(error.to_string()));
    }
    Ok(StorageSessionControllerResetHandlerCancellationReceipt {
        vold_connection_generation,
        reset_attempt_generation,
    })
}

fn validate_storage_session_reset_receipt(
    receipt: &StorageSessionControllerResetReceipt,
    vold_connection_generation: u64,
) -> Result<(), StorageManagerMutationError> {
    if receipt.vold_connection_generation != vold_connection_generation
        || receipt.effects_generation == 0
    {
        return Err(StorageManagerMutationError::ResetEffects(
            "StorageSessionController reset receipt does not match the current vold generation"
                .to_owned(),
        ));
    }
    Ok(())
}

fn finish_storage_session_reset_attempt(
    state: &Arc<VoldState>,
    vold_connection_generation: u64,
    reset_attempt_generation: u64,
    receipt: &StorageSessionControllerResetReceipt,
) -> Result<(), StorageManagerMutationError> {
    let mut state = lock_state(state);
    ensure_current_connection(&state, vold_connection_generation)?;
    let pending = state.pending_storage_session_reset.ok_or_else(|| {
        StorageManagerMutationError::ResetEffects(
            "StorageSessionController reset receipt has no active reset attempt".to_owned(),
        )
    })?;
    if pending.vold_connection_generation != vold_connection_generation
        || pending.reset_attempt_generation != reset_attempt_generation
    {
        return Err(StorageManagerMutationError::ResetEffects(
            "StorageSessionController reset receipt belongs to a stale reset attempt".to_owned(),
        ));
    }
    match (
        &receipt.handler_cancellation,
        pending.handler_cancellation_observed,
    ) {
        (None, false) => {}
        (Some(cancellation), true)
            if cancellation.vold_connection_generation == vold_connection_generation
                && cancellation.reset_attempt_generation == reset_attempt_generation => {}
        _ => {
            return Err(StorageManagerMutationError::ResetEffects(
                "StorageSessionController reset receipt disagrees with the reset Handler callback"
                    .to_owned(),
            ));
        }
    }
    state.pending_storage_session_reset = None;
    Ok(())
}

fn ensure_storage_session_reset_receipt_current(
    source: &Arc<dyn StorageManagerVoldResetEffectsSource>,
    receipt: &StorageSessionControllerResetReceipt,
) -> Result<(), StorageManagerMutationError> {
    match source.storage_session_reset_receipt_is_current(receipt) {
        Ok(true) => Ok(()),
        Ok(false) => Err(StorageManagerMutationError::ResetEffects(
            "StorageSessionController reset receipt is no longer current".to_owned(),
        )),
        Err(error) => Err(StorageManagerMutationError::ResetEffects(error)),
    }
}

fn validate_storaged_user_started_receipt(
    receipt: &StoragedUserStartedReceipt,
    request: StoragedUserStartedRequest,
) -> Result<(), StorageManagerMutationError> {
    if receipt.vold_connection_generation != request.vold_connection_generation
        || receipt.storage_session_reset_effects_generation
            != request.storage_session_reset_effects_generation
        || receipt.user_id != request.user_id
        || receipt.storaged_effects_generation == 0
    {
        return Err(StorageManagerMutationError::ResetEffects(
            "storaged onUserStarted receipt does not match the current reset operation".to_owned(),
        ));
    }
    Ok(())
}

fn ensure_storaged_user_started_receipt_current(
    source: &Arc<dyn StorageManagerVoldResetEffectsSource>,
    receipt: &StoragedUserStartedReceipt,
) -> Result<(), StorageManagerMutationError> {
    match source.storaged_user_started_receipt_is_current(receipt) {
        Ok(true) => Ok(()),
        Ok(false) => Err(StorageManagerMutationError::ResetEffects(
            "storaged onUserStarted receipt is no longer current".to_owned(),
        )),
        Err(error) => Err(StorageManagerMutationError::ResetEffects(error)),
    }
}

/// Original H_BOOT_COMPLETED, H_DAEMON_CONNECTED and H_RESET are separate reset requests.
/// A previous successful or caught-failed reset is not permission to ignore a later request
/// on the same Binder. Only source attachment uses the conditional replay below.
fn reset_vold_if_booted_and_connected(
    state: &Arc<VoldState>,
) -> Result<VoldResetReplayState, StorageManagerMutationError> {
    {
        let mut state = lock_state(state);
        if state.stopped || !state.boot_completed || !state.daemon_connected {
            return Ok(VoldResetReplayState::WaitingForBootOrDaemon);
        }
        state.reset_replayed_generation = None;
        state.reset_failed_generation = None;
    }
    replay_vold_reset_if_needed(state)
}

fn replay_vold_reset_if_needed(
    state: &Arc<VoldState>,
) -> Result<VoldResetReplayState, StorageManagerMutationError> {
    let (connection_generation, user_source, effects_source, bridge) = {
        let state = lock_state(state);
        if !state.boot_completed || !state.daemon_connected {
            return Ok(VoldResetReplayState::WaitingForBootOrDaemon);
        }
        let connection_generation =
            state
                .active_generation
                .ok_or(StorageManagerMutationError::Storage(
                    ProcessStorageError::DependencyNotReady("vold connection"),
                ))?;
        if state.reset_replayed_generation == Some(connection_generation) {
            return Ok(VoldResetReplayState::Complete);
        }
        if state.reset_failed_generation == Some(connection_generation) {
            return Ok(VoldResetReplayState::ReportedFailure);
        }
        let Some(user_source) = state.user_reset_facts_source.clone() else {
            return Ok(VoldResetReplayState::WaitingForUserFactsSource);
        };
        let Some(effects_source) = state.vold_reset_effects_source.clone() else {
            return Ok(VoldResetReplayState::WaitingForResetEffectsSource);
        };
        let bridge = state.bridge.clone().ok_or_else(|| {
            StorageManagerMutationError::Bridge("vold observer bridge is unavailable".to_owned())
        })?;
        (connection_generation, user_source, effects_source, bridge)
    };

    let users = native_user_manager_internal_client::UserManagerInternal::get().ok_or_else(||
        StorageManagerMutationError::Original(
            native_framework::native_throwable_sdk::null_pointer_failure()))?;
    // This is exactly the UserManager.getUsers() roster captured before reset. It is intentionally
    // not derived from known-user state, vold's local unlocked users, or a default user 0.
    let snapshot = user_source
        .snapshot()
        .map_err(StorageManagerMutationError::UserFacts)?;
    validate_user_reset_snapshot(&snapshot)?;

    // API-34 resets external-storage sessions before it clears StorageManager's VolumeInfo map or
    // sends IVold.reset.  The source holds the real StorageSessionController + exact IVold lease;
    // its only callback into Storage is the generation-bound mHandler cancellation handle.
    ensure_current_connection(&lock_state(state), connection_generation)?;
    let (reset_attempt_generation, handler_cancellation) =
        begin_storage_session_reset_attempt(state, connection_generation)?;
    let reset_receipt = match effects_source.storage_session_controller_on_reset(
        StorageSessionControllerResetRequest {
            vold_connection_generation: connection_generation,
        },
        handler_cancellation,
    ) {
        Ok(receipt) => receipt,
        Err(error) => {
            clear_pending_storage_session_reset_attempt(
                state,
                connection_generation,
                reset_attempt_generation,
            );
            return Err(StorageManagerMutationError::Original(error));
        }
    };
    let reset_receipt_result = (|| {
        validate_storage_session_reset_receipt(&reset_receipt, connection_generation)?;
        ensure_storage_session_reset_receipt_current(&effects_source, &reset_receipt)?;
        finish_storage_session_reset_attempt(
            state,
            connection_generation,
            reset_attempt_generation,
            &reset_receipt,
        )
    })();
    if let Err(error) = reset_receipt_result {
        clear_pending_storage_session_reset_attempt(
            state,
            connection_generation,
            reset_attempt_generation,
        );
        return Err(error);
    }

    let mut system_unlocked_users = prepare_for_vold_reset(state, connection_generation)?;

    // StorageManagerService's catch starts here, not around UserManager.getUsers(), external
    // session reset or the locked map clear. A caught failure reports through shared Slog /
    // RuntimeInit and returns; it never proactively disconnects a healthy vold Binder.
    let reset_result: Result<VoldResetReplayState, StorageManagerMutationError> = (|| {
    // getUsers returned copied UserInfo records. Keep that roster even if User lifecycle or
    // metadata changes later, as Java does; a global snapshot epoch is not a reset precondition.
    // Binder/controller/storaged receipts still protect their actual resource operations.
    ensure_storage_session_reset_receipt_current(&effects_source, &reset_receipt)?;
    ensure_current_connection(&lock_state(state), connection_generation)?;
    bridge
        .reset(connection_generation)
        .map_err(|error| error.mutation_error())?;

    for user in &snapshot.users {
        ensure_storage_session_reset_receipt_current(&effects_source, &reset_receipt)?;
        ensure_current_connection(&lock_state(state), connection_generation)?;
        bridge
            .on_user_added(connection_generation, *user)
            .map_err(|error| error.mutation_error())?;
    }

    // This is deliberately neither `getUnlockedUsers()` nor a User lifecycle inference. It is the
    // Storage-owned mSystemUnlockedUsers copy taken before reset, in ArrayUtils.appendInt order.
    for user_id in system_unlocked_users.iter().copied() {
        ensure_storage_session_reset_receipt_current(&effects_source, &reset_receipt)?;
        ensure_current_connection(&lock_state(state), connection_generation)?;
        bridge
            .on_user_started(connection_generation, user_id, &mut 0)
            .map_err(|error| error.mutation_error())?;

        // API-34 executes this immediately after the same user's IVold transaction, not as a
        // second user registry replay or an asynchronous readiness inference.
        ensure_storage_session_reset_receipt_current(&effects_source, &reset_receipt)?;
        ensure_current_connection(&lock_state(state), connection_generation)?;
        let storaged_request = StoragedUserStartedRequest {
            vold_connection_generation: connection_generation,
            storage_session_reset_effects_generation: reset_receipt.effects_generation,
            user_id,
        };
        let storaged_receipt = effects_source
            .storaged_on_user_started(storaged_request)
            .map_err(StorageManagerMutationError::ResetEffects)?;
        validate_storaged_user_started_receipt(&storaged_receipt, storaged_request)?;
        ensure_storaged_user_started_receipt_current(&effects_source, &storaged_receipt)?;
        ensure_storage_session_reset_receipt_current(&effects_source, &reset_receipt)?;
        ensure_current_connection(&lock_state(state), connection_generation)?;
    }

    ensure_storage_session_reset_receipt_current(&effects_source, &reset_receipt)?;
    // restoreSystemUnlockedUsers sorts only the local copy, after replaying its original
    // insertion order above. Invalidation precedes even an empty roster.
    system_unlocked_users.sort_unstable();
    invalidate_user_unlocked_cache().map_err(StorageManagerMutationError::UserFacts)?;
    for user in &snapshot.users {
        // These are two distinct live User-owner queries, in original order. A user may
        // stop between them; the latter then performs its original Storage-key fallback.
        if !users.is_user_running(user.user_id as i32)
            .map_err(StorageManagerMutationError::Original)? {
            continue;
        }
        if system_unlocked_users.binary_search(&user.user_id).is_ok() {
            continue;
        }
        if !users.is_user_unlocking_or_unlocked(user.user_id as i32)
            .map_err(StorageManagerMutationError::Original)? {
            continue;
        }
        native_framework::native_log_output::warning(
            native_framework::native_log_output::SYSTEM, "StorageManagerService",
            &format!("UNLOCK_USER lost from vold reset, will retry, user:{}", user.user_id));
        ensure_storage_session_reset_receipt_current(&effects_source, &reset_receipt)?;
        ensure_current_connection(&lock_state(state), connection_generation)?;
        bridge.on_user_started(connection_generation, user.user_id, &mut 0)
            .map_err(|error| error.mutation_error())?;
        ensure_storage_session_reset_receipt_current(&effects_source, &reset_receipt)?;
        ensure_current_connection(&lock_state(state), connection_generation)?;
        let request = StoragedUserStartedRequest {
            vold_connection_generation: connection_generation,
            storage_session_reset_effects_generation: reset_receipt.effects_generation,
            user_id: user.user_id,
        };
        let receipt = effects_source.storaged_on_user_started(request)
            .map_err(StorageManagerMutationError::ResetEffects)?;
        validate_storaged_user_started_receipt(&receipt, request)?;
        ensure_storaged_user_started_receipt_current(&effects_source, &receipt)?;
        ensure_storage_session_reset_receipt_current(&effects_source, &reset_receipt)?;
        ensure_current_connection(&lock_state(state), connection_generation)?;
        let commands = lock_state(state).commands.clone().ok_or_else(||
            StorageManagerMutationError::Handler("Storage Handler is unavailable".to_owned()))?;
        // Queue the same H14 body used by onUnlockUser. Do not directly append
        // mSystemUnlockedUsers or claim that broadcasts/callbacks have already completed.
        match user_unlocking::post_complete_unlock_user(state, &commands, user.user_id) {
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => (),
            Err(error) => return Err(StorageManagerMutationError::Handler(error.to_string())),
        }
    }
    let state_guard = lock_state(state);
    ensure_current_connection(&state_guard, connection_generation)?;
    let showing = state_guard.secure_keyguard_showing;
    drop(state_guard);
    bridge
        .secure_keyguard_state_changed(connection_generation, showing)
        .map_err(|error| error.mutation_error())?;
    // No addResetListener consumer exists in this AOSP phone path (frameworks/base,
    // frameworks/opt and packages). The original internal reset-listener loop is empty here.
    let mut state = lock_state(state);
    ensure_current_connection(&state, connection_generation)?;
    state.reset_replayed_generation = Some(connection_generation);
    Ok(VoldResetReplayState::Complete)
    })();
    match reset_result {
        Ok(result) => Ok(result),
        Err(error @ StorageManagerMutationError::Original(_)) => {
            // The live User LocalService keeps the original failure. Its current running
            // producer is infallible; the unlocking producer's Storage-key failure is an
            // opaque User dependency failure, not positive catch(Exception) membership.
            // Never turn it into a WTF/ACK by virtue of its Rust error carrier.
            Err(error)
        }
        Err(error) => {
            {
                let mut current = lock_state(state);
                if current.active_generation == Some(connection_generation) {
                    current.reset_failed_generation = Some(connection_generation);
                }
            }
            native_framework::native_log_wtf::wtf(
                native_framework::native_log_wtf::SYSTEM, "StorageManagerService", &format!("{error}"),
                Some(&std::backtrace::Backtrace::force_capture().to_string()),
            );
            Ok(VoldResetReplayState::ReportedFailure)
        }
    }
}

fn prepare_for_vold_reset(
    state: &Arc<VoldState>,
    connection_generation: u64,
) -> Result<Vec<u32>, StorageManagerMutationError> {
    let internal_volume = VoldVolumeFacts::internal_from_environment()?;
    let (endpoint, system_unlocked_users) = {
        let mut state = lock_state(state);
        ensure_current_connection(&state, connection_generation)?;
        // AOSP captures this AFTER StorageSessionController.onReset, in the SAME mLock
        // section as clearing mDisks/mVolumes, not before the external session teardown.
        let system_unlocked_users = state.system_unlocked_users.clone();
        let invalidate_private_projection = state.roots_ready;
        // This is StorageManagerService's mDisks/mVolumes clear immediately before IVold.reset.
        // Any callback or FUSE completion observed before a late User attachment belonged to the
        // pre-reset daemon state and cannot be reused after reset.
        state.volumes.clear();
        state.disks.clear();
        state
            .volumes
            .insert_created(VOLUME_ID_PRIVATE_INTERNAL.to_owned(), internal_volume);
        state.private_volume_generation = state.private_volume_generation.checked_add(1)
            .ok_or(ProcessStorageError::GenerationExhausted)?;
        state.fuse_mounted_users = None;
        state.package_legacy_obb_migration_completion = None;
        state.roots_ready = false;
        let endpoint = if invalidate_private_projection {
            Some(state.endpoint.clone())
        } else {
            None
        };
        (endpoint, system_unlocked_users)
    };
    if let Some(endpoint) = endpoint {
        endpoint.invalidate_private_volume_projection()?;
    }
    Ok(system_unlocked_users)
}

fn ensure_user_snapshot_current(
    source: &Arc<dyn UserStorageResetFactsSource>,
    snapshot: &UserStorageResetFactsSnapshot,
) -> Result<(), StorageManagerMutationError> {
    match source.is_current(snapshot) {
        Ok(true) => Ok(()),
        Ok(false) => Err(StorageManagerMutationError::UserFacts(
            "User reset facts snapshot became stale".to_owned(),
        )),
        Err(error) => Err(StorageManagerMutationError::UserFacts(error)),
    }
}

fn validate_user_reset_snapshot(
    snapshot: &UserStorageResetFactsSnapshot,
) -> Result<(), StorageManagerMutationError> {
    if snapshot.generation.user_generation == 0 {
        return Err(StorageManagerMutationError::UserFacts(
            "User reset facts snapshot has zero generation".to_owned(),
        ));
    }
    let mut previous_user_id = None;
    for user in &snapshot.users {
        if i32::try_from(user.user_id).is_err() {
            return Err(StorageManagerMutationError::UserFacts(
                "User reset facts contain an Android user ID outside IVold's signed range"
                    .to_owned(),
            ));
        }
        if let Some(previous_user_id) = previous_user_id {
            if previous_user_id >= user.user_id {
                return Err(StorageManagerMutationError::UserFacts(
                    "User reset facts roster is not strictly ascending and unique".to_owned(),
                ));
            }
        }
        if user.is_user_running != user.lifecycle.is_user_running() {
            return Err(StorageManagerMutationError::UserFacts(
                "User reset facts running-state projection is inconsistent".to_owned(),
            ));
        }
        if user.is_clone_profile {
            if user.shares_storage_with_user_id != user.profile_group_id {
                return Err(StorageManagerMutationError::UserFacts(
                    "clone profile reset facts do not preserve profileGroupId for IVold".to_owned(),
                ));
            }
        } else if user.shares_storage_with_user_id != -1 {
            return Err(StorageManagerMutationError::UserFacts(
                "non-clone reset facts do not preserve IVold's -1 storage-sharing argument"
                    .to_owned(),
            ));
        }
        previous_user_id = Some(user.user_id);
    }
    Ok(())
}

fn queue_connect(
    state: &Arc<VoldState>,
    delay_millis: u64,
) -> Result<(), StorageManagerMutationError> {
    let commands = {
        let mut state = lock_state(state);
        if state.stopped || state.active_generation.is_some() || state.connect_scheduled {
            return Ok(());
        }
        state.connect_scheduled = true;
        state.connection_retries.clone()
    };
    if let Err(error) = commands.send_delayed((), delay_millis, MessageOptions::default()) {
        lock_state(state).connect_scheduled = false;
        return Err(StorageManagerMutationError::Handler(error.to_string()));
    }
    Ok(())
}

enum MountPolicyFailure {
    Native(String),
    Original(native_framework::native_handler_runtime::CallbackFailure),
}
impl From<String> for MountPolicyFailure { fn from(value: String) -> Self { Self::Native(value) } }
impl From<&str> for MountPolicyFailure { fn from(value: &str) -> Self { Self::Native(value.to_owned()) } }

fn handle_volume_mount(state: &Arc<VoldState>, generation: u64,
    volume_id: String, volume: VolumeReference) -> Result<(), MountPolicyFailure> {
    let (context, bridge, session_sink, users, commands) = {
        let state = lock_state(state);
        if state.stopped || state.active_generation != Some(generation) {
            return Ok(());
        }
        (state.context.clone(),
            state.bridge.clone().ok_or("Storage IVold lease is unavailable")?,
            state.session_sink.clone().ok_or("StorageSessionController is unavailable")?,
            state.user_reset_facts_source.clone().ok_or("Storage UserManager source is unavailable")?,
            state.commands.clone().ok_or("Storage Handler is unavailable")?)
    };
    let facts = lock_unpoisoned(&volume.0).clone();
    let user_manager = context.user_manager().map_err(|error| error.to_string())?
        .ok_or("Context UserManager is null")?;
    // This Handler is outside any incoming Binder transaction. Binder.getCallingUserHandle()
    // therefore observes the system_server process UID, exactly as the Java H_VOLUME_MOUNT case.
    let calling_user_id =
        (native_framework::native_binder_process::BinderTransactionContext::capture().calling_uid() / 100_000) as i32;
    let usb_restricted = if let Some(disk) = facts.disk.as_ref() {
        lock_unpoisoned(&disk.0).flags & (1 << 3) != 0
            && user_manager.has_user_restriction_for_user(
                "no_usb_file_transfer", calling_user_id).map_err(|error| error.to_string())?
    } else { false };
    let physical_restricted = if matches!(facts.volume_type,
        Some(VOLUME_TYPE_PUBLIC) | Some(VOLUME_TYPE_PRIVATE) | Some(VOLUME_TYPE_STUB)) {
        user_manager.has_user_restriction_for_user("no_physical_media", calling_user_id)
            .map_err(|error| error.to_string())?
    } else { false };
    if usb_restricted || physical_restricted {
        log::info!("Ignoring mount {volume_id} due to user policy");
        return Ok(());
    }
    let mount_flags = facts.mount_flags;
    let mount_user_id = facts.mount_user_id.ok_or("VolumeInfo mount user is unavailable")?;
    if facts.volume_type.map_or(false, |volume_type|
        session_sink.defer_external_volume_mount(mount_user_id, volume_type,
            mount_flags, &volume_id, "H_VOLUME_MOUNT not executed")) {
        // Do not invoke IVold.mount: without the required session/FUSE consumer its positive
        // result would be misleading. Retain the SAME real VolumeInfo and its actual state.
        // Private/internal volumes never match this original ExternalStorageService predicate.
        return Ok(());
    }
    let callback = VolumeMountCallback::new(volume_id.clone(), volume, session_sink, users,
        commands, Arc::downgrade(&bridge), generation);
    // Java's mount(vol) catches every IVold exception, emits WTF and leaves the VolumeInfo
    // object/queued Handler work intact. It does not mark a failed mount as successful.
    if let Err(error) = bridge.mount(generation, &volume_id, mount_flags, mount_user_id, callback) {
        match error {
            MountCallFailure::Native(error) => {
                native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM,
                    "StorageManagerService", &format!("Mounting volume {volume_id}: IVold status {}: {}",
                    error.status, error.message), Some(&std::backtrace::Backtrace::force_capture().to_string()));
            }
            MountCallFailure::Original(original) => {
                if !native_framework::native_throwable_sdk::is_exception(&original) { return Err(MountPolicyFailure::Original(original)); }
                let Some(cause) = native_framework::native_throwable_sdk::retained_cause(&original)
                    else { return Err(MountPolicyFailure::Original(original)); };
                unsafe { native_framework::native_log_wtf::wtf_throwable(
                    native_framework::native_log_wtf::SYSTEM,
                    Some(&"StorageManagerService".to_utf16_vec()), cause, true) }
                    .map_err(MountPolicyFailure::Original)?;
            }
        }
    }
    Ok(())
}

// Called under StorageManagerService.mLock, after the new VolumeInfo has been placed in
// mVolumes. Keep the same object for the queued Handler message and vold callback.
fn on_volume_created_locked(state: &mut VoldProducerState, generation: u64,
    volume_id: &str) -> Result<(), String> {
    let volume = state.volumes.by_id.get(volume_id)
        .cloned().ok_or("new VolumeInfo is absent from mVolumes")?;
    let facts = lock_unpoisoned(&volume.0).clone();
    let mount_user_id = facts.mount_user_id.ok_or("VolumeInfo mount user is unavailable")?;
    let am = ActivityManagerInternal::get()
        .ok_or("ActivityManagerInternal LocalService is unavailable")?;
    if mount_user_id >= 0 && !am.is_user_running(mount_user_id, 0)
        .map_err(|error| error.to_string())? {
        log::debug!("Ignoring volume {volume_id} because user {mount_user_id} is no longer running");
        return Ok(());
    }

    let mut enqueue = false;
    match facts.volume_type {
        Some(VOLUME_TYPE_EMULATED) => {
            let user_id = u32::try_from(mount_user_id)
                .map_err(|_| "createContextAsUser requires a concrete mount user")?;
            let user_context = state.context.create_system_context_as_user(user_id);
            let shared = user_context.user_manager().map_err(|error| error.to_string())?
                .ok_or("Context UserManager is null")?
                .is_media_shared_with_parent().map_err(|error| error.to_string())?;
            if !shared && !state.session_sink.as_ref()
                .ok_or("StorageSessionController is unavailable")?
                .supports_external_storage(user_id)? {
                log::debug!("Ignoring volume {volume_id} because user {mount_user_id} does not support external storage");
                return Ok(());
            }
            let manager = state.context.storage_manager(state.main_executor.clone())?
                .ok_or("Context StorageManager is null")?;
            let private = manager.find_private_for_emulated_in_snapshot(
                volume_id, &state.volumes.reference_snapshot())
                .ok_or("findPrivateForEmulated returned null VolumeInfo")?;
            let primary = state.settings.primary_storage_uuid.as_deref();
            if (primary.is_none() && private.id() == VOLUME_ID_PRIVATE_INTERNAL)
                || private.fs_uuid().as_deref() == primary {
                let mut live = lock_unpoisoned(&volume.0);
                live.mount_flags |= MOUNT_FLAG_PRIMARY | MOUNT_FLAG_VISIBLE_FOR_WRITE;
                enqueue = true;
            }
        }
        Some(VOLUME_TYPE_PUBLIC) => {
            let disk = facts.disk.as_ref().ok_or("VolumeInfo.disk is null")?;
            let disk_flags = lock_unpoisoned(&disk.0).flags;
            let mut live = lock_unpoisoned(&volume.0);
            if state.settings.primary_storage_uuid.as_deref() == Some("primary_physical")
                && disk_flags & (1 << 1) != 0 {
                live.mount_flags |= MOUNT_FLAG_PRIMARY | MOUNT_FLAG_VISIBLE_FOR_WRITE;
            }
            if disk_flags & 1 != 0 {
                live.mount_flags |= MOUNT_FLAG_VISIBLE_FOR_WRITE;
            }
            live.mount_user_id = Some(state.current_user_id);
            enqueue = true;
        }
        Some(VOLUME_TYPE_PRIVATE) => enqueue = true,
        Some(VOLUME_TYPE_STUB) => {
            let disk = facts.disk.as_ref().ok_or("VolumeInfo.disk is null")?;
            let disk_flags = lock_unpoisoned(&disk.0).flags;
            let mut live = lock_unpoisoned(&volume.0);
            live.mount_flags |= if disk_flags & (1 << 6) != 0 {
                MOUNT_FLAG_VISIBLE_FOR_WRITE
            } else { MOUNT_FLAG_VISIBLE_FOR_READ };
            live.mount_user_id = Some(state.current_user_id);
            enqueue = true;
        }
        _ => log::debug!("Skipping automatic mounting of volume {volume_id}"),
    }
    if enqueue {
        state.commands.as_ref().ok_or("Storage Handler is unavailable")?
            .send(StorageVoldCommand::VolumeMount {
                generation, volume_id: volume_id.to_owned(), volume,
            }, MessageOptions { what: H_VOLUME_MOUNT, ..MessageOptions::default() })
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn dispatch_command(state: &Arc<VoldState>, command: StorageVoldCommand)
    -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    match command {
        StorageVoldCommand::SystemReady => {
            // Maintenance scheduling and transcoding require their original Media/Settings
            // owners. Keep the Handler edge real and diagnostic until those owners are composed;
            // never report a fabricated readiness result or run a replacement scheduler.
            log::warn!("StorageManager H_SYSTEM_READY reached owner Handler; maintenance/zram/transcoding consumers remain diagnostic-unimplemented");
        }
        StorageVoldCommand::BootCompleted => {
            reset_vold_if_booted_and_connected(state)
                .map_err(StorageManagerMutationError::into_callback_failure)?;
        }
        StorageVoldCommand::SecureKeyguardStateChanged(showing) => {
            let result = active_vold_operation(state).and_then(|(bridge, generation)| {
                bridge
                    .secure_keyguard_state_changed(generation, showing)
                    .map_err(|error| error.mutation_error())
            });
            if let Err(error) = result {
                log::error!("Storage keyguard update failed: {error}");
            }
        }
        StorageVoldCommand::StoragedConnected => {
            {
                let state = lock_state(state);
                if state.stopped || state.active_generation.is_none() {
                    return Ok(());
                }
            }
            reset_vold_if_booted_and_connected(state)
                .map_err(StorageManagerMutationError::into_callback_failure)?;
        }
        StorageVoldCommand::DisconnectedProjection => {
            let endpoint = lock_state(state).endpoint.clone();
            let _ = endpoint.on_vold_disconnected();
        }
        StorageVoldCommand::VolumeEffects(reduction) => {
            apply_volume_event_effects(state, reduction)
        }
        StorageVoldCommand::VolumeMount { generation, volume_id, volume } => {
            if let Err(error) = handle_volume_mount(state, generation, volume_id, volume) {
                match error {
                    MountPolicyFailure::Original(original) => return Err(original),
                    MountPolicyFailure::Native(error) => {
                        let uncaught = lock_state(state).uncaught_failure;
                        uncaught(&format!("Storage H_VOLUME_MOUNT policy/constructor failed: {error}"));
                    }
                }
            }
        }
        StorageVoldCommand::MountFailureReset => {
            // H_RESET is a business message with no Binder origin. Like Java, use the
            // current mVold at execution, even if a prior connection posted the message.
            reset_vold_if_booted_and_connected(state)
                .map_err(StorageManagerMutationError::into_callback_failure)?;
        }
        StorageVoldCommand::DiskScannedBroadcast(event) => {
            let broadcasts = lock_state(state).broadcasts.clone();
            broadcasts
                .disk_scanned(event)
                .expect("Storage disk scan broadcast failed");
        }
        StorageVoldCommand::DaemonConnected { generation } => {
            if is_current_generation(state, generation) {
                reset_vold_if_booted_and_connected(state)
                    .map_err(StorageManagerMutationError::into_callback_failure)?;
            }
        }
        StorageVoldCommand::Native(event) => handle_native_event(state, event),
        StorageVoldCommand::KnownUsersChanged => {
            let should_publish = {
                let state = lock_state(state);
                !state.stopped
                    && state.active_generation.is_some()
                    && state.fuse_mounted_users.is_some()
            };
            if should_publish {
                let _ = publish_replay(state);
            }
        }
        StorageVoldCommand::AttachUserResetFactsSource { source, response } => {
            let result = attach_user_reset_facts_source(state, source);
            let attached = result.is_ok();
            let _ = response.send(result);
            if attached {
                drive_reset_after_source_attachment(state)?;
            }
        }
        StorageVoldCommand::AttachVoldResetEffectsSource { source, response } => {
            let result = attach_vold_reset_effects_source(state, source);
            let attached = result.is_ok();
            // Do not enter Integration's session/storaged Binder source until its caller has
            // observed the one-time attachment result. This is the same Handler-deadlock boundary
            // as the Package legacy-OBB source, but it does not treat attachment as an effect.
            let _ = response.send(result);
            if attached {
                drive_reset_after_source_attachment(state)?;
            }
        }
        StorageVoldCommand::StorageSessionControllerInvalidated { controller } => {
            if let Some(connection_generation) = controller.invalidate_controller_on_handler() {
                if is_current_generation(state, connection_generation) {
                    fail_closed(state, true, true);
                }
            }
        }
        StorageVoldCommand::AttachPackageLegacyObbMigrationSource { source, response } => {
            let result = attach_package_legacy_obb_migration_source(state, source);
            let attached = result.is_ok();
            let _ = response.send(result);
            if attached {
                // The response has released a possible PackageHandler caller before Storage
                // invokes Package's synchronous migration endpoint. No Storage state lock is
                // held by `drive_pending_mounted_emulated_volumes` across that call.
                drive_pending_mounted_emulated_volumes(state);
            }
        }
        StorageVoldCommand::RecordSystemUserUnlocked { user_id, response } => {
            let result = record_system_user_unlocked(state, user_id);
            let _ = response.send(result);
        }
        StorageVoldCommand::RecordSystemUserCleanup { user_id, response } => {
            let result = record_system_user_cleanup(state, user_id);
            let _ = response.send(result);
        }
        StorageVoldCommand::CreateUserKey {
            user_id,
            user_serial,
            ephemeral,
            response,
        } => {
            let result = create_user_key(state, user_id, user_serial, ephemeral);
            let _ = response.send(result);
        }
        StorageVoldCommand::DestroyUserKey { user_id, response } => {
            let result = destroy_user_key(state, user_id);
            let _ = response.send(result);
        }
        StorageVoldCommand::CredentialProjectionBatch { user_ids, response } => {
            let result = credential_projection_batch(state, &user_ids);
            let _ = response.send(result);
        }
        StorageVoldCommand::RequireCredentialProjectionBatchCurrent {
            projections,
            response,
        } => {
            let result = require_credential_projection_batch_current(state, &projections);
            let _ = response.send(result);
        }
        StorageVoldCommand::StorageSessionResetHandlerCancelled {
            vold_connection_generation,
            reset_attempt_generation,
            response,
        } => {
            let result = record_storage_session_reset_handler_cancellation(
                state,
                vold_connection_generation,
                reset_attempt_generation,
            );
            let _ = response.send(result);
        }
        StorageVoldCommand::CurrentConnectionGeneration { response } => {
            let result = lock_state(state).active_generation.ok_or(
                StorageManagerMutationError::Storage(ProcessStorageError::DependencyNotReady(
                    "vold connection",
                )),
            );
            let _ = response.send(result);
        }
        StorageVoldCommand::CompleteReplay {
            connection_generation,
            fuse_mounted_users,
            response,
        } => {
            let result = set_complete_replay(state, connection_generation, fuse_mounted_users);
            let _ = response.send(result);
        }
        StorageVoldCommand::EmulatedFuseReplayed {
            connection_generation,
            user_id,
            mounted_after_migration,
            response,
        } => {
            let result = publish_emulated_fuse(
                state,
                connection_generation,
                user_id,
                mounted_after_migration,
            );
            let _ = response.send(result);
        }
    }
    Ok(())
}

fn active_vold_operation(
    state: &Arc<VoldState>,
) -> Result<(Arc<VoldObserverBridge>, u64), StorageManagerMutationError> {
    let state = lock_state(state);
    if state.stopped {
        return Err(StorageManagerMutationError::HandlerExited);
    }
    let generation = state
        .active_generation
        .ok_or(StorageManagerMutationError::Storage(
            ProcessStorageError::DependencyNotReady("vold connection"),
        ))?;
    let bridge = state.bridge.clone().ok_or_else(|| {
        StorageManagerMutationError::Bridge(
            "vold observer bridge is unavailable for user storage operation".to_owned(),
        )
    })?;
    Ok((bridge, generation))
}

fn create_user_key(
    state: &Arc<VoldState>,
    user_id: i32,
    user_serial: i32,
    ephemeral: bool,
) -> Result<(), StorageManagerMutationError> {
    let storage_user_id = u32::try_from(user_id).map_err(|_| {
        StorageManagerMutationError::Storage(ProcessStorageError::InvalidInput(format!(
            "negative Android user ID {user_id} for IVold.createUserKey"
        )))
    })?;
    let (bridge, generation) = active_vold_operation(state)?;
    bridge
        .create_user_key(generation, user_id, user_serial, ephemeral)
        .map_err(|error| error.mutation_error())?;
    let endpoint = {
        let mut state = lock_state(state);
        ensure_current_connection(&state, generation)?;
        if !state.unlocked_users.contains(&storage_user_id) {
            state.unlocked_users.push(storage_user_id);
        }
        // WatchedLockedUsers.append invalidates even if the ID was already present.
        invalidate_user_unlocked_cache().map_err(StorageManagerMutationError::Bridge)?;
        state.endpoint.clone()
    };
    // This dispatch is already on Storage's Handler, so the endpoint mutates synchronously
    // before the raw producer replies. Vold death cannot interleave between IVold success and
    // publication of API-34's mLocalUnlockedUsers equivalent.
    endpoint
        .set_user_key_unlocked(storage_user_id, true)
        .map(|_| ())
}

fn destroy_user_key(
    state: &Arc<VoldState>,
    user_id: i32,
) -> Result<(), StorageManagerDestroyUserKeyError> {
    let storage_user_id = u32::try_from(user_id).map_err(|_| {
        StorageManagerDestroyUserKeyError::Failure(format!(
            "negative Android user ID {user_id} for IVold.destroyUserKey"
        ))
    })?;
    let (bridge, generation) = active_vold_operation(state)
        .map_err(|error| StorageManagerDestroyUserKeyError::Failure(error.to_string()))?;
    match bridge.destroy_user_key(generation, user_id) {
        Ok(()) => {}
        Err(VoldDestroyUserKeyBridgeError::KeyUnavailable(error)) => {
            return Err(StorageManagerDestroyUserKeyError::KeyUnavailable(format!(
                "IVold.destroyUserKey failed ({}): {}",
                error.status, error.message
            )));
        }
        Err(VoldDestroyUserKeyBridgeError::Failure(error)) => {
            return Err(StorageManagerDestroyUserKeyError::Failure(format!(
                "IVold.destroyUserKey failed ({}): {}",
                error.status, error.message
            )));
        }
    }
    let endpoint = {
        let mut state = lock_state(state);
        ensure_current_connection(&state, generation)
            .map_err(|error| StorageManagerDestroyUserKeyError::Failure(error.to_string()))?;
        state.unlocked_users.retain(|user| *user != storage_user_id);
        // WatchedLockedUsers.remove invalidates even if the ID was absent.
        invalidate_user_unlocked_cache().map_err(StorageManagerDestroyUserKeyError::Failure)?;
        state.endpoint.clone()
    };
    endpoint
        .set_user_key_unlocked(storage_user_id, false)
        .map(|_| ())
        .map_err(|error| StorageManagerDestroyUserKeyError::Failure(error.to_string()))
}

fn is_user_key_unlocked(
    state: &Arc<VoldState>,
    user_id: i32,
) -> Result<bool, StorageManagerMutationError> {
    let Ok(storage_user_id) = u32::try_from(user_id) else { return Ok(false); };
    let state = lock_state(state);
    if state.stopped {
        return Err(StorageManagerMutationError::HandlerExited);
    }
    Ok(state.unlocked_users.contains(&storage_user_id))
}

fn validate_credential_user_ids(user_ids: &[i32]) -> Result<(), StorageManagerMutationError> {
    if let Some(user_id) = user_ids.iter().find(|user_id| **user_id < 0) {
        return Err(StorageManagerMutationError::Storage(
            ProcessStorageError::InvalidInput(format!(
                "negative Android user ID {user_id} for Storage credential projection"
            )),
        ));
    }
    Ok(())
}

fn live_credential_facts(
    state: &Arc<VoldState>,
) -> Result<(u64, bool, BTreeSet<u32>), StorageManagerMutationError> {
    let (_, generation) = active_vold_operation(state)?;
    let unlocked_users = lock_state(state)
        .unlocked_users
        .iter()
        .copied()
        .collect();
    let file_encrypted = read_file_encrypted()?;
    require_credential_generation_current(state, generation)?;
    Ok((generation, file_encrypted, unlocked_users))
}

fn require_credential_generation_current(
    state: &Arc<VoldState>,
    expected_generation: u64,
) -> Result<(), StorageManagerMutationError> {
    let (bridge, actual_generation) = active_vold_operation(state)?;
    if expected_generation == 0 || expected_generation != actual_generation {
        return Err(StorageManagerMutationError::Storage(
            ProcessStorageError::StaleGeneration {
                expected: expected_generation,
                actual: actual_generation,
            },
        ));
    }
    ensure_current_connection(&lock_state(state), expected_generation)?;
    // Make the death-linked C++ lease check the final authority operation. The Rust event
    // reduction may legitimately trail the Binder death callback on this same Handler.
    match bridge.is_current_generation(expected_generation) {
        Ok(true) => {}
        Ok(false) => {
            return Err(StorageManagerMutationError::Storage(
                ProcessStorageError::StaleGeneration {
                    expected: expected_generation,
                    actual: 0,
                },
            ));
        }
        Err(error) => return Err(error.mutation_error()),
    }
    Ok(())
}

fn credential_projection_batch(
    state: &Arc<VoldState>,
    user_ids: &[i32],
) -> Result<Vec<StorageManagerCredentialFact>, StorageManagerMutationError> {
    validate_credential_user_ids(user_ids)?;
    let (generation, file_encrypted, unlocked_users) = live_credential_facts(state)?;
    if generation == 0 {
        return Err(StorageManagerMutationError::Bridge(
            "live vold credential projection returned a zero connection generation".to_owned(),
        ));
    }
    let projections = user_ids
        .iter()
        .copied()
        .map(|user_id| StorageManagerCredentialFact {
            user_id,
            file_encrypted,
            user_key_unlocked: unlocked_users.contains(&(user_id as u32)),
            vold_connection_generation: generation,
        })
        .collect();
    require_credential_generation_current(state, generation)?;
    Ok(projections)
}

fn require_credential_projection_batch_current(
    state: &Arc<VoldState>,
    projections: &[StorageManagerCredentialFact],
) -> Result<(), StorageManagerMutationError> {
    if let Some(projection) = projections.iter().find(|projection| projection.user_id < 0) {
        return Err(StorageManagerMutationError::Storage(
            ProcessStorageError::InvalidInput(format!(
                "negative Android user ID {} for Storage credential projection",
                projection.user_id
            )),
        ));
    }
    let expected_generation = projections
        .first()
        .map(|projection| projection.vold_connection_generation);
    if let Some(expected_generation) = expected_generation {
        if expected_generation == 0 {
            return Err(StorageManagerMutationError::Bridge(
                "Storage credential projection has a zero connection generation".to_owned(),
            ));
        }
        if projections
            .iter()
            .any(|projection| projection.vold_connection_generation != expected_generation)
        {
            return Err(StorageManagerMutationError::Bridge(
                "Storage credential projection batch crosses connection generations".to_owned(),
            ));
        }
    }

    let (actual_generation, file_encrypted, unlocked_users) = live_credential_facts(state)?;
    match expected_generation {
        Some(expected_generation) if expected_generation != actual_generation => {
            return Err(StorageManagerMutationError::Storage(
                ProcessStorageError::StaleGeneration {
                    expected: expected_generation,
                    actual: actual_generation,
                },
            ));
        }
        _ => {}
    }
    for projection in projections {
        let actual_user_key_unlocked = unlocked_users.contains(&(projection.user_id as u32));
        if projection.file_encrypted != file_encrypted
            || projection.user_key_unlocked != actual_user_key_unlocked
        {
            return Err(StorageManagerMutationError::Bridge(format!(
                "Storage credential projection for user {} is no longer current",
                projection.user_id
            )));
        }
    }
    require_credential_generation_current(state, actual_generation)?;
    Ok(())
}

/// The original catch(Exception) admits only an operation positively identified by its owner.
/// Native bridge/currentness failures carry diagnostics but are not an Android Exception fact.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StorageUserDataError {
    Exception(StorageManagerMutationError),
    Error(StorageManagerMutationError),
    NativeBoundary(StorageManagerMutationError),
}

impl std::fmt::Display for StorageUserDataError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Exception(error) | Self::Error(error) | Self::NativeBoundary(error) =>
                std::fmt::Display::fmt(error, formatter),
        }
    }
}

fn user_data_bridge_error(status: i32, binder_exception: i32, error: &[c_char])
    -> StorageUserDataError {
    let error = bridge_error(status, error).mutation_error();
    if binder_exception == 1 {
        StorageUserDataError::Exception(error)
    } else if binder_exception == 2 {
        StorageUserDataError::Error(error)
    } else {
        StorageUserDataError::NativeBoundary(error)
    }
}

fn prepare_user_storage(
    state: &Arc<VoldState>,
    volume_uuid: Option<&str>,
    user_id: i32,
    user_serial: i32,
    storage_flags: i32,
) -> Result<(), StorageUserDataError> {
    let result = (|| -> Result<(), StorageUserDataError> {
        let (bridge, generation) = active_vold_operation(state)
            .map_err(StorageUserDataError::NativeBoundary)?;
        bridge.prepare_user_storage(generation, volume_uuid, user_id, user_serial, storage_flags)?;
        if let Some(volume_uuid) = volume_uuid {
            // findVolumeByUuid reads the SAME current VolumeInfo registry after vold returns.
            // Drop the data loan before the existing Installer client may block/reenter.
            let private = {
                let state = lock_state(state);
                let private = state.volumes.iter_ordered().find(|(_, volume)|
                    volume.fs_uuid.as_deref() == Some(volume_uuid))
                    .map_or(false, |(_, volume)| volume.is_private());
                drop(state);
                private
            };
            if user_id == 0 && private {
                crate::native_package_service::app_data::try_mount_data_mirror(volume_uuid)
                    .map_err(|error| match error {
                        crate::native_package_service::app_data::DataMirrorError::InstallerException(error) =>
                            StorageUserDataError::Exception(StorageManagerMutationError::Bridge(error)),
                        crate::native_package_service::app_data::DataMirrorError::Error(error) =>
                            StorageUserDataError::Error(StorageManagerMutationError::Bridge(error)),
                        crate::native_package_service::app_data::DataMirrorError::NativeBoundary(error) =>
                            StorageUserDataError::NativeBoundary(StorageManagerMutationError::Bridge(error)),
                    })?;
            }
        }
        Ok(())
    })();
    match result {
        Ok(()) => Ok(()),
        Err(error @ (StorageUserDataError::NativeBoundary(_) | StorageUserDataError::Error(_))) => Err(error),
        Err(error @ StorageUserDataError::Exception(_)) => {
            let _ = native_framework::native_event_log_client::write_event_array(0x534e4554,
                Some(&[
                    native_framework::native_event_log_client::EventItem::String("224585613"),
                    native_framework::native_event_log_client::EventItem::Int32(-1),
                    native_framework::native_event_log_client::EventItem::String(""),
                ]));
            native_framework::native_log_wtf::wtf(
                native_framework::native_log_output::SYSTEM, "StorageManagerService",
                &error.to_string(), None);
            // Only the original UserManagerInternal per-user legacy flag can ignore this error.
            let users = lock_state(state).user_reset_facts_source.clone()
                .ok_or_else(|| StorageUserDataError::NativeBoundary(StorageManagerMutationError::UserFacts(
                    "StorageManager mUserManagerInternal is null".to_owned())))?;
            if users.should_ignore_prepare_storage_errors(user_id)
                .map_err(|error| StorageUserDataError::NativeBoundary(
                    StorageManagerMutationError::UserFacts(error)))? {
                native_framework::native_log_wtf::wtf(
                    native_framework::native_log_output::SYSTEM, "StorageManagerService",
                    &format!("ignoring error preparing storage for existing user {user_id}; device may be insecure!"),
                    None);
                Ok(())
            } else {
                Err(error)
            }
        }
    }
}

fn destroy_user_storage(
    state: &Arc<VoldState>,
    volume_uuid: Option<&str>,
    user_id: i32,
    storage_flags: i32,
) -> Result<(), StorageUserDataError> {
    let (bridge, generation) = active_vold_operation(state)
        .map_err(StorageUserDataError::NativeBoundary)?;
    let result = bridge.destroy_user_storage(generation, volume_uuid, user_id, storage_flags);
    // Original StorageManagerService.destroyUserStorage catches Exception and reports WTF;
    // it does not rethrow a failed vold destroy into UserDataPreparer's enclosing recovery.
    match result {
        Ok(()) => Ok(()),
        Err(error @ (StorageUserDataError::NativeBoundary(_) | StorageUserDataError::Error(_))) => Err(error),
        Err(StorageUserDataError::Exception(error)) => {
            native_framework::native_log_wtf::wtf(
                native_framework::native_log_output::SYSTEM, "StorageManagerService",
                &error.to_string(), None);
            Ok(())
        }
    }
}

fn connect_storaged(state: &Arc<VoldState>) {
    let bridge = {
        let state = lock_state(state);
        if state.stopped {
            return;
        }
        state.bridge.clone()
    };
    let Some(bridge) = bridge else { return; };
    let result = bridge.connect_storaged();
    let mut state = lock_state(state);
    if state.stopped {
        return;
    }
    match result {
        Ok(_) => {
            state.daemon_connected = true;
            let _ = state
                .commands
                .as_ref()
                .expect("Storage Handler absent")
                .send(
                    StorageVoldCommand::StoragedConnected,
                    MessageOptions::default(),
                );
        }
        Err(error) => {
            log::warn!("storaged not connected; retrying: {}", error.message);
            let _ = state.storaged_retries.send_delayed(
                (),
                VOLD_RECONNECT_DELAY_MILLIS,
                MessageOptions::default(),
            );
        }
    }
}

fn connect_vold(state: &Arc<VoldState>) {
    let bridge = {
        let mut state = lock_state(state);
        state.connect_scheduled = false;
        if state.stopped || state.active_generation.is_some() {
            return;
        }
        state.bridge.clone()
    };
    let Some(bridge) = bridge else {
        return;
    };
    match bridge.connect() {
        Ok(generation) => {
            // restoreLocalUnlockedUsers catches query failure without disconnecting mVold.
            let restored_users = bridge.get_unlocked_users(generation);
            let mut state_guard = lock_state(state);
            if state_guard.stopped || state_guard.active_generation != Some(generation) {
                drop(state_guard);
                bridge.disconnect(generation);
                return;
            }
            match restored_users {
                Ok(replay) => {
                    for user in replay.unlocked_users {
                        if !state_guard.unlocked_users.contains(&user) {
                            state_guard.unlocked_users.push(user);
                        }
                    }
                    // restoreLocalUnlockedUsers calls appendAll under mLock even for an empty
                    // vold roster; an invalidation failure is an uncaught Handler failure.
                    if let Err(error) = invalidate_user_unlocked_cache() {
                        (state_guard.uncaught_failure)(&format!(
                            "StorageManager UserManager cache invalidation failed: {error}"));
                    }
                }
                Err(error) => {
                    log::error!("Failed to get unlocked users from vold: {}", error.message)
                }
            }
            // ConnectionAcquired already installed this lease before setListener. Do not erase
            // callbacks that arrived during setListener/getUnlockedUsers. Only the actual reset
            // boundary clears mDisks/mVolumes.
            state_guard.disconnected_published = false;
            state_guard.daemon_connected = true;
            // onDaemonConnected queues H_DAEMON_CONNECTED; reset belongs to that Handler,
            // not the startup caller or BackgroundThread executing connectVold.
            let _ = state_guard
                .commands
                .as_ref()
                .expect("Storage Handler absent")
                .send(
                    StorageVoldCommand::DaemonConnected { generation },
                    MessageOptions::default(),
                );
        }
        Err((generation, error)) => {
            log::warn!("vold not connected; retrying: {}", error.message);
            // A malformed decoded reply can still own a transport lease. Disconnect only that
            // lease, never a newer connection, and do not hold the owner lock across Binder.
            if let Some(generation) = generation {
                bridge.disconnect(generation);
            }
            let mut state = lock_state(state);
            if state.stopped || state.active_generation != generation {
                return;
            }
            state.active_generation = None;
            state.reset_replayed_generation = None;
            state.pending_storage_session_reset = None;
            state.package_legacy_obb_migration_completion = None;
            state.fuse_mounted_users = None;
            state.roots_ready = false;
            if !state.disconnected_published {
                state.disconnected_published = true;
                let _ = state
                    .commands
                    .as_ref()
                    .expect("Storage Handler absent")
                    .send(
                        StorageVoldCommand::DisconnectedProjection,
                        MessageOptions::default(),
                    );
            }
            // connectVold posts its delayed retry directly from the connecting thread. The
            // Storage Handler may be busy in reset; it must not determine this deadline.
            // Preserve mDisks/mVolumes until the actual reset, as on Binder death.
            if !state.connect_scheduled {
                state.connect_scheduled = state
                    .connection_retries
                    .send_delayed((), VOLD_RECONNECT_DELAY_MILLIS, MessageOptions::default())
                    .is_ok();
            }
        }
    }
}

fn handle_vold_death(state: &Arc<VoldState>, generation: u64) {
    {
        let mut state = lock_state(state);
        if state.stopped || state.active_generation != Some(generation) {
            return;
        }
        state.active_generation = None;
        state.reset_replayed_generation = None;
        state.pending_storage_session_reset = None;
        state.package_legacy_obb_migration_completion = None;
        state.fuse_mounted_users = None;
        state.roots_ready = false;
        // Death does not clear AOSP mDisks/mVolumes: the subsequent real reset owns that.
        // Derived ProcessStorage publication stays on its existing Handler. Enqueue before
        // reconnect can produce H_DAEMON_CONNECTED, without waiting on the Handler from Binder.
        state.disconnected_published = true;
        let _ = state
            .commands
            .as_ref()
            .expect("Storage Handler absent")
            .send(
                StorageVoldCommand::DisconnectedProjection,
                MessageOptions::default(),
            );
    }
    // API-34 DeathRecipient: mVold = null; connectVold(), on this Binder callback thread.
    connect_vold(state);
}

fn handle_native_event(state: &Arc<VoldState>, event: NativeVoldEvent) {
    match event {
        NativeVoldEvent::ConnectionAcquired { generation } => {
            let mut state = lock_state(state);
            if !state.stopped {
                assert!(
                    state.active_generation.is_none(),
                    "vold lease replaced without disconnect"
                );
                state.active_generation = Some(generation);
                // A new transport does not replace the owner's retained local unlocked users,
                // and supplies no FUSE/readiness fact by itself.
            }
        }
        NativeVoldEvent::DiskCreated {
            generation,
            disk_id,
            mut flags,
        } => {
            let mut state = lock_state(state);
            if state.stopped || state.active_generation != Some(generation) {
                return;
            }
            match rustutils::system_properties::read("persist.sys.adoptable")
                .expect("reading adoptable storage property")
                .as_deref()
            {
                Some("force_on") => flags |= 1,
                Some("force_off") => flags &= !1,
                _ => {}
            }
            state.disks.insert(
                disk_id.clone(),
                DiskReference(Arc::new(Mutex::new(
                    native_framework::native_storage_listener_client::StorageDiskInfo {
                        id: disk_id,
                        flags,
                        ..Default::default()
                    },
                ))),
            );
        }
        NativeVoldEvent::DiskMetadataChanged {
            generation,
            disk_id,
            size,
            label,
            sys_path,
        } => {
            let state = lock_state(state);
            if state.stopped || state.active_generation != Some(generation) {
                return;
            }
            if let Some(disk) = state.disks.get(&disk_id) {
                let mut disk = lock_unpoisoned(&disk.0);
                disk.size = size;
                disk.label = Some(label);
                disk.sys_path = Some(sys_path);
            }
        }
        NativeVoldEvent::DiskScanned {
            generation,
            disk_id,
        } => {
            let state = lock_state(state);
            if state.stopped || state.active_generation != Some(generation) {
                return;
            }
            let Some(disk) = state.disks.get(&disk_id) else { return; };
            let volume_count = state
                .volumes
                .values()
                .filter(|volume| {
                    volume.disk.as_ref().map_or(false, |reference| {
                        lock_unpoisoned(&reference.0).id == disk_id
                    })
                })
                .count() as i32;
            let _ = state
                .commands
                .as_ref()
                .expect("Storage command Handler absent")
                .send(
                    StorageVoldCommand::DiskScannedBroadcast(
                        native_framework::native_storage_listener_client::StorageDiskScanned {
                            disk_id,
                            volume_count,
                        },
                    ),
                    MessageOptions::default(),
                );
            // No partition operation has been published on the current native mount surface,
            // so the original mDiskScanLatches branch has no waiter on this boot path.
            let mut disk = lock_unpoisoned(&disk.0);
            disk.volume_count = volume_count;
            state.callbacks.notify_disk(disk.clone(), true);
        }
        NativeVoldEvent::DiskDestroyed {
            generation,
            disk_id,
        } => {
            let mut state = lock_state(state);
            if state.stopped || state.active_generation != Some(generation) {
                return;
            }
            if let Some(disk) = state.disks.remove(&disk_id) {
                // Removing mDisks must not sever VolumeInfo's existing DiskInfo references.
                state
                    .callbacks
                    .notify_disk(lock_unpoisoned(&disk.0).clone(), false);
            }
        }
        NativeVoldEvent::Died { generation } => {
            handle_vold_death(state, generation);
        }
        NativeVoldEvent::StoragedDied { generation } => {
            log::warn!("storaged lease {generation} died; reconnecting");
            connect_storaged(state);
        }
        NativeVoldEvent::ProtocolError { generation } => {
            if is_current_generation(state, generation) {
                fail_closed(state, true, true);
            }
        }
        event => {
            let creation = match &event {
                NativeVoldEvent::VolumeCreated { generation, volume_id, .. } =>
                    Some((*generation, volume_id.clone())),
                _ => None,
            };
            let mut owner = lock_state(state);
            let reduction = reduce_volume_event(&mut owner, event);
            // IVoldListener.onVolumeCreated inserts the object and runs this under the same
            // mLock before any later volume-effect notification can observe it.
            let creation_error = creation.and_then(|(generation, volume_id)| {
                if reduction.connection_generation == Some(generation) {
                    on_volume_created_locked(&mut owner, generation, &volume_id).err()
                } else { None }
            });
            if reduction.affects_private && reduction.changed {
                owner.private_volume_generation = owner.private_volume_generation.checked_add(1)
                    .expect("Storage private-volume generation exhausted");
            }
            if reduction.connection_generation.is_some()
                && ((reduction.affects_private && reduction.changed)
                    || reduction.mounted_emulated_volume.is_some())
            {
                if reduction.affects_private && reduction.changed {
                    owner.roots_ready = false;
                    owner.fuse_mounted_users = None;
                }
                // Preserve update/enqueue order under the owner lock, but never block a vold
                // Binder callback waiting for work on the Storage Handler that may be in reset.
                let _ = owner
                    .commands
                    .as_ref()
                    .expect("Storage Handler absent")
                    .send(
                        StorageVoldCommand::VolumeEffects(reduction),
                        MessageOptions::default(),
                    );
            }
            if let Some(error) = creation_error {
                let uncaught = owner.uncaught_failure;
                drop(owner);
                uncaught(&format!("Storage onVolumeCreatedLocked failed: {error}"));
            }
        }
    }
}

fn apply_volume_event_effects(
    state: &Arc<VoldState>,
    reduction: VolumeEventReduction,
) {
    let endpoint = {
        let state = lock_state(state);
        if state.stopped || state.active_generation != reduction.connection_generation {
            return;
        }
        state.endpoint.clone()
    };
    if reduction.affects_private && reduction.changed {
        let _ = endpoint.invalidate_private_volume_projection();
    }
    if let Some(mounted_volume) = reduction.mounted_emulated_volume {
        let _ = complete_mounted_emulated_volume(state, &mounted_volume);
    }
}

fn is_current_generation(state: &Arc<VoldState>, generation: u64) -> bool {
    generation != 0 && lock_state(state).active_generation == Some(generation)
}

fn reduce_volume_event(
    state: &mut VoldProducerState,
    event: NativeVoldEvent,
) -> VolumeEventReduction {
    let generation = match &event {
        NativeVoldEvent::VolumeCreated { generation, .. }
        | NativeVoldEvent::VolumeStateChanged { generation, .. }
        | NativeVoldEvent::VolumeMetadataChanged { generation, .. }
        | NativeVoldEvent::VolumePathChanged { generation, .. }
        | NativeVoldEvent::VolumeInternalPathChanged { generation, .. }
        | NativeVoldEvent::VolumeDestroyed { generation, .. } => *generation,
        _ => return VolumeEventReduction::default(),
    };
    if state.stopped || state.active_generation != Some(generation) {
        return VolumeEventReduction::default();
    }
    match event {
        NativeVoldEvent::VolumeCreated {
            volume_id,
            volume_type,
            disk_id,
            part_guid,
            mount_user_id,
            ..
        } => {
            let replacement = VoldVolumeFacts {
                disk: state.disks.get(&disk_id).cloned(),
                volume_type: Some(volume_type),
                // VolumeInfo's constructor state is STATE_UNMOUNTED, not an unknown state.
                volume_state: Some(0),
                mount_user_id: Some(mount_user_id),
                part_guid: Some(part_guid),
                ..VoldVolumeFacts::default()
            };
            let old = state.volumes.insert_created(volume_id, replacement.clone());
            let affects_private = matches!(old.as_ref(), Some(volume) if lock_unpoisoned(&volume.0).is_private())
                || replacement.is_private();
            VolumeEventReduction {
                connection_generation: Some(generation),
                affects_private,
                changed: old
                    .as_ref()
                    .map_or(true, |volume| *lock_unpoisoned(&volume.0) != replacement),
                mounted_emulated_volume: None,
            }
        }
        NativeVoldEvent::VolumeStateChanged {
            volume_id,
            volume_state,
            ..
        } => {
            let isolation_enabled = state
                .legacy_obb_migration_facts
                .vold_app_data_isolation_enabled;
            let volume_reference = state.volumes.by_id.get(&volume_id).cloned();
            let Some(mut volume) = state.volumes.get_mut(&volume_id) else {
                // API-34's listener ignores callbacks for a VolumeInfo that was never created.
                return VolumeEventReduction {
                    connection_generation: Some(generation),
                    ..VolumeEventReduction::default()
                };
            };
            let affects_private = volume.is_private();
            let is_emulated = volume.is_emulated();
            let mount_user_id = volume.mount_user_id;
            let changed = volume.volume_state != Some(volume_state);
            volume.volume_state = Some(volume_state);
            if is_emulated && changed {
                // A later genuine mounted state must cross the Package migration boundary again
                // (or establish that migration is not required) before it can contribute FUSE.
                volume.fuse_mounted_after_migration = false;
            }
            let mounted_emulated_volume = if isolation_enabled
                && is_emulated
                && changed
                && volume_state == VOLUME_STATE_MOUNTED
            {
                // A missing mount user remains incomplete and cannot trigger Package or FUSE.
                mount_user_id.map(|mount_user_id| MountedEmulatedVolume {
                    connection_generation: generation,
                    volume_id,
                    volume: volume_reference.expect("live VolumeInfo was checked above"),
                    mount_user_id,
                })
            } else {
                None
            };
            VolumeEventReduction {
                connection_generation: Some(generation),
                affects_private,
                changed,
                mounted_emulated_volume,
            }
        }
        NativeVoldEvent::VolumeMetadataChanged {
            volume_id,
            fs_type,
            fs_uuid,
            fs_label,
            ..
        } => {
            let Some(mut volume) = state.volumes.get_mut(&volume_id) else {
                return VolumeEventReduction {
                    connection_generation: Some(generation),
                    ..VolumeEventReduction::default()
                };
            };
            let affects_private = volume.is_private();
            // This flag invalidates the private data-root projection, not listener delivery.
            // A label/type-only metadata update must not invalidate otherwise current roots.
            let changed = volume.fs_uuid.as_deref() != Some(fs_uuid.as_str());
            volume.fs_type = Some(fs_type);
            volume.fs_uuid = Some(fs_uuid);
            volume.fs_label = Some(fs_label);
            VolumeEventReduction {
                connection_generation: Some(generation),
                affects_private,
                changed,
                mounted_emulated_volume: None,
            }
        }
        NativeVoldEvent::VolumePathChanged {
            volume_id, path, ..
        } => {
            let Some(mut volume) = state.volumes.get_mut(&volume_id) else {
                return VolumeEventReduction {
                    connection_generation: Some(generation),
                    ..VolumeEventReduction::default()
                };
            };
            let affects_private = volume.is_private();
            let changed = volume.path.as_deref() != Some(path.as_str());
            volume.path = Some(path);
            VolumeEventReduction {
                connection_generation: Some(generation),
                affects_private,
                changed,
                mounted_emulated_volume: None,
            }
        }
        NativeVoldEvent::VolumeInternalPathChanged {
            volume_id, path, ..
        } => {
            let Some(mut volume) = state.volumes.get_mut(&volume_id) else {
                return VolumeEventReduction {
                    connection_generation: Some(generation),
                    ..VolumeEventReduction::default()
                };
            };
            let changed = volume.internal_path.as_deref() != Some(path.as_str());
            volume.internal_path = Some(path);
            VolumeEventReduction {
                connection_generation: Some(generation),
                // InternalPath is not Environment's private CE/DE data root. Retain it without
                // manufacturing a private-root change or replacing the public path.
                affects_private: false,
                changed,
                mounted_emulated_volume: None,
            }
        }
        NativeVoldEvent::VolumeDestroyed { volume_id, .. } => {
            let old = state.volumes.remove(&volume_id);
            let affects_private =
                matches!(old.as_ref(), Some(volume) if lock_unpoisoned(&volume.0).is_private());
            VolumeEventReduction {
                connection_generation: Some(generation),
                affects_private,
                changed: old.is_some(),
                mounted_emulated_volume: None,
            }
        }
        _ => VolumeEventReduction::default(),
    }
}

fn fail_closed(
    state: &Arc<VoldState>,
    disconnect_bridge: bool,
    schedule_retry: bool,
) {
    let (bridge, generation, endpoint, invalidate) = {
        let mut state = lock_state(state);
        if state.stopped {
            return;
        }
        let bridge = state.bridge.clone();
        let generation = state.active_generation;
        let endpoint = state.endpoint.clone();
        let invalidate = !state.disconnected_published;
        state.disconnected_published = true;
        state.active_generation = None;
        state.reset_replayed_generation = None;
        state.pending_storage_session_reset = None;
        state.package_legacy_obb_migration_completion = None;
        state.volumes.clear();
        state.disks.clear();
        state.fuse_mounted_users = None;
        state.roots_ready = false;
        state.private_volume_generation = state.private_volume_generation.checked_add(1)
            .expect("Storage private-volume generation exhausted");
        (bridge, generation, endpoint, invalidate)
    };
    if disconnect_bridge {
        if let (Some(bridge), Some(generation)) = (bridge, generation) {
            bridge.disconnect(generation);
        }
    }
    if invalidate {
        let _ = endpoint.on_vold_disconnected();
    }
    if schedule_retry {
        let _ = queue_connect(state, VOLD_RECONNECT_DELAY_MILLIS);
    }
}

fn exact_fuse_mounted_users_from_volume_lifecycle(
    state: &VoldProducerState,
) -> Result<BTreeSet<u32>, StorageManagerMutationError> {
    if !state
        .legacy_obb_migration_facts
        .vold_app_data_isolation_enabled
    {
        // API-34 does not add mFuseMountedUser entries on this branch. This is only the exact
        // per-volume result; callers still need the independent full VolumeInfo replay boundary.
        return Ok(BTreeSet::new());
    }
    let mut fuse_mounted_users = BTreeSet::new();
    for volume in state.volumes.values() {
        if !volume.is_emulated() || volume.volume_state != Some(VOLUME_STATE_MOUNTED) {
            continue;
        }
        let mount_user_id = volume.mount_user_id.ok_or_else(|| {
            StorageManagerMutationError::Storage(ProcessStorageError::InvalidInput(
                "mounted emulated VolumeInfo lacks mount user ID".to_owned(),
            ))
        })?;
        let mount_user_id = u32::try_from(mount_user_id).map_err(|_| {
            StorageManagerMutationError::Storage(ProcessStorageError::InvalidInput(
                "mounted emulated VolumeInfo has a negative mount user ID".to_owned(),
            ))
        })?;
        if !volume.fuse_mounted_after_migration {
            return Err(StorageManagerMutationError::Storage(
                ProcessStorageError::DependencyNotReady(
                    "mounted emulated VolumeInfo legacy-OBB/FUSE completion",
                ),
            ));
        }
        fuse_mounted_users.insert(mount_user_id);
    }
    Ok(fuse_mounted_users)
}

fn set_complete_replay(
    state: &Arc<VoldState>,
    connection_generation: u64,
    fuse_mounted_users: BTreeSet<u32>,
) -> Result<u64, StorageManagerMutationError> {
    {
        let mut state = lock_state(state);
        ensure_current_connection(&state, connection_generation)?;
        if state.reset_replayed_generation != Some(connection_generation) {
            return Err(StorageManagerMutationError::Storage(
                ProcessStorageError::DependencyNotReady("vold reset replay"),
            ));
        }
        if fuse_mounted_users.contains(&0) && state.session_sink.as_ref()
            .map_or(false, |sink| sink.external_storage_sessions_deferred(0)) {
            let session_sink = state.session_sink.clone().expect("checked above");
            drop(state);
            session_sink.report_deferred_fuse_completion(0);
            return Err(StorageManagerMutationError::Storage(
                ProcessStorageError::DependencyNotReady(
                    "CORE DIAGNOSTIC: User0 ExternalStorageService/FUSE DEFERRED")));
        }
        // The caller's full-lifecycle receipt is still the only source of replay completeness:
        // IVold has neither a VolumeInfo enumeration nor a global listener completion callback.
        // Storage nevertheless requires its exact FUSE set to agree with every same-generation
        // mounted emulated VolumeInfo after the Package migration gate.
        let exact_fuse_mounted_users = exact_fuse_mounted_users_from_volume_lifecycle(&state)?;
        if fuse_mounted_users != exact_fuse_mounted_users {
            return Err(StorageManagerMutationError::Storage(
                ProcessStorageError::InvalidInput(
                    "complete FUSE replay disagrees with current VolumeInfo lifecycle".to_owned(),
                ),
            ));
        }
        state.fuse_mounted_users = Some(fuse_mounted_users);
    }
    publish_replay(state)
}

fn publish_replay(
    state: &Arc<VoldState>,
) -> Result<u64, StorageManagerMutationError> {
    // Publication consumes an actual completed reset; it must never start destructive reset
    // merely because a User fact or FUSE receipt changed. Boot/daemon/H_RESET own that effect.
    // Binder entry can now update the live registry while this Handler is running. Keep the
    // capture and the local ProcessStorage publication under the same owner lock. This endpoint
    // performs only local state/filesystem work here, never vold/Package Binder calls.
    let mut state = lock_state(state);
    assert!(state
        .commands
        .as_ref()
        .expect("Storage Handler absent")
        .handler()
        .is_current_thread());
    let generation = state
        .active_generation
        .ok_or(StorageManagerMutationError::Storage(
            ProcessStorageError::DependencyNotReady("vold connection"),
        ))?;
    if state.reset_replayed_generation != Some(generation) {
        return Err(StorageManagerMutationError::Storage(
            ProcessStorageError::DependencyNotReady("completed original Storage reset"),
        ));
    }
    let unlocked_users = state.unlocked_users.iter().copied().collect();
    let fuse_mounted_users =
        state
            .fuse_mounted_users
            .clone()
            .ok_or(StorageManagerMutationError::Storage(
                ProcessStorageError::DependencyNotReady("complete VolumeInfo/FUSE replay"),
            ))?;
    let private_volume_mounts = private_volume_mounts_from_registry(&state.volumes)?;
    let result = state
        .endpoint
        .on_vold_reconnected(VoldStorageRecoverySnapshot {
            unlocked_users,
            fuse_mounted_users,
            private_volume_mounts,
        });
    if result.is_ok() {
        state.roots_ready = true;
        state.disconnected_published = false;
    }
    result
}

fn private_volume_mounts_from_registry(
    volumes: &VoldVolumeFactsRegistry,
) -> Result<Vec<ApplicationDataPrivateVolumeMount>, StorageManagerMutationError> {
    volumes
        .validate_volume_order()
        .map_err(StorageManagerMutationError::Storage)?;
    let mut mounts = Vec::new();
    // Consume the owner's ArrayMap enumeration order, not callback arrival or Rust lexical order.
    for volume_id in &volumes.volume_order {
        let volume = volumes.by_id.get(volume_id).ok_or_else(|| {
            StorageManagerMutationError::Storage(ProcessStorageError::InvalidInput(
                "live vold VolumeInfo order lost a lookup row during replay".to_owned(),
            ))
        })?;
        let volume = lock_unpoisoned(&volume.0);
        if !volume.is_private() || volume.volume_state != Some(VOLUME_STATE_MOUNTED) {
            continue;
        }
        if volume_id == VOLUME_ID_PRIVATE_INTERNAL {
            // This is the real constructor-created VolumeInfo, at its actual ArrayMap slot.
            // Do not fabricate it if absent or force it to the front. Descriptor/Environment
            // verification belongs to the subsequent AppData operation, not getVolumes.
            mounts.push(ApplicationDataPrivateVolumeMount {
                volume_uuid: None,
                data_root: volume.path.clone().ok_or_else(|| StorageManagerMutationError::Storage(
                    ProcessStorageError::InvalidInput("internal VolumeInfo has no path".to_owned()),
                ))?,
            });
            continue;
        }
        let volume_uuid = volume
            .fs_uuid
            .as_deref()
            .filter(|uuid| !uuid.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| {
                StorageManagerMutationError::Storage(ProcessStorageError::InvalidInput(
                    "mounted private VolumeInfo lacks fsUuid".to_owned(),
                ))
            })?;
        let data_root = volume
            .path
            .as_deref()
            .filter(|path| !path.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| {
                StorageManagerMutationError::Storage(ProcessStorageError::InvalidInput(
                    "mounted private VolumeInfo lacks path".to_owned(),
                ))
            })?;
        mounts.push(ApplicationDataPrivateVolumeMount {
            volume_uuid: Some(volume_uuid),
            data_root,
        });
    }
    Ok(mounts)
}

fn publish_emulated_fuse(
    state: &Arc<VoldState>,
    connection_generation: u64,
    user_id: u32,
    mounted_after_migration: bool,
) -> Result<Option<StorageRecoveryAction>, StorageManagerMutationError> {
    let mount_user_id = i32::try_from(user_id).map_err(|_| {
        StorageManagerMutationError::Storage(ProcessStorageError::InvalidInput(
            "emulated FUSE lifecycle user ID exceeds IVold's signed range".to_owned(),
        ))
    })?;
    let mut state = lock_state(state);
    assert!(state
        .commands
        .as_ref()
        .expect("Storage Handler absent")
        .handler()
        .is_current_thread());
    ensure_current_connection(&state, connection_generation)?;
    if mounted_after_migration && state.session_sink.as_ref()
        .map_or(false, |sink| sink.external_storage_sessions_deferred(mount_user_id)) {
        let session_sink = state.session_sink.clone().expect("checked above");
        drop(state);
        session_sink.report_deferred_fuse_completion(mount_user_id);
        return Err(StorageManagerMutationError::Storage(
            ProcessStorageError::DependencyNotReady(
                "CORE DIAGNOSTIC: User0 ExternalStorageService/FUSE DEFERRED")));
    }
    if !state.roots_ready {
        return Err(StorageManagerMutationError::Storage(
            ProcessStorageError::DependencyNotReady("complete vold replay"),
        ));
    }
    state
        .fuse_mounted_users
        .as_ref()
        .ok_or(StorageManagerMutationError::Storage(
            ProcessStorageError::DependencyNotReady("complete FUSE replay"),
        ))?;
    if mounted_after_migration
        && !state.volumes.values().any(|volume| {
            volume.is_emulated()
                && volume.volume_state == Some(VOLUME_STATE_MOUNTED)
                && volume.mount_user_id == Some(mount_user_id)
                && volume.fuse_mounted_after_migration
        })
    {
        return Err(StorageManagerMutationError::Storage(
            ProcessStorageError::DependencyNotReady(
                "mounted emulated VolumeInfo legacy-OBB/FUSE completion",
            ),
        ));
    }
    let result = state
        .endpoint
        .on_emulated_fuse_state(user_id, mounted_after_migration);
    if result.is_ok() && state.active_generation == Some(connection_generation) && !state.stopped {
        for mut volume in state.volumes.values_mut() {
            if volume.is_emulated() && volume.mount_user_id == Some(mount_user_id) {
                // This sink is already the existing post-migration dynamic lifecycle edge.
                // Keep the one Storage-owned VolumeInfo projection consistent with its exact
                // user result; it creates neither another registry nor a completion proof.
                volume.fuse_mounted_after_migration = mounted_after_migration;
            }
        }
        if let Some(fuse_mounted_users) = state.fuse_mounted_users.as_mut() {
            if mounted_after_migration {
                fuse_mounted_users.insert(user_id);
            } else {
                fuse_mounted_users.remove(&user_id);
            }
        }
    }
    result
}

fn ensure_current_connection(
    state: &VoldProducerState,
    requested_generation: u64,
) -> Result<(), StorageManagerMutationError> {
    let actual_generation = state.active_generation.unwrap_or(0);
    if state.stopped || requested_generation == 0 || actual_generation != requested_generation {
        return Err(StorageManagerMutationError::Storage(
            ProcessStorageError::StaleGeneration {
                expected: requested_generation,
                actual: actual_generation,
            },
        ));
    }
    Ok(())
}
