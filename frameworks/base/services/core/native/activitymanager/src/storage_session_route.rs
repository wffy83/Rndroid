// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AMS's API-34 `ExternalStorageService` Context-binding half.
//!
//! `StorageSessionController` owns its per-user session registry and the actual
//! `IExternalStorageService` Binder protocol.  This module owns only the matching
//! `Context.bindServiceAsUser`/`unbindService` records in ActiveServices, their callback Binder
//! identities, and the `IActivityManager.killApplication` recovery fan-out.  It deliberately
//! keeps no Storage session, volume, or reset state.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::SpIBinder;
use crate::native_activity_manager_runtime::lifecycle::ActivityManagerLifecycleAuthority;
use crate::native_activity_manager_runtime::process::ProcessKey;
use crate::native_activity_manager_runtime::services::{
    ActiveServicesAuthority, ServiceCaller, BIND_AUTO_CREATE, BIND_IMPORTANT,
};
use native_framework::native_activity_thread_runtime::{
    NativeExecutorServiceConnectionDispatcher, NativeServiceConnectionCallbacks,
};
use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor};
use native_framework::native_intent::{ComponentName, Intent};
use crate::native_storage_process::{
    ExternalStorageServiceCloseConnectionRequest, ExternalStorageServiceConnectionCloser,
    ExternalStorageServiceConnectionReceipt, ExternalStorageServiceConnectionRequest,
    ExternalStorageServiceConnectionSink, ExternalStorageServiceEndSessionRequest,
    ExternalStorageSessionResetAttachmentReceipt,
};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

const SYSTEM_UID: u32 = 1_000;
const SYSTEM_PROCESS_NAME: &str = "system";
const FRAMEWORK_PACKAGE_NAME: &str = "android";
const PER_USER_RANGE: u32 = 100_000;
const STORAGE_SESSION_CONTROLLER_RESET_REASON: &str = "storage_session_controller reset";

fn reset_close_boundary(message: String) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}

/// API-34 `ExternalStorageService.SERVICE_INTERFACE` used while Package resolves the component.
pub const EXTERNAL_STORAGE_SERVICE_INTERFACE: &str =
    "android.service.storage.ExternalStorageService";

/// API-34 permission that the Package-resolved ExternalStorageService must declare.
pub const EXTERNAL_STORAGE_SERVICE_BIND_PERMISSION: &str =
    "android.permission.BIND_EXTERNAL_STORAGE_SERVICE";

/// API-34 Context flags used for every ExternalStorageService binding.
pub const EXTERNAL_STORAGE_SERVICE_BIND_FLAGS: u64 = BIND_AUTO_CREATE | BIND_IMPORTANT;

/// Package-resolved facts for one real `StorageUserConnection` component binding.
///
/// Package/Storage Integration obtains these from API-34's MediaStore-provider and
/// `resolveExternalStorageServiceAsUser` path.  AMS never resolves a replacement component,
/// infers a user, or supplies a default package/app ID. The caller must retain Package's own
/// currentness receipt until this bind; this typed snapshot is not a Package registry substitute.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeExternalStorageServiceBindingRequest {
    /// The exact `StorageSessionController.getConnectionUserIdForVolume` result.
    pub connection_user_id: u32,
    /// The Android user supplied to `Context.bindServiceAsUser`; it must equal `connection_user_id`.
    pub service_user_id: u32,
    /// Explicit component resolved by Package for the external-storage-service action.
    pub component: ComponentName,
    /// Action used for Package resolution; it must equal `ExternalStorageService.SERVICE_INTERFACE`.
    pub resolution_action: String,
    /// ServiceInfo permission verified by Package during component resolution; it must equal
    /// [`EXTERNAL_STORAGE_SERVICE_BIND_PERMISSION`].
    pub service_permission: String,
    /// Exact Context binding flags; API 34 requires [`EXTERNAL_STORAGE_SERVICE_BIND_FLAGS`].
    pub binding_flags: u64,
    /// MediaProvider/ExternalStorageService package retained by StorageSessionController for reset.
    pub package_name: String,
    /// The corresponding Android app ID, not a full per-user UID.
    pub package_app_id: u32,
}

/// Move-only capability used to give Storage the real Context/AMS close authority.
///
/// Integration obtains this once, passes [`Self::connection_closer`] to Storage's frozen
/// `NativeExternalStorageSessionResetBinder::attach`, then consumes this projection by attaching
/// the returned callback sink before Storage starts its vold producer.
pub struct NativeExternalStorageServiceResetProjection {
    route: Arc<NativeExternalStorageServiceActiveServicesRoute>,
    generation: u64,
}

impl NativeExternalStorageServiceResetProjection {
    /// Returns the sole closer passed to Storage's concrete reset transport.
    pub fn connection_closer(&self) -> Arc<dyn ExternalStorageServiceConnectionCloser> {
        Arc::new(NativeExternalStorageServiceCloser {
            route: Arc::downgrade(&self.route),
            generation: self.generation,
        })
    }

