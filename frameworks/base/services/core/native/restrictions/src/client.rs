// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Framework-side client for the owner-specific Restrictions Binder surface.
//!
//! This crate intentionally contains no fallback state: callers use the service registered by
//! the native system-server host.  Its cached proxy follows Binder death and does not replay an
//! in-flight request, matching Android's remote-exception behavior.

#![allow(missing_docs)]

// The client and service compile this owner-local typed adapter separately; each direction uses
// half of it, so the other half is intentionally retained for the counterpart crate.
#[allow(dead_code)]
mod wire;

use binder::{DeathRecipient, ExceptionCode, IBinder, Status, StatusCode, Strong};
use framework_permission_aidl::aidl::android::content::AttributionSourceState::AttributionSourceState;
use native_intent::{ComponentName, Intent};
use native_restrictions_service_aidl::aidl::com::android::server::restrictions::nativerestrictions::INativeRestrictions::INativeRestrictions;
use native_restrictions_service_aidl::aidl::com::android::server::restrictions::nativerestrictions::NativeRestrictionsLocalApprovalIntent::NativeRestrictionsLocalApprovalIntent as AidlLocalApprovalIntent;
use native_restrictions_state::{
    get_manifest_restrictions as load_manifest_restrictions, ApplicationRestrictions,
    PersistableRestrictions, RestrictionEntry, RestrictionsError, RestrictionsManifestSource,
    LOCAL_FLAG_FROM_SYSTEM, REQUEST_KEY_ID, RESPONSE_KEY_RESULT, RESTRICTIONS_SERVICE,
};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

struct ClientConnection {
    id: u64,
    service: Strong<dyn INativeRestrictions>,
    // The Binder wrapper unlinks this recipient when it is dropped while the remote endpoint
    // remains alive.  Local Binder objects deliberately never link to death.
    _death_recipient: Option<DeathRecipient>,
}

/// The connection replacement and Binder-death handoff are one owner-local state machine.
///
/// A remote Binder can die immediately after `linkToDeath` succeeds and before the client has
/// installed its strong proxy.  Retaining the pending/death markers makes that case a normal
/// `DEAD_OBJECT` result instead of publishing a stale proxy until a later unrelated call.
#[derive(Default)]
struct ClientConnectionState {
    connection: Option<ClientConnection>,
    pending_connection_ids: BTreeSet<u64>,
    deaths_before_install: BTreeSet<u64>,
}

struct ClientInner {
    service_name: Option<&'static str>,
    connection: Mutex<ClientConnectionState>,
    next_connection_id: AtomicU64,
}

fn lock_connection(inner: &ClientInner) -> MutexGuard<'_, ClientConnectionState> {
    inner
        .connection
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Native Framework projection of the public `RestrictionsManager` client.
#[derive(Clone)]
pub struct NativeRestrictionsClient {
    inner: Arc<ClientInner>,
    package_name: String,
    user_id: i32,
}

impl NativeRestrictionsClient {
    /// Wraps an injected local or remote endpoint.  Remote endpoints retain a Binder death
    /// recipient just like a service-manager connection, so endpoint death drops the strong
    /// proxy and its recipient promptly.  Because an injected client has no lookup name, a
    /// failed death-link is represented as an already-dead endpoint on the first call.
    pub fn new(
        service: Strong<dyn INativeRestrictions>,
        package_name: impl Into<String>,
        user_id: i32,
    ) -> Self {
        let client = Self {
            inner: Arc::new(ClientInner {
                service_name: None,
                connection: Mutex::new(ClientConnectionState::default()),
                next_connection_id: AtomicU64::new(1),
            }),
            package_name: package_name.into(),
            user_id,
        };
        // `new` intentionally mirrors the Java framework constructor's non-fallible shape.
        // A failed link means the supplied remote endpoint has already gone away; leave the
        // connection empty so the normal DEAD_OBJECT path releases it rather than retaining a
        // dead Strong reference indefinitely.
        let _ = client.install_connection(service);
        client
    }

    /// Creates a lazy service-manager client.  Resolution and restart recovery are shared by its
    /// clones, while application package and Context user identity remain immutable per client.
    pub fn connect(package_name: impl Into<String>, user_id: i32) -> Self {
        Self {
            inner: Arc::new(ClientInner {
                service_name: Some(RESTRICTIONS_SERVICE),
                connection: Mutex::new(ClientConnectionState::default()),
                next_connection_id: AtomicU64::new(1),
            }),
            package_name: package_name.into(),
            user_id,
        }
    }

