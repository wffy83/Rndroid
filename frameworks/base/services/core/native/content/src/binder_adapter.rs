// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ContentService server Binder adapter and observer identity leases.

use binder::{Interface, SpIBinder, Strong};
use native_framework::native_binder_process::BinderTransactionContext;
use native_framework::native_content_adapter::{next_adapter_id, uri_from_wire, uri_to_wire};
use native_framework::native_content_aidl::aidl::android::content::nativecontent::INativeContentObserver::INativeContentObserver;
use native_framework::native_content_aidl::aidl::android::content::nativecontent::INativeContentService::INativeContentService;
use native_framework::native_content_aidl::aidl::android::content::nativecontent::NativeContentUri::NativeContentUri as WireUri;
use native_framework::native_content_runtime::{ContentError, ContentUri};
use native_framework::native_content_runtime::binder_error::content_status;
use super::{ContentCaller, ContentObserverCallback as ServiceObserverCallback, NativeContentService};
use super::sync_lifecycle::ContentSyncTarget;
use native_framework::native_content_runtime::sync_types;
use native_framework::native_content_aidl::aidl::android::content::nativecontent::{
    NativeSyncAccount::NativeSyncAccount as WireAccount,
    NativeSyncExtra::NativeSyncExtra as WireExtra,
    NativeSyncRequest::NativeSyncRequest as WireRequest,
    NativeContentStringUtf16::NativeContentStringUtf16 as WireText};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

struct BinderServiceObserver {
    id: u64,
    /// One Object-style identity hash of this retained server observer, not its trait vtable,
    /// callback address, temporary Strong wrapper or monotonically allocated transport ID.
    identity_hash: i32,
    proxy: Strong<dyn INativeContentObserver>,
}

impl ServiceObserverCallback for BinderServiceObserver {
    fn observer_id(&self) -> u64 {
        self.id
    }

    fn observer_identity_hash(&self) -> i32 {
        self.identity_hash
    }

    fn on_change(
        &self,
        self_change: bool,
        uris: Vec<ContentUri>,
        flags: u32,
        user_id: i32,
    ) -> Result<(), ContentError> {
        let flags = flags as i32;
        self.proxy
            .r#onChange(
                self_change,
                &uris.iter().map(uri_to_wire).collect::<Vec<_>>(),
                flags,
                user_id,
            )
            .map_err(native_framework::native_content_runtime::binder_error::observer_error)
    }
}

struct ServerObserverEntry {
    binder: binder::WpIBinder,
    observer: Weak<dyn ServiceObserverCallback>,
}

#[derive(Default)]
/// ContentService's weak Binder-to-observer identity registry, shared with its death consumer.
pub struct ServerObserverRegistry {
    entries: Mutex<BTreeMap<u64, ServerObserverEntry>>,
}

impl ServerObserverRegistry {
    fn import(
        &self,
        proxy: &Strong<dyn INativeContentObserver>,
    ) -> Result<Arc<dyn ServiceObserverCallback>, ContentError> {
        let binder = proxy.as_binder();
        let mut entries = lock_unpoisoned(&self.entries);
        entries.retain(|_, entry| entry.observer.strong_count() != 0);
        for entry in entries.values() {
            if entry
                .binder
                .promote()
                .map_or(false, |existing| existing == binder)
            {
                return entry.observer.upgrade().ok_or_else(|| {
                    ContentError::Operation("stale server observer entry".to_owned())
                });
            }
        }
        let id = next_adapter_id("observer")?;
        extern "C" { fn arc4random() -> u32; }
        // Assign once to the original observer object. Repeated imports retain this object's
        // same hash/equality, and ArrayMap ordering is not silently changed to registration order.
        let identity_hash = (unsafe { arc4random() } & 0x7fff_ffff) as i32;
        let observer: Arc<dyn ServiceObserverCallback> = Arc::new(BinderServiceObserver {
            id,
            identity_hash,
            proxy: proxy.clone(),
        });
        let mut binder = binder;
        entries.insert(
            id,
            ServerObserverEntry {
                binder: binder.downgrade(),
                observer: Arc::downgrade(&observer),
            },
        );
        Ok(observer)
    }

    fn resolve(
        &self,
        proxy: &Strong<dyn INativeContentObserver>,
    ) -> Option<Arc<dyn ServiceObserverCallback>> {
        let binder = proxy.as_binder();
        lock_unpoisoned(&self.entries)
            .values()
            .find(|entry| {
                entry
                    .binder
                    .promote()
                    .map_or(false, |existing| existing == binder)
            })
            .and_then(|entry| entry.observer.upgrade())
    }

    /// Returns the same observer's asBinder object for ContentService's shared dispatcher.
    pub fn binder(&self, observer_id: u64) -> Result<SpIBinder, ContentError> {
        lock_unpoisoned(&self.entries)
            .get(&observer_id)
            .and_then(|entry| entry.binder.promote())
            .ok_or_else(|| ContentError::Operation("unknown ContentObserver Binder".to_owned()))
    }
}

struct NativeContentServiceBinder {
    service: NativeContentService,
    registry: Arc<ServerObserverRegistry>,
}