    /// Completes the one real Storage-to-AMS callback attachment.
    ///
    /// The sink and receipt must be the pair returned by Storage's frozen concrete reset
    /// transport.  A stale sink, a second attachment, or a projection from another AMS route is
    /// rejected without creating a bind record.
    pub fn attach_connection_sink(
        self,
        sink: ExternalStorageServiceConnectionSink,
        storage_attachment: ExternalStorageSessionResetAttachmentReceipt,
    ) -> Result<NativeExternalStorageServiceResetAttachmentReceipt, String> {
        self.route
            .attach_connection_sink(self.generation, sink, storage_attachment)
    }
}

impl Drop for NativeExternalStorageServiceResetProjection {
    fn drop(&mut self) {
        self.route.abandon_reset_projection(self.generation);
    }
}

/// Opaque proof that AMS accepted the exact Storage reset callback sink once.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NativeExternalStorageServiceResetAttachmentReceipt {
    generation: u64,
}

impl NativeExternalStorageServiceResetAttachmentReceipt {
    /// Returns the route-local generation used to reject stale bind receipts.
    pub fn generation(&self) -> u64 {
        self.generation
    }
}

/// Opaque identity for one ActiveServices `ServiceConnection` generation.
///
/// It is issued only after ActiveServices has accepted the bind request. It names ordinary
/// unbind; reset-failure `killApplication` instead consumes Storage's exact frozen
/// `ExternalStorageServiceEndSessionRequest`, so Storage never needs to retain an AMS-private
/// receipt or rebuild a cross-owner mapping.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NativeExternalStorageServiceBindingReceipt {
    attachment_generation: u64,
    connection_user_id: u32,
    callback_generation: u64,
}

impl NativeExternalStorageServiceBindingReceipt {
    /// Returns Storage's exact connection user ID.
    pub fn connection_user_id(&self) -> u32 {
        self.connection_user_id
    }

    /// Returns the AMS-owned callback Binder generation for this connection.
    pub fn callback_generation(&self) -> u64 {
        self.callback_generation
    }
}

enum ResetAttachmentState {
    Unissued,
    Issued { generation: u64 },
    Attached(AttachedResetTransport),
}

#[derive(Clone)]
struct AttachedResetTransport {
    generation: u64,
    sink: ExternalStorageServiceConnectionSink,
    storage_attachment: ExternalStorageSessionResetAttachmentReceipt,
}

struct BoundExternalStorageServiceConnection {
    callback_generation: u64,
    component: ComponentName,
    dispatcher: Arc<NativeExecutorServiceConnectionDispatcher>,
    storage_receipt: Option<ExternalStorageServiceConnectionReceipt>,
}

struct NativeExternalStorageServiceRouteState {
    next_attachment_generation: u64,
    attachment: ResetAttachmentState,
    last_callback_generations: BTreeMap<u32, u64>,
    connections: BTreeMap<u32, BoundExternalStorageServiceConnection>,
}

impl Default for NativeExternalStorageServiceRouteState {
    fn default() -> Self {
        Self {
            next_attachment_generation: 0,
            attachment: ResetAttachmentState::Unissued,
            last_callback_generations: BTreeMap::new(),
            connections: BTreeMap::new(),
        }
    }
}

struct RemovedExternalStorageServiceConnection {
    connection_user_id: u32,
    callback_generation: u64,
    dispatcher: Arc<NativeExecutorServiceConnectionDispatcher>,
    transport: AttachedResetTransport,
    storage_receipt: Option<ExternalStorageServiceConnectionReceipt>,
}

/// The one AMS-owned `ExternalStorageService` binding route.
///
/// Its callback dispatcher uses the Handler supplied by the original per-user
/// StorageUserConnection owner. AMS MainHandler is used only for killApplication's queued
/// process effect. This route creates no thread, Storage session registry, Binder registry,
/// or replacement service endpoint.
pub struct NativeExternalStorageServiceActiveServicesRoute {
    services: ActiveServicesAuthority,
    lifecycle: ActivityManagerLifecycleAuthority,
    service_pid: i32,
    main_handler_executor: HandlerExecutor,
    state: Mutex<NativeExternalStorageServiceRouteState>,
}

impl NativeExternalStorageServiceActiveServicesRoute {
    /// Creates the route over AMS's one eventual system_server ProcessRecord.
    ///
    /// Construction precedes `setSystemProcess`, matching the surrounding AMS owner setup;
    /// `ActiveServices` rejects a bind until that real ProcessRecord has been installed.
    pub fn new(
        services: ActiveServicesAuthority,
        lifecycle: ActivityManagerLifecycleAuthority,
        activity_manager_main_handler: &Handler,
        service_pid: i32,
    ) -> Result<Self, String> {
        if service_pid <= 0 {
            return Err(format!(
                "system_server PID {service_pid} is invalid for ExternalStorageService binding"
            ));
        }
        Ok(Self {
            services,
            lifecycle,
            service_pid,
            main_handler_executor: HandlerExecutor::new(activity_manager_main_handler),
            state: Mutex::new(NativeExternalStorageServiceRouteState::default()),
        })
    }

