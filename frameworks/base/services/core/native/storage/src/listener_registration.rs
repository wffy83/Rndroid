// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! StorageManagerService's canonical mount Binder listener-registration surface.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{IBinderInternal, FIRST_CALL_TRANSACTION, FLAG_ONEWAY};
use binder::{Interface, SpIBinder, StatusCode};
use native_framework::native_handler_runtime::{Handler, HandlerExecutor};
use native_framework::native_remote_callback_list::RemoteCallbackList;
use native_framework::native_storage_listener_client::{listener_registrar_binder, StorageListenerRegistrar};
use native_framework::native_storage_listener_client::{StorageDiskInfo, StorageDiskScanned};
use super::cloud_media_provider::CloudMediaProviderState;
use super::system_server::StorageManagerMutationEndpoint;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

/// System Context boundary used by Storage's H_INTERNAL_BROADCAST on its existing Handler.
pub trait StorageInternalBroadcastSource: Send + Sync + 'static {
    fn disk_scanned(&self, event: StorageDiskScanned) -> Result<(), String>;
    fn volume_broadcast(&self,
        volume: native_framework::native_storage_listener_client::FrameworkStorageVolumeValue)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
}

/// The original StorageManagerService.Callbacks object, separate from its service Handler.
pub struct StorageManagerCallbacks {
    // An independent synchronous Handler on the process-shared FgThread Looper.
    executor: HandlerExecutor,
    listeners: Arc<RemoteCallbackList>,
}

impl StorageManagerCallbacks {
    pub(crate) fn new(foreground_handler: &Handler) -> Arc<Self> {
        Arc::new(Self {
            executor: HandlerExecutor::new(&foreground_handler.create_handler(false, false)),
            listeners: RemoteCallbackList::new(),
        })
    }

    // These are the existing mount Binder's distinct original owner references; grouping them
    // into a new authority solely for a lint would obscure their separate lifetimes.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn binder(self: &Arc<Self>, active: Arc<AtomicBool>,
        keys: super::StorageManagerUserStorageVoldProducer,
        context: native_framework::native_context_impl::NativeApplicationContext,
        permission_enforcer: native_framework::native_context_impl::NativeContextPermissionEnforcer,
        lifecycle: Arc<Mutex<Option<Weak<super::system_server::StorageManagerLifecycle>>>>,
        cloud_media_providers: Arc<CloudMediaProviderState>,
        endpoint: StorageManagerMutationEndpoint)
        -> SpIBinder {
        listener_registrar_binder(StorageRegistrationBinder {
            callbacks: self.clone(),
            active,
            keys,
            context,
            permission_enforcer,
            lifecycle,
            cloud_media_providers,
            endpoint,
        })
    }

    pub(crate) fn shutdown(&self) -> binder::Result<()> {
        self.listeners.kill()
    }

    /// Callbacks.notifyStorageStateChanged uses its own original synchronous Fg Handler.
    pub(crate) fn notify_storage_state(self: &Arc<Self>, path: Vec<u16>,
        old_state: String, new_state: String)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::native_handler_runtime::{CallbackFailure, HandlerError};
        let callbacks = self.clone();
        let result = self.executor.execute_fallible(move || {
            let snapshot = callbacks.listeners.begin_broadcast_explicit_typed()
                .map_err(callback_list_failure)?;
            for listener in snapshot.callbacks() {
                match native_framework::native_binder_death::proxy::transact_with_descriptor_typed(
                    listener, &"android.os.storage.IStorageEventListener".to_utf16_vec(),
                    FIRST_CALL_TRANSACTION + 1, FLAG_ONEWAY, false, |mut data| {
                    native_framework::native_binder_death::proxy::write_string16(&mut data, Some(&path))?;
                    data.write(&old_state)?;
                    data.write(&new_state).map_err(binder::Status::from)
                }) {
                    Ok(_) => (),
                    Err(error) => {
                        if !native_framework::native_binder_death::is_remote_aidl_exception_status(&error) {
                            return Err(native_framework::native_binder_death::failure::status_to_callback_failure(error));
                        }
                    }
                }
            }
            snapshot.finish_typed().map_err(callback_list_failure)
        });
        match result {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    pub(crate) fn notify_disk(self: &Arc<Self>, disk: StorageDiskInfo, scanned: bool) {
        // The caller has cloned DiskInfo before posting. Membership is selected on FgThread,
        // and no list or Storage owner lock is held across any listener transaction.
        let callbacks = self.clone();
        // Message.sendToTarget ignores Handler.sendMessage's false result after queue shutdown.
        let _ = self.executor.execute(move || {
            let snapshot = callbacks
                .listeners
                .begin_broadcast()
                .expect("Storage callback broadcast nested");
            for listener in snapshot.callbacks() {
                let _ = listener.transact(
                    FIRST_CALL_TRANSACTION + if scanned { 5 } else { 6 },
                    FLAG_ONEWAY,
                    |mut data| {
                        disk.write_typed_object(&mut data)?;
                        if scanned {
                            data.write(&disk.volume_count)?;
                        }
                        Ok(())
                    },
                );
            }
            snapshot
                .finish()
                .expect("Storage callback broadcast not active");
        });
    }
}