impl Interface for NativeContentServiceBinder {}

fn sync_caller(transaction: &BinderTransactionContext) -> ContentCaller {
    ContentCaller { pid: transaction.calling_pid(), uid: transaction.calling_uid(),
        package_name: String::new(), target_sdk: 34 }
}
fn sync_target(account: Option<&WireAccount>, authority: Option<&WireText>, user: i32)
    -> binder::Result<ContentSyncTarget> {
    Ok(ContentSyncTarget { account: account.map(sync_types::account_from_wire).transpose()
        .map_err(|error| content_status(ContentError::Original(error)))?,
        authority: authority.map(sync_types::string).transpose()
            .map_err(|error| content_status(ContentError::Original(error)))?.flatten(), user })
}
fn sync_extras(extras: Option<&[Option<WireExtra>]>) -> binder::Result<Option<native_framework::native_bundle::Bundle>> {
    extras.map(sync_types::extras_from_nullable_wire).transpose()
        .map_err(|error| content_status(ContentError::Original(error)))
}
fn sync_request(request: &WireRequest) -> binder::Result<sync_types::SyncRequest> {
    sync_types::SyncRequest::from_wire(request).map_err(|error| content_status(ContentError::Original(error)))
}

impl INativeContentService for NativeContentServiceBinder {
    fn r#requestSync(&self, account: Option<&WireAccount>, authority: Option<&WireText>,
        extras: Option<&[Option<WireExtra>]>, package: Option<&str>) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture(); let caller = sync_caller(&transaction);
        let target = sync_target(account, authority, (caller.uid / 100_000) as i32)?;
        self.service.request_sync(&caller, target.account, target.authority, sync_extras(extras)?,
            package.map(str::to_owned)).map_err(content_status)
    }
    fn r#syncAsUser(&self, request: &WireRequest, user: i32, package: Option<&str>) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.service.sync_as_user(&sync_caller(&transaction), sync_request(request)?, user,
            package.map(str::to_owned)).map_err(content_status)
    }
    fn r#cancelSyncAsUser(&self, account: Option<&WireAccount>, authority: Option<&WireText>, user: i32)
        -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.service.cancel_sync_as_user(&sync_caller(&transaction), sync_target(account, authority, user)?)
            .map_err(content_status)
    }
    fn r#cancelRequest(&self, request: &WireRequest) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.service.cancel_sync_request(&sync_caller(&transaction), sync_request(request)?)
            .map_err(content_status)
    }
    fn r#getSyncAutomaticallyAsUser(&self, account: Option<&WireAccount>, authority: Option<&WireText>, user: i32)
        -> binder::Result<bool> {
        let transaction = BinderTransactionContext::capture();
        self.service.get_sync_automatically(&sync_caller(&transaction), sync_target(account, authority, user)?)
            .map_err(content_status)
    }
    fn r#setSyncAutomaticallyAsUser(&self, account: Option<&WireAccount>, authority: Option<&WireText>, enabled: bool, user: i32)
        -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.service.set_sync_automatically(&sync_caller(&transaction), sync_target(account, authority, user)?, enabled)
            .map_err(content_status)
    }
    fn r#getIsSyncableAsUser(&self, account: Option<&WireAccount>, authority: Option<&WireText>, user: i32)
        -> binder::Result<i32> {
        let transaction = BinderTransactionContext::capture();
        self.service.get_is_syncable(&sync_caller(&transaction), sync_target(account, authority, user)?)
            .map_err(content_status)
    }
    fn r#setIsSyncableAsUser(&self, account: Option<&WireAccount>, authority: Option<&WireText>, syncable: i32, user: i32)
        -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.service.set_is_syncable(&sync_caller(&transaction), sync_target(account, authority, user)?, syncable)
            .map_err(content_status)
    }
    fn r#addPeriodicSync(&self, account: Option<&WireAccount>, authority: Option<&WireText>, extras: Option<&[Option<WireExtra>]>, period: i64)
        -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture(); let caller = sync_caller(&transaction);
        self.service.periodic_sync(&caller, sync_target(account, authority, (caller.uid / 100_000) as i32)?,
            sync_extras(extras)?, Some(period)).map_err(content_status)
    }
    fn r#removePeriodicSync(&self, account: Option<&WireAccount>, authority: Option<&WireText>, extras: Option<&[Option<WireExtra>]>)
        -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture(); let caller = sync_caller(&transaction);
        self.service.periodic_sync(&caller, sync_target(account, authority, (caller.uid / 100_000) as i32)?,
            sync_extras(extras)?, None).map_err(content_status)
    }
    fn r#getPeriodicSyncs(&self, account: Option<&WireAccount>, authority: Option<&WireText>) -> binder::Result<Vec<WireRequest>> {
        let transaction = BinderTransactionContext::capture(); let caller = sync_caller(&transaction);
        self.service.get_periodic_syncs(&caller, sync_target(account, authority, (caller.uid / 100_000) as i32)?)
            .map_err(content_status)?.iter().map(|request| request.to_wire()
                .map_err(|error| content_status(ContentError::Original(error)))).collect()
    }
    fn r#getSyncAdapterPackageAsUser(&self, account_type: &str, authority: &str,
        user_id: i32) -> binder::Result<Option<String>> {
        let transaction = BinderTransactionContext::capture();
        self.service.get_sync_adapter_package_as_user(&ContentCaller {
            pid: transaction.calling_pid(), uid: transaction.calling_uid(),
            package_name: String::new(), target_sdk: 0,
        }, account_type, authority, user_id).map_err(content_status)
    }
    fn r#registerContentObserver(
        &self,
        uri: &WireUri,
        notify_for_descendants: bool,
        observer: &Strong<dyn INativeContentObserver>,
        user_id: i32,
        target_sdk: i32,
    ) -> binder::Result<bool> {
        let transaction = BinderTransactionContext::capture();
        if native_framework::native_log_output::is_debug_loggable(c"NativeContentDiag") {
            native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
                "NativeContentDiag", &format!("DIAG receive owner=ContentService method=registerContentObserver aidl_slot=0 caller_pid={} caller_uid={} binder_transaction={} user={} descendants={} target_sdk={} authority=UNKNOWN_until_original_decode payload=REDACTED",
                    transaction.calling_pid(), transaction.calling_uid(),
                    native_framework::native_binder_process::is_directly_handling_transaction(),
                    user_id, notify_for_descendants, target_sdk));
        }
        let observer = self.registry.import(observer).map_err(|error| {
            native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
                "NativeContentDiag", "DIAG error owner=ContentService stage=observer-import payload=REDACTED");
            content_status(error)
        })?;
        let result = self.service
            .register_content_observer(
                &ContentCaller {
                    pid: transaction.calling_pid(),
                    uid: transaction.calling_uid(),
                    package_name: String::new(),
                    target_sdk,
                },
                &uri_from_wire(uri).map_err(|error| {
                    native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
                        "NativeContentDiag", "DIAG error owner=ContentService stage=uri-decode payload=REDACTED");
                    content_status(error)
                })?,
                notify_for_descendants,
                observer,
                user_id,
            )
            .map_err(|error| {
                native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
                    "NativeContentDiag", "DIAG error owner=ContentService stage=register-owner payload=REDACTED");
                content_status(error)
            });
        if user_id == 0
            && uri.encoded == "content://settings/secure/show_ime_with_hard_keyboard" {
            if result.is_err() || native_framework::native_log_output::is_debug_loggable(c"NativeStartupDiag") {
                native_framework::native_log_output::warning_record(
                    native_framework::native_log_output::SYSTEM, "NativeStartupDiag",
                    &format!("DIAG tail phase=ime.settings_observer.stub_body_return caller_pid={} caller_uid={} user={user_id} ok={} accepted={:?} payload=REDACTED",
                        transaction.calling_pid(), transaction.calling_uid(), result.is_ok(),
                        result.as_ref().ok().copied()));
            }
        }
        result
    }

    fn r#unregisterContentObserver(
        &self,
        observer: &Strong<dyn INativeContentObserver>,
    ) -> binder::Result<()> {
        // A non-null but unknown/already-unregistered Binder has no matching tree entries.
        // ContentService scans and returns normally; it does not throw an unknown-token error.
        let Some(observer) = self.registry.resolve(observer) else { return Ok(()); };
        self.service
            .unregister_content_observer(observer.observer_id())
            .map_err(content_status)
    }

    fn r#notifyChange(
        &self,
        uris: &[WireUri],
        observer: Option<&Strong<dyn INativeContentObserver>>,
        observer_wants_self_notifications: bool,
        flags: i32,
        user_id: i32,
        target_sdk: i32,
        calling_package: &str,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let calling_pid = transaction.calling_pid();
        let calling_uid = transaction.calling_uid();
        let requested_user_id = user_id;
        let flags = flags as u32;
        let uris = uris
            .iter()
            .map(uri_from_wire)
            .collect::<Result<Vec<_>, _>>()
            .map_err(content_status)?;
        let source = observer
            .map(|observer| self.registry.resolve(observer).ok_or_else(||
                ContentError::Operation("unknown ContentObserver Binder".to_owned())))
            .transpose()
            .map_err(content_status)?;
        let source_observer_id = source.as_ref().map(|observer| observer.observer_id());
        let caller = ContentCaller {
            pid: calling_pid,
            uid: calling_uid,
            package_name: calling_package.to_owned(),
            target_sdk,
        };
        self.service
            .notify_change(
                &caller,
                &uris,
                source_observer_id,
                observer_wants_self_notifications,
                flags,
                requested_user_id,
            )
            .map_err(content_status)
    }
}

/// Publishes the original ContentService Binder with the same observer registry lease.
pub fn export_content_service(
    service: NativeContentService,
    registry: &Arc<ServerObserverRegistry>,
) -> Strong<dyn INativeContentService> {
    native_framework::native_content_adapter::create_content_service_binder(
        Arc::new(NativeContentServiceBinder {
            service,
            registry: Arc::clone(registry),
        }),
    )
}