    /// Issues the one move-only pre-vold projection for Storage's reset transport.
    pub fn take_reset_projection(
        self: &Arc<Self>,
    ) -> Result<NativeExternalStorageServiceResetProjection, String> {
        let generation = {
            let mut state = lock_unpoisoned(&self.state);
            if !matches!(&state.attachment, ResetAttachmentState::Unissued) {
                return Err(
                    "ExternalStorageService reset projection was already issued or attached"
                        .to_owned(),
                );
            }
            if state.next_attachment_generation == u64::MAX {
                return Err(
                    "ExternalStorageService reset attachment generation is exhausted".to_owned(),
                );
            }
            state.next_attachment_generation += 1;
            let generation = state.next_attachment_generation;
            state.attachment = ResetAttachmentState::Issued { generation };
            generation
        };
        Ok(NativeExternalStorageServiceResetProjection {
            route: Arc::clone(self),
            generation,
        })
    }

    /// Returns whether an AMS attachment receipt still names Storage's live reset transport.
    pub fn reset_attachment_receipt_is_current(
        &self,
        receipt: &NativeExternalStorageServiceResetAttachmentReceipt,
    ) -> bool {
        self.attached_transport(receipt.generation)
            .map_or(false, |transport| {
                transport
                    .sink
                    .attachment_receipt_is_current(transport.storage_attachment)
            })
    }

    /// Binds one explicit ExternalStorageService through the normal ActiveServices path.
    ///
    /// Package supplied `resolution_action` is verified here, but the actual binding Intent has
    /// no action: API-34 `StorageUserConnection.ActiveConnection.connectIfNeeded` binds
    /// `new Intent().setComponent(component)` after StorageSessionController resolved the action.
    /// `connection_handler` must be that connection's `mHandlerThread.getThreadHandler()`;
    /// the StorageUserConnection owner retains the thread until its original close/quit path.
    pub fn bind_external_storage_service(
        self: &Arc<Self>,
        attachment: &NativeExternalStorageServiceResetAttachmentReceipt,
        request: NativeExternalStorageServiceBindingRequest,
        connection_handler: &Handler,
    ) -> Result<Option<NativeExternalStorageServiceBindingReceipt>, CallbackFailure> {
        validate_binding_request(&request).map_err(reset_close_boundary)?;
        self.require_current_attachment(attachment).map_err(reset_close_boundary)?;

        let callback_generation = {
            let mut state = lock_unpoisoned(&self.state);
            self.require_attached_generation_locked(&state, attachment.generation).map_err(reset_close_boundary)?;
            if state.connections.contains_key(&request.connection_user_id) {
                return Err(reset_close_boundary(format!(
                    "ExternalStorageService connection user {} is already bound",
                    request.connection_user_id
                )));
            }
            let last = state
                .last_callback_generations
                .get(&request.connection_user_id)
                .copied()
                .unwrap_or(0);
            let callback_generation = last.checked_add(1).ok_or_else(|| {
                reset_close_boundary(format!(
                    "ExternalStorageService callback generation is exhausted for connection user {}",
                    request.connection_user_id
                ))
            })?;
            state
                .last_callback_generations
                .insert(request.connection_user_id, callback_generation);
            callback_generation
        };

        let receipt = NativeExternalStorageServiceBindingReceipt {
            attachment_generation: attachment.generation,
            connection_user_id: request.connection_user_id,
            callback_generation,
        };
        let dispatcher = Arc::new(NativeExecutorServiceConnectionDispatcher::new(
            Arc::new(HandlerExecutor::new(connection_handler)),
            Arc::new(ExternalStorageServiceConnectionCallbacks {
                route: Arc::downgrade(self),
                connection_user_id: request.connection_user_id,
                callback_generation,
            }),
        ));
        let intent = Intent {
            component: Some(request.component.clone()),
            ..Intent::default()
        };
        let caller = self.system_server_caller(request.service_user_id).map_err(reset_close_boundary)?;

        {
            let mut state = lock_unpoisoned(&self.state);
            self.require_attached_generation_locked(&state, attachment.generation).map_err(reset_close_boundary)?;
            if state.connections.contains_key(&request.connection_user_id) {
                return Err(reset_close_boundary(
                    "ExternalStorageService connection changed while the bind was prepared"
                        .to_owned(),
                ));
            }
            state.connections.insert(
                request.connection_user_id,
                BoundExternalStorageServiceConnection {
                    callback_generation,
                    component: request.component,
                    dispatcher: Arc::clone(&dispatcher),
                    storage_receipt: None,
                },
            );
        }

        // Context enters AMS as system_server even if Storage reached this path while handling
        // another Binder transaction.  ActiveServices still validates the exact ProcessRecord
        // represented by `caller` and performs normal Package/User/AppOps/permission checks.
        let bind_result = {
            let _identity = BinderCallingIdentity::clear();
            self.services.bind_service(
                &caller,
                intent.clone(),
                dispatcher.as_binder(),
                EXTERNAL_STORAGE_SERVICE_BIND_FLAGS,
                None,
            )
        };
        match bind_result {
            Ok(value) if value > 0 => {
                if self.binding_exists(&receipt) {
                    Ok(Some(receipt))
                } else {
                    Err(reset_close_boundary(
                        "ExternalStorageService connection was released before ActiveServices bind completed"
                            .to_owned(),
                    ))
                }
            }
            Ok(value) => {
                let cleanup = self.remove_binding_for_receipt(&receipt);
                if let Some(cleanup) = cleanup {
                    cleanup.transport.sink.binding_closed(cleanup.connection_user_id,
                        cleanup.callback_generation).map_err(reset_close_boundary)?;
                    // bindService returned no accepted registration, so there is no AMS
                    // connection to unbind. Dispose the rejected local dispatcher only.
                    cleanup.dispatcher.forget();
                }
                if value < 0 {
                    Err(native_framework::native_throwable_sdk::security_message(Some(
                        &format!("Not allowed to bind to service {intent}").to_utf16_vec())))
                } else { Ok(None) }
            }
            Err(error) => {
                let original = error.into_callback_failure();
                let cleanup = self.remove_binding_for_receipt(&receipt);
                // Preserve the actual producer failure. Best-effort release does not rebuild it
                // from text or turn an opaque/Error into a caught bind rejection.
                if let Err(cleanup) = self.release_removed_binding(cleanup, false) {
                    native_framework::native_log_output::warning(
                        native_framework::native_log_output::SYSTEM, "StorageUserConnection",
                        &format!("Failed to release rejected service binding: {cleanup}"));
                }
                Err(original)
            }
        }
    }