fn callback_list_failure(error: native_framework::native_remote_callback_list::BroadcastFailure)
    -> native_framework::native_handler_runtime::CallbackFailure {
    use native_framework::native_remote_callback_list::BroadcastFailure;
    match error {
        BroadcastFailure::AlreadyBroadcasting | BroadcastFailure::NotBroadcasting =>
            native_framework::native_throwable_sdk::illegal_state_message(Some(
                &error.to_string().to_utf16_vec())),
        BroadcastFailure::LockPoisoned =>
            native_framework::native_handler_runtime::CallbackFailure::new(error),
    }
}

struct StorageRegistrationBinder {
    callbacks: Arc<StorageManagerCallbacks>,
    active: Arc<AtomicBool>,
    keys: super::StorageManagerUserStorageVoldProducer,
    context: native_framework::native_context_impl::NativeApplicationContext,
    permission_enforcer: native_framework::native_context_impl::NativeContextPermissionEnforcer,
    lifecycle: Arc<Mutex<Option<Weak<super::system_server::StorageManagerLifecycle>>>>,
    cloud_media_providers: Arc<CloudMediaProviderState>,
    endpoint: StorageManagerMutationEndpoint,
}

impl Interface for StorageRegistrationBinder {}

fn enforce_system_checkpoint() -> binder::Result<()> {
    if native_framework::native_binder_process::BinderTransactionContext::capture().calling_uid() != 1000 {
        return Err(binder::Status::new_exception_str(binder::ExceptionCode::SECURITY,
            Some("no permission to commit checkpoint changes")));
    }
    Ok(())
}