    pub fn get_application_restrictions(&self) -> binder::Result<ApplicationRestrictions> {
        let restrictions =
            self.call(|service| service.r#getApplicationRestrictions(&self.package_name))?;
        wire::application_restrictions_from_aidl(&restrictions).map_err(illegal_state)
    }

    pub fn get_application_restrictions_per_admin(
        &self,
    ) -> binder::Result<Vec<ApplicationRestrictions>> {
        let restrictions = self.call(|service| {
            service.r#getApplicationRestrictionsPerAdminForUser(self.user_id, &self.package_name)
        })?;
        restrictions
            .iter()
            .map(|restriction| {
                wire::application_restrictions_from_aidl(restriction).map_err(illegal_state)
            })
            .collect()
    }

    pub fn has_restrictions_provider(&self) -> binder::Result<bool> {
        self.call(|service| service.r#hasRestrictionsProvider())
    }

    /// Mirrors public `RestrictionsManager.requestPermission` null checks before the Binder call.
    pub fn request_permission(
        &self,
        request_type: Option<&str>,
        request_id: Option<&str>,
        request: Option<&PersistableRestrictions>,
    ) -> binder::Result<()> {
        let request_type = require_non_null(request_type, "requestType cannot be null")?;
        let request_id = require_non_null(request_id, "requestId cannot be null")?;
        let request = require_non_null(request, "request cannot be null")?;
        let request = wire::persistable_restrictions_to_aidl(request).map_err(illegal_argument)?;
        self.call(|service| {
            service.r#requestPermission(&self.package_name, request_type, request_id, &request)
        })
    }

    /// Returns an explicit provider Activity intent plus the private local flag and attribution
    /// source hook required by `Intent.prepareToEnterProcess`.
    pub fn create_local_approval_intent(
        &self,
    ) -> binder::Result<Option<NativeLocalApprovalIntent>> {
        let result = self.call(|service| service.r#createLocalApprovalIntent())?;
        result.map(local_approval_intent_from_aidl).transpose()
    }

    /// Mirrors public `RestrictionsManager.notifyPermissionResponse` validation before Binder.
    pub fn notify_permission_response(
        &self,
        package_name: Option<&str>,
        response: Option<&PersistableRestrictions>,
    ) -> binder::Result<()> {
        let package_name = require_non_null(package_name, "packageName cannot be null")?;
        let response = require_non_null(response, "request cannot be null")?;
        if !response.contains_key(&Some(REQUEST_KEY_ID.to_owned())) {
            return Err(illegal_argument("REQUEST_KEY_ID must be specified"));
        }
        if !response.contains_key(&Some(RESPONSE_KEY_RESULT.to_owned())) {
            return Err(illegal_argument("RESPONSE_KEY_RESULT must be specified"));
        }
        let response =
            wire::persistable_restrictions_to_aidl(response).map_err(illegal_argument)?;
        self.call(|service| service.r#notifyPermissionResponse(package_name, &response))
    }

    /// `RestrictionsManager.getManifestRestrictions`: Package/Resources resolves XML and this
    /// owner applies the formal RestrictionEntry conversion semantics locally.
    pub fn get_manifest_restrictions(
        &self,
        package_name: &str,
        source: &dyn RestrictionsManifestSource,
    ) -> Result<Option<Vec<RestrictionEntry>>, RestrictionsError> {
        load_manifest_restrictions(source, package_name)
    }

    fn service(&self) -> binder::Result<Strong<dyn INativeRestrictions>> {
        if let Some(connection) = lock_connection(&self.inner).connection.as_ref() {
            return Ok(connection.service.clone());
        }
        let Some(service_name) = self.inner.service_name else {
            return Err(StatusCode::DEAD_OBJECT.into());
        };
        let service = binder::get_interface::<dyn INativeRestrictions>(service_name)?;
        self.install_connection(service)
    }

    fn install_connection(
        &self,
        service: Strong<dyn INativeRestrictions>,
    ) -> binder::Result<Strong<dyn INativeRestrictions>> {
        if let Some(connection) = lock_connection(&self.inner).connection.as_ref() {
            return Ok(connection.service.clone());
        }
        let id = self
            .inner
            .next_connection_id
            .fetch_add(1, Ordering::Relaxed);
        let mut binder = service.as_binder();
        let remote = binder.is_remote();
        let death_recipient = if remote {
            // Enter the pending interval before linkToDeath. Binder may synchronously invoke the
            // recipient during link, or another Binder thread may observe the remote death before
            // this thread can retain `service` in the active slot.
            lock_connection(&self.inner)
                .pending_connection_ids
                .insert(id);
            let weak = Arc::downgrade(&self.inner);
            let mut recipient = DeathRecipient::new(move || {
                let Some(inner) = weak.upgrade() else {
                    return;
                };
                let mut connections = lock_connection(&inner);
                if connections
                    .connection
                    .as_ref()
                    .map(|connection| connection.id)
                    == Some(id)
                {
                    connections.connection.take();
                } else if connections.pending_connection_ids.contains(&id) {
                    connections.deaths_before_install.insert(id);
                }
            });
            if let Err(error) = binder.link_to_death(&mut recipient) {
                let mut connections = lock_connection(&self.inner);
                connections.pending_connection_ids.remove(&id);
                connections.deaths_before_install.remove(&id);
                if let Some(connection) = connections.connection.as_ref() {
                    return Ok(connection.service.clone());
                }
                return Err(error.into());
            }
            Some(recipient)
        } else {
            None
        };

        let mut connections = lock_connection(&self.inner);
        if let Some(existing) = connections
            .connection
            .as_ref()
            .map(|connection| connection.service.clone())
        {
            if remote {
                connections.pending_connection_ids.remove(&id);
                connections.deaths_before_install.remove(&id);
            }
            drop(connections);
            if let Some(mut death_recipient) = death_recipient {
                let _ = binder.unlink_to_death(&mut death_recipient);
            }
            return Ok(existing);
        }
        if remote {
            connections.pending_connection_ids.remove(&id);
            if connections.deaths_before_install.remove(&id) {
                drop(connections);
                if let Some(mut death_recipient) = death_recipient {
                    let _ = binder.unlink_to_death(&mut death_recipient);
                }
                return Err(StatusCode::DEAD_OBJECT.into());
            }
        }
        connections.connection = Some(ClientConnection {
            id,
            service: service.clone(),
            _death_recipient: death_recipient,
        });
        Ok(service)
    }

    fn call<T>(
        &self,
        operation: impl FnOnce(&Strong<dyn INativeRestrictions>) -> binder::Result<T>,
    ) -> binder::Result<T> {
        let service = self.service()?;
        let result = operation(&service);
        if result.as_ref().err().map_or(false, |status| {
            status.transaction_error() == StatusCode::DEAD_OBJECT
        }) {
            let mut connection = lock_connection(&self.inner);
            if connection
                .connection
                .as_ref()
                .map_or(false, |connection| connection.service == service)
            {
                connection.connection.take();
            }
        }
        result
    }
}

/// Typed representation of the service's locally prepared approval Activity Intent.
pub struct NativeLocalApprovalIntent {
    pub intent: Intent,
    pub local_flags: u32,
}

impl NativeLocalApprovalIntent {
    /// Carries the exact `LOCAL_FLAG_FROM_SYSTEM` and caller attribution facts into the native
    /// Framework Intent execution owner without treating those private fields as public flags.
    pub fn prepare_to_enter_process(
        self,
        attribution_source: &AttributionSourceState,
    ) -> PreparedNativeLocalApprovalIntent<'_> {
        PreparedNativeLocalApprovalIntent {
            intent: self.intent,
            local_flags: self.local_flags,
            attribution_source,
        }
    }
}

/// Handoff object for the real native Framework Intent execution path.
pub struct PreparedNativeLocalApprovalIntent<'a> {
    pub intent: Intent,
    pub local_flags: u32,
    pub attribution_source: &'a AttributionSourceState,
}

fn local_approval_intent_from_aidl(
    local_intent: AidlLocalApprovalIntent,
) -> binder::Result<NativeLocalApprovalIntent> {
    let component = ComponentName::new(
        local_intent.r#component.r#packageName,
        local_intent.r#component.r#className,
    );
    let mut intent = Intent::with_action(local_intent.r#action);
    intent.package_name = Some(local_intent.r#packageName);
    intent.component = Some(component);
    Ok(NativeLocalApprovalIntent {
        intent,
        local_flags: LOCAL_FLAG_FROM_SYSTEM,
    })
}

fn require_non_null<'a, T: ?Sized>(value: Option<&'a T>, message: &str) -> binder::Result<&'a T> {
    value.ok_or_else(|| {
        Status::new_exception_str(ExceptionCode::NULL_POINTER, Some(message.to_owned()))
    })
}

fn illegal_argument(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message.into()))
}

fn illegal_state(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.into()))
}