    /// Implements ordinary `Context.unbindService` for one exact binding receipt.
    ///
    /// Unlike reset-time close, ordinary teardown invalidates the matching Storage Binder lease
    /// after ActiveServices has released its ServiceConnection record.
    pub fn unbind_external_storage_service(
        &self,
        attachment: &NativeExternalStorageServiceResetAttachmentReceipt,
        receipt: &NativeExternalStorageServiceBindingReceipt,
    ) -> Result<(), String> {
        if attachment.generation != receipt.attachment_generation {
            return Err("ExternalStorageService unbind mixes attachment generations".to_owned());
        }
        let removed = self
            .remove_binding_for_receipt(receipt)
            .ok_or_else(|| "ExternalStorageService unbind receipt is stale".to_owned())?;
        self.release_removed_binding(Some(removed), true)
    }

    /// Checks whether a receipt still names a live Storage endpoint on the current attachment.
    pub fn binding_receipt_is_current(
        &self,
        attachment: &NativeExternalStorageServiceResetAttachmentReceipt,
        receipt: &NativeExternalStorageServiceBindingReceipt,
    ) -> Result<bool, String> {
        if attachment.generation != receipt.attachment_generation {
            return Ok(false);
        }
        let (transport, storage_receipt) = {
            let state = lock_unpoisoned(&self.state);
            let transport = match self.attached_transport_locked(&state, attachment.generation) {
                Some(transport) => transport,
                None => return Ok(false),
            };
            let storage_receipt = state
                .connections
                .get(&receipt.connection_user_id)
                .filter(|connection| connection.callback_generation == receipt.callback_generation)
                .and_then(|connection| connection.storage_receipt);
            (transport, storage_receipt)
        };
        if !transport
            .sink
            .attachment_receipt_is_current(transport.storage_attachment)
        {
            return Ok(false);
        }
        let Some(storage_receipt) = storage_receipt else {
            return Ok(false);
        };
        transport
            .sink
            .connection_receipt_is_current(&storage_receipt)
    }

    /// Posts API-34's `IActivityManager.killApplication` recovery branch to AMS's MainHandler.
    ///
    /// Storage calls this only after a real `endSession` failure, supplying the exact frozen
    /// request which failed. It has the exact Java reason string and ProcessList/ActiveServices
    /// fan-out, records `REASON_OTHER` through the existing ProcessList/AppExitInfo path, and
    /// uses StorageSessionController's original cached package/app ID even if binding failed.
    pub fn kill_external_storage_service_after_reset_failure(
        self: &Arc<Self>,
        attachment: &NativeExternalStorageServiceResetAttachmentReceipt,
        failed_end_session: &ExternalStorageServiceEndSessionRequest,
    ) -> Result<(), String> {
        if failed_end_session.vold_connection_generation == 0
            || failed_end_session.controller_effects_generation == 0
            || failed_end_session.connection_callback_generation == Some(0)
            || failed_end_session.session_id.is_empty()
            || failed_end_session.session_id.as_bytes().contains(&0)
            || i32::try_from(failed_end_session.connection_user_id).is_err()
        {
            return Err(
                "ExternalStorageService reset-failure kill has an invalid endSession request"
                    .to_owned(),
            );
        }
        self.require_current_attachment(attachment)?;
        // AMS.killApplication returns for null package/negative appId before posting. These
        // defaults are the real pre-onUnlockUser fields, not an invented target or no-op bind.
        let Some(package_name) = failed_end_session.package_name.clone() else { return Ok(()); };
        if failed_end_session.package_app_id < 0 {
            native_framework::native_log_output::warning(
                native_framework::native_log_output::SYSTEM, "ActivityManager",
                &format!("Invalid appid specified for pkg : {package_name}"));
            return Ok(());
        }
        let target = ExternalStorageServiceKillTarget {
            package_name,
            package_app_id: failed_end_session.package_app_id as u32,
            service_user_id: failed_end_session.connection_user_id,
        };
        let route = Arc::clone(self);
        self.main_handler_executor
            .execute(move || route.execute_reset_failure_kill(target))
            .map_err(|error| {
                format!(
                    "AMS MainHandler rejected ExternalStorageService reset-failure kill: {error}"
                )
            })
    }