impl StorageListenerRegistrar for StorageRegistrationBinder {
    fn set_cloud_media_provider(&self, authority: Option<&str>) -> binder::Result<()> {
        if !self.active.load(Ordering::Acquire) {
            return Err(StatusCode::DEAD_OBJECT.into());
        }
        // StorageManagerService.enforceExternalStorageService checks this permission first,
        // then its volatile MediaStore appId established by servicesReady's provider query.
        self.context.enforce_calling_or_self_permission(
            "android.permission.WRITE_MEDIA_STORAGE",
            Some("android.permission.WRITE_MEDIA_STORAGE"))?;
        let uid = native_framework::native_binder_process::BinderTransactionContext::capture().calling_uid();
        if self.endpoint.media_store_app_id() != Some(uid % 100_000) {
            return Err(binder::Status::new_exception_str(binder::ExceptionCode::SECURITY,
                Some("Only the ExternalStorageService is permitted")));
        }
        let user_id = (uid / 100_000) as i32;
        self.cloud_media_providers.set(user_id, authority).map_err(|error|
            binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
                Some(&error.to_string())))
    }

    fn get_volume_list(&self, user_id: i32, calling_package: Option<&str>, flags: i32)
        -> Result<Option<Vec<Option<native_framework::native_storage_listener_client::FrameworkStorageVolumeValue>>>,
            native_framework::native_handler_runtime::CallbackFailure> {
        let lifecycle = self.lifecycle.lock().unwrap_or_else(|error| error.into_inner())
            .as_ref().and_then(Weak::upgrade).ok_or_else(||
                native_framework::native_handler_runtime::CallbackFailure::new(
                    std::io::Error::new(std::io::ErrorKind::NotConnected,
                        "StorageManagerService Lifecycle is unavailable")))?;
        lifecycle.get_volume_list(user_id, calling_package, flags)
            .map(|volumes| Some(volumes.into_iter().map(Some).collect()))
    }
    fn get_volumes(&self, flags: i32)
        -> Result<native_framework::native_storage_listener_client::StorageVolumeInfoArray,
            native_framework::native_handler_runtime::CallbackFailure> {
        self.keys.get_volumes(flags)
    }
    fn get_volume_records(&self, flags: i32)
        -> Result<native_framework::native_storage_listener_client::StorageVolumeRecordArray,
            native_framework::native_handler_runtime::CallbackFailure> {
        self.keys.get_volume_records(flags)
    }
    fn supports_checkpoint(&self) -> binder::Result<bool> {
        self.keys.checkpoint(84, 0, "", false)
    }
    fn needs_checkpoint(&self) -> binder::Result<bool> {
        let caller = native_framework::native_binder_process::BinderTransactionContext::capture();
        self.permission_enforcer.enforce_permission("android.permission.MOUNT_FORMAT_FILESYSTEMS",
            caller.calling_pid(), caller.calling_uid() as i32)?;
        self.keys.checkpoint(86, 0, "", false)
    }
    fn start_checkpoint(&self, tries: i32) -> binder::Result<()> {
        let caller = native_framework::native_binder_process::BinderTransactionContext::capture();
        if !matches!(caller.calling_uid(), 0 | 1000 | 2000) {
            return Err(binder::Status::new_exception_str(binder::ExceptionCode::SECURITY,
                Some("no permission to start filesystem checkpoint")));
        }
        self.keys.checkpoint(85, tries, "", false).map(|_| ())
    }
    fn commit_changes(&self) -> binder::Result<()> {
        enforce_system_checkpoint()?;
        self.keys.checkpoint(83, 0, "", false).map(|_| ())
    }
    fn abort_changes(&self, message: &str, retry: bool) -> binder::Result<()> {
        enforce_system_checkpoint()?;
        self.keys.checkpoint(87, 0, message, retry).map(|_| ())
    }
    fn is_user_key_unlocked(&self, user_id: i32) -> binder::Result<bool> {
        if !self.active.load(Ordering::Acquire) {
            return Err(StatusCode::DEAD_OBJECT.into());
        }
        // No permission check or identity override in StorageManagerService's original query.
        // The query itself reads mLocalUnlockedUsers on this caller thread under mLock.
        self.keys.is_user_key_unlocked(user_id).map_err(|error| match error {
            super::StorageManagerMutationError::HandlerExited => StatusCode::DEAD_OBJECT.into(),
            error => binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
                Some(&error.to_string())),
        })
    }
    fn unlock_user_key(&self, user_id: i32, serial_number: i32, secret: &[u8])
        -> binder::Result<()> {
        if !self.active.load(Ordering::Acquire) {
            return Err(StatusCode::DEAD_OBJECT.into());
        }
        let caller = native_framework::native_binder_process::BinderTransactionContext::capture();
        self.permission_enforcer.enforce_permission("android.permission.STORAGE_INTERNAL",
            caller.calling_pid(), caller.calling_uid() as i32)?;
        if native_framework::native_storage_manager::is_file_encrypted()
            .map_err(native_framework::native_binder_failure_sdk::callback_failure_to_status)? {
            self.keys.unlock_user_key(user_id, serial_number, secret)
        } else {
            // Java still appends to mLocalUnlockedUsers when file encryption is disabled.
            self.keys.mark_user_key_unlocked_without_vold(user_id)
        }
    }
    fn set_user_key_protection(&self, user_id: i32, secret: Option<&[u8]>)
        -> binder::Result<()> {
        if !self.active.load(Ordering::Acquire) {
            return Err(StatusCode::DEAD_OBJECT.into());
        }
        let caller = native_framework::native_binder_process::BinderTransactionContext::capture();
        self.permission_enforcer.enforce_permission("android.permission.STORAGE_INTERNAL",
            caller.calling_pid(), caller.calling_uid() as i32)?;
        let secret = secret.ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER, None::<&str>))?;
        self.keys.set_user_key_protection(user_id, secret)
    }
    fn register_listener(&self, listener: &SpIBinder) -> binder::Result<()> {
        if !self.active.load(Ordering::Acquire) {
            return Err(StatusCode::DEAD_OBJECT.into());
        }
        // StorageManagerService deliberately ignores RemoteCallbackList's boolean.
        self.callbacks.listeners.register(listener.clone())?;
        Ok(())
    }
    fn unregister_listener(&self, listener: &SpIBinder) -> binder::Result<()> {
        if !self.active.load(Ordering::Acquire) {
            return Err(StatusCode::DEAD_OBJECT.into());
        }
        self.callbacks.listeners.unregister(listener)?;
        Ok(())
    }
}