    fn attach_connection_sink(
        &self,
        generation: u64,
        sink: ExternalStorageServiceConnectionSink,
        storage_attachment: ExternalStorageSessionResetAttachmentReceipt,
    ) -> Result<NativeExternalStorageServiceResetAttachmentReceipt, String> {
        {
            let state = lock_unpoisoned(&self.state);
            if !matches!(&state.attachment, ResetAttachmentState::Issued { generation: issued } if *issued == generation)
            {
                return Err(
                    "ExternalStorageService reset projection is stale or already attached"
                        .to_owned(),
                );
            }
        }
        if !sink.attachment_receipt_is_current(storage_attachment) {
            return Err("Storage supplied a stale ExternalStorageService reset sink".to_owned());
        }
        let mut state = lock_unpoisoned(&self.state);
        if !matches!(&state.attachment, ResetAttachmentState::Issued { generation: issued } if *issued == generation)
        {
            return Err(
                "ExternalStorageService reset projection changed during sink attachment".to_owned(),
            );
        }
        state.attachment = ResetAttachmentState::Attached(AttachedResetTransport {
            generation,
            sink,
            storage_attachment,
        });
        Ok(NativeExternalStorageServiceResetAttachmentReceipt { generation })
    }

    fn abandon_reset_projection(&self, generation: u64) {
        let mut state = lock_unpoisoned(&self.state);
        if matches!(&state.attachment, ResetAttachmentState::Issued { generation: issued } if *issued == generation)
        {
            state.attachment = ResetAttachmentState::Unissued;
        }
    }

    fn require_current_attachment(
        &self,
        receipt: &NativeExternalStorageServiceResetAttachmentReceipt,
    ) -> Result<AttachedResetTransport, String> {
        let transport = self
            .attached_transport(receipt.generation)
            .ok_or_else(|| "ExternalStorageService reset attachment is not installed".to_owned())?;
        if !transport
            .sink
            .attachment_receipt_is_current(transport.storage_attachment)
        {
            return Err("ExternalStorageService reset attachment is no longer current".to_owned());
        }
        Ok(transport)
    }

    fn attached_transport(&self, generation: u64) -> Option<AttachedResetTransport> {
        let state = lock_unpoisoned(&self.state);
        self.attached_transport_locked(&state, generation)
    }

    fn attached_transport_locked(
        &self,
        state: &NativeExternalStorageServiceRouteState,
        generation: u64,
    ) -> Option<AttachedResetTransport> {
        match &state.attachment {
            ResetAttachmentState::Attached(transport) if transport.generation == generation => {
                Some(transport.clone())
            }
            _ => None,
        }
    }

    fn require_attached_generation_locked(
        &self,
        state: &NativeExternalStorageServiceRouteState,
        generation: u64,
    ) -> Result<(), String> {
        self.attached_transport_locked(state, generation)
            .map(|_| ())
            .ok_or_else(|| "ExternalStorageService reset attachment is stale".to_owned())
    }

    fn system_server_caller(&self, service_user_id: u32) -> Result<ServiceCaller, String> {
        let user_id = i32::try_from(service_user_id).map_err(|_| {
            format!("ExternalStorageService service user {service_user_id} exceeds Android range")
        })?;
        Ok(ServiceCaller {
            pid: self.service_pid,
            uid: SYSTEM_UID,
            process: Some(ProcessKey::new(SYSTEM_PROCESS_NAME, SYSTEM_UID)),
            package_name: FRAMEWORK_PACKAGE_NAME.to_owned(),
            user_id,
            system: true,
        })
    }

    fn binding_exists(&self, receipt: &NativeExternalStorageServiceBindingReceipt) -> bool {
        let state = lock_unpoisoned(&self.state);
        state
            .connections
            .get(&receipt.connection_user_id)
            .map_or(false, |connection| {
                connection.callback_generation == receipt.callback_generation
                    && matches!(
                        &state.attachment,
                        ResetAttachmentState::Attached(transport)
                            if transport.generation == receipt.attachment_generation
                    )
            })
    }

    fn remove_binding_for_receipt(
        &self,
        receipt: &NativeExternalStorageServiceBindingReceipt,
    ) -> Option<RemovedExternalStorageServiceConnection> {
        let mut state = lock_unpoisoned(&self.state);
        let transport = self.attached_transport_locked(&state, receipt.attachment_generation)?;
        let matches = state
            .connections
            .get(&receipt.connection_user_id)
            .map_or(false, |connection| {
                connection.callback_generation == receipt.callback_generation
            });
        if !matches {
            return None;
        }
        let connection = state.connections.remove(&receipt.connection_user_id)?;
        Some(RemovedExternalStorageServiceConnection {
            connection_user_id: receipt.connection_user_id,
            callback_generation: receipt.callback_generation,
            dispatcher: connection.dispatcher,
            transport,
            storage_receipt: connection.storage_receipt,
        })
    }

    fn remove_binding_for_callback(
        &self,
        connection_user_id: u32,
        callback_generation: u64,
        component: &ComponentName,
    ) -> Option<RemovedExternalStorageServiceConnection> {
        let mut state = lock_unpoisoned(&self.state);
        let attachment_generation = match &state.attachment {
            ResetAttachmentState::Attached(transport) => transport.generation,
            _ => return None,
        };
        let transport = self.attached_transport_locked(&state, attachment_generation)?;
        let matches = state
            .connections
            .get(&connection_user_id)
            .map_or(false, |connection| {
                connection.callback_generation == callback_generation
            });
        if !matches {
            return None;
        }
        let connection = state.connections.remove(&connection_user_id)?;
        if connection.component != *component {
            log::error!(
                "ExternalStorageService callback component {} does not match bound component {}",
                component,
                connection.component
            );
        }
        Some(RemovedExternalStorageServiceConnection {
            connection_user_id,
            callback_generation,
            dispatcher: connection.dispatcher,
            transport,
            storage_receipt: connection.storage_receipt,
        })
    }

    fn release_removed_binding(
        &self,
        removed: Option<RemovedExternalStorageServiceConnection>,
        invalidate_storage_lease: bool,
    ) -> Result<(), String> {
        let Some(removed) = removed else {
            return Ok(());
        };
        let cancel_result = removed
            .transport
            .sink
            .binding_closed(removed.connection_user_id, removed.callback_generation);
        removed.dispatcher.forget();
        let unbind_result = self.unbind_dispatcher(&removed.dispatcher);
        let invalidate_result = if invalidate_storage_lease {
            removed.storage_receipt.map_or(Ok(()), |receipt| {
                removed
                    .transport
                    .sink
                    .service_disconnected(receipt)
                    .and_then(|invalidated| {
                        invalidated.then_some(()).ok_or_else(|| {
                            "ExternalStorageService lease was already stale during unbind"
                                .to_owned()
                        })
                    })
                    .map_err(|error| {
                        format!("invalidating ExternalStorageService lease after unbind: {error}")
                    })
            })
        } else {
            Ok(())
        };
        match (unbind_result, cancel_result.and(invalidate_result)) {
            (Ok(true), Ok(())) => Ok(()),
            (Ok(false), Ok(())) => Err(
                "ActiveServices had no matching ExternalStorageService connection to unbind"
                    .to_owned(),
            ),
            (Ok(true), Err(invalidation)) => Err(invalidation),
            (Ok(false), Err(invalidation)) => Err(format!(
                "ActiveServices lost ExternalStorageService connection before unbind; {invalidation}"
            )),
            (Err(unbind), Ok(())) => Err(unbind),
            (Err(unbind), Err(invalidation)) => Err(format!(
                "{unbind}; {invalidation}"
            )),
        }
    }

    fn unbind_dispatcher(
        &self,
        dispatcher: &NativeExecutorServiceConnectionDispatcher,
    ) -> Result<bool, String> {
        let _identity = BinderCallingIdentity::clear();
        self.services
            .unbind_service(&dispatcher.as_binder())
            .map_err(|error| {
                format!("ActiveServices ExternalStorageService unbind failed: {error}")
            })
    }

    fn on_service_connected(
        &self,
        connection_user_id: u32,
        callback_generation: u64,
        component: &ComponentName,
        endpoint: &SpIBinder,
    ) {
        let (transport, expected_component) = {
            let state = lock_unpoisoned(&self.state);
            let transport = match &state.attachment {
                ResetAttachmentState::Attached(transport) => transport.clone(),
                _ => return,
            };
            let Some(connection) = state.connections.get(&connection_user_id) else {
                return;
            };
            if connection.callback_generation != callback_generation {
                return;
            }
            (transport, connection.component.clone())
        };
        if component != &expected_component
            || !transport
                .sink
                .attachment_receipt_is_current(transport.storage_attachment)
        {
            let cleanup = self.remove_binding_for_callback(
                connection_user_id,
                callback_generation,
                component,
            );
            if let Err(error) = self.release_removed_binding(cleanup, false) {
                log::error!("releasing invalid ExternalStorageService connection: {error}");
            }
            return;
        }

        let storage_receipt = match transport.sink.service_connected(
            ExternalStorageServiceConnectionRequest {
                connection_user_id,
                connection_callback_generation: callback_generation,
                endpoint: endpoint.clone(),
            },
        ) {
            Ok(receipt) => receipt,
            Err(error) => {
                let cleanup = self.remove_binding_for_callback(
                    connection_user_id,
                    callback_generation,
                    component,
                );
                if let Err(cleanup_error) = self.release_removed_binding(cleanup, false) {
                    log::error!(
                        "ExternalStorageService endpoint was rejected: {error}; cleanup failed: {cleanup_error}"
                    );
                } else {
                    log::error!("ExternalStorageService endpoint was rejected: {error}");
                }
                return;
            }
        };

        let stored = {
            let mut state = lock_unpoisoned(&self.state);
            match state.connections.get_mut(&connection_user_id) {
                Some(connection)
                    if connection.callback_generation == callback_generation
                        && connection.component == *component
                        && connection.storage_receipt.is_none() =>
                {
                    connection.storage_receipt = Some(storage_receipt);
                    true
                }
                _ => false,
            }
        };
        if !stored {
            let _ = transport.sink.service_disconnected(storage_receipt);
            let cleanup = self.remove_binding_for_callback(
                connection_user_id,
                callback_generation,
                component,
            );
            if let Err(error) = self.release_removed_binding(cleanup, false) {
                log::error!("releasing stale ExternalStorageService connection: {error}");
            }
        }
    }

    fn on_service_connection_lost(
        &self,
        connection_user_id: u32,
        callback_generation: u64,
        component: &ComponentName,
    ) -> Result<(), CallbackFailure> {
        let transport = {
            let state = lock_unpoisoned(&self.state);
            let generation = match &state.attachment {
                ResetAttachmentState::Attached(transport) => transport.generation,
                _ => return Ok(()),
            };
            let matches = state.connections.get(&connection_user_id).map_or(false, |connection|
                connection.callback_generation == callback_generation && connection.component == *component);
            if !matches { return Ok(()); }
            self.attached_transport_locked(&state, generation)
                .ok_or_else(|| reset_close_boundary("ExternalStorageService callback attachment changed".to_owned()))?
        };
        // SAME original callback Handler; Storage ActiveConnection.close owns cancellation and
        // calls the matching AMS unbind below, then resetUserSessions posts H_RESET if needed.
        transport.sink.binding_disconnected(connection_user_id, callback_generation)
    }

    fn on_null_binding(
        &self,
        connection_user_id: u32,
        callback_generation: u64,
        component: &ComponentName,
    ) {
        // API-34 StorageUserConnection logs a WTF for a deliberately null binding but does not
        // call ActiveConnection.close() from this callback. Retain the exact pending Context
        // binding so its eventual explicit close/unbind remains the only removal path. Because
        // it has no Storage endpoint receipt, every endpoint/currentness operation fails closed.
        let matches = {
            let state = lock_unpoisoned(&self.state);
            state
                .connections
                .get(&connection_user_id)
                .map_or(false, |connection| {
                    connection.callback_generation == callback_generation
                        && connection.component == *component
                        && connection.storage_receipt.is_none()
                })
        };
        if matches {
            log::error!(
                "ExternalStorageService {} returned a null binding for connection user {}",
                component,
                connection_user_id
            );
        }
    }

    fn close_connection_for_reset(
        &self,
        attachment_generation: u64,
        request: ExternalStorageServiceCloseConnectionRequest,
    ) -> Result<(), CallbackFailure> {
        if request.connection_callback_generation == Some(0)
            || i32::try_from(request.connection_user_id).is_err()
        {
            return Err(reset_close_boundary("ExternalStorageService reset close has an invalid request".to_owned()));
        }
        let removed = {
            let mut state = lock_unpoisoned(&self.state);
            let transport = self
                .attached_transport_locked(&state, attachment_generation)
                .ok_or_else(|| reset_close_boundary("ExternalStorageService reset closer is stale".to_owned()))?;
            let Some(connection) = state.connections.get(&request.connection_user_id) else {
                // A failed bind/previous close has no ServiceConnection left to unbind.
                // Do not replace a newer pending binding with an old reset request.
                if state.last_callback_generations.get(&request.connection_user_id)
                    .map_or(false, |last| request.connection_callback_generation
                        .map_or(false, |generation| *last > generation)) {
                    return Err(reset_close_boundary("ExternalStorageService reset close names an older binding".to_owned()));
                }
                return Ok(());
            };
            if Some(connection.callback_generation) != request.connection_callback_generation {
                return Err(reset_close_boundary("ExternalStorageService reset close receipt is stale".to_owned()));
            }
            let connection = state
                .connections
                .remove(&request.connection_user_id)
                .ok_or_else(|| {
                    reset_close_boundary("ExternalStorageService connection disappeared while closing".to_owned())
                })?;
            RemovedExternalStorageServiceConnection {
                    connection_user_id: request.connection_user_id,
                    callback_generation: connection.callback_generation,
                    dispatcher: connection.dispatcher,
                    transport,
                    // ActiveConnection already cancelled its own future/operations. Its old
                    // endpoint is deliberately not a readiness dependency of close/reset.
                    storage_receipt: None,
                }
        };
        // Original close has already null-ed its ServiceConnection/future. Unbind is attempted
        // even when onServiceConnected never ran; a stopped user's unbind failure is logged.
        removed.transport.sink.binding_closed(removed.connection_user_id, removed.callback_generation)
            .map_err(reset_close_boundary)?;
        removed.dispatcher.forget();
        let result = {
            let _identity = BinderCallingIdentity::clear();
            self.services.unbind_service(&removed.dispatcher.as_binder())
        };
        if let Err(error) = result {
            let original = error.into_callback_failure();
            if !native_framework::native_throwable_sdk::is_exception(&original) {
                return Err(original);
            }
            let readout = native_framework::native_throwable_sdk::borrowed_readout(&original)
                .ok_or_else(|| original.clone())?;
            unsafe { native_framework::native_log_output::write_exception_utf16(
                native_framework::native_log_output::SYSTEM, 5,
                &"StorageUserConnection".to_utf16_vec(),
                &"Failed to unbind service".to_utf16_vec(), readout)
            }.map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
        }
        Ok(())
    }

    fn execute_reset_failure_kill(
        &self,
        target: ExternalStorageServiceKillTarget,
    ) {
        let user_id = match i32::try_from(target.service_user_id) {
            Ok(user_id) => user_id,
            Err(_) => {
                log::error!(
                    "ExternalStorageService reset-failure kill user {} exceeds Android range",
                    target.service_user_id
                );
                return;
            }
        };
        let kill_result = {
            // `KILL_APPLICATION_MSG` runs on AMS's MainHandler after the Binder transaction has
            // returned. Retain that system-server identity boundary around the existing lifecycle
            // fan-out rather than inheriting a caller from a reposted callback.
            let _identity = BinderCallingIdentity::clear();
            self.lifecycle.force_stop_package(
                Some(&target.package_name),
                Some(target.package_app_id),
                user_id,
                true,
                false,
                false,
                STORAGE_SESSION_CONTROLLER_RESET_REASON,
            )
        };
        if let Err(error) = kill_result {
            log::error!("ExternalStorageService reset-failure kill failed: {error}");
        }
    }
}

struct ExternalStorageServiceKillTarget {
    package_name: String,
    package_app_id: u32,
    service_user_id: u32,
}

struct NativeExternalStorageServiceCloser {
    route: Weak<NativeExternalStorageServiceActiveServicesRoute>,
    generation: u64,
}

impl ExternalStorageServiceConnectionCloser for NativeExternalStorageServiceCloser {
    fn close_connection(
        &self,
        request: ExternalStorageServiceCloseConnectionRequest,
    ) -> Result<(), CallbackFailure> {
        let route = self
            .route
            .upgrade()
            .ok_or_else(|| reset_close_boundary("AMS ExternalStorageService route is unavailable".to_owned()))?;
        route.close_connection_for_reset(self.generation, request)
    }
}

struct ExternalStorageServiceConnectionCallbacks {
    route: Weak<NativeExternalStorageServiceActiveServicesRoute>,
    connection_user_id: u32,
    callback_generation: u64,
}

impl NativeServiceConnectionCallbacks for ExternalStorageServiceConnectionCallbacks {
    fn on_service_connected(
        &self,
        component: &ComponentName,
        endpoint: &SpIBinder,
    ) -> Result<(), String> {
        if let Some(route) = self.route.upgrade() {
            route.on_service_connected(
                self.connection_user_id,
                self.callback_generation,
                component,
                endpoint,
            );
        }
        Ok(())
    }

    fn on_service_disconnected(&self, component: &ComponentName) -> Result<(), String> {
        self.on_service_disconnected_typed(component).map_err(|failure| failure.to_string())
    }

    fn on_binding_died(&self, component: &ComponentName) -> Result<(), String> {
        self.on_binding_died_typed(component).map_err(|failure| failure.to_string())
    }

    fn on_service_disconnected_typed(&self, component: &ComponentName) -> Result<(), CallbackFailure> {
        if let Some(route) = self.route.upgrade() {
            return route.on_service_connection_lost(self.connection_user_id,
                self.callback_generation, component);
        }
        Ok(())
    }

    fn on_binding_died_typed(&self, component: &ComponentName) -> Result<(), CallbackFailure> {
        self.on_service_disconnected_typed(component)
    }

    fn on_null_binding(&self, component: &ComponentName) -> Result<(), String> {
        if let Some(route) = self.route.upgrade() {
            route.on_null_binding(self.connection_user_id, self.callback_generation, component);
        }
        Ok(())
    }
}

fn validate_binding_request(
    request: &NativeExternalStorageServiceBindingRequest,
) -> Result<(), String> {
    if i32::try_from(request.connection_user_id).is_err()
        || i32::try_from(request.service_user_id).is_err()
    {
        return Err("ExternalStorageService binding user exceeds Android range".to_owned());
    }
    if request.connection_user_id != request.service_user_id {
        return Err(
            "ExternalStorageService bind user does not match StorageUserConnection user".to_owned(),
        );
    }
    if request.component.package_name().is_empty() || request.component.class_name().is_empty() {
        return Err("ExternalStorageService binding requires an explicit component".to_owned());
    }
    if request.resolution_action != EXTERNAL_STORAGE_SERVICE_INTERFACE {
        return Err(format!(
            "ExternalStorageService resolution action {:?} is invalid",
            request.resolution_action
        ));
    }
    if request.service_permission != EXTERNAL_STORAGE_SERVICE_BIND_PERMISSION {
        return Err(format!(
            "ExternalStorageService component {} lacks required permission {}",
            request.component, EXTERNAL_STORAGE_SERVICE_BIND_PERMISSION
        ));
    }
    if request.binding_flags != EXTERNAL_STORAGE_SERVICE_BIND_FLAGS {
        return Err(format!(
            "ExternalStorageService binding flags {:#x} do not equal the API-34 required flags",
            request.binding_flags
        ));
    }
    if request.package_name.is_empty() || request.package_name != request.component.package_name() {
        return Err(
            "ExternalStorageService package facts do not match the explicit component".to_owned(),
        );
    }
    if request.package_app_id >= PER_USER_RANGE {
        return Err(format!(
            "ExternalStorageService app ID {} is outside Android's appId range",
            request.package_app_id
        ));
    }
    Ok(())
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
