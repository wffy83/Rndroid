// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ContactsIndexerManagerService's original provider discovery, receiver and
//! LocalService registration. No CP2 query or filesystem recovery occurs here.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{startup::ContactsIndexerUserInstance, ContactsIndexerConfig};
use crate::module::{is_runtime_exception, log_failure};
use native_framework::{
    native_activity_thread_runtime::{
        platform_receiver_in_context, BroadcastDelivery, BroadcastPendingResult,
        NativeBroadcastReceiver, NativeBroadcastReceiverObject, ReceiverCallbackError,
        ReceiverRegistrationSpec,
    },
    native_context_impl::NativeApplicationContext,
    native_intent::{DataPattern, IntentFilter, PatternKind},
    native_monitor_client::Monitor,
};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, Weak};
type Result<T> = std::result::Result<T, CallbackFailure>;
const TAG: &str = "ContactsIndexerManagerS";
const PACKAGE_CHANGED: &str = "android.intent.action.PACKAGE_CHANGED";
const DATA_CLEARED: &str = "android.intent.action.PACKAGE_DATA_CLEARED";
fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
/// Original LocalManagerRegistry.addManager at onStart. Main supplies the
/// direct typed call to its one services.jar map; nothing is prefetched.
pub type ContactsLocalRegister =
    Arc<dyn Fn(Arc<ContactsIndexerLocalService>) -> Result<()> + Send + Sync>;
struct Fields {
    context: NativeApplicationContext,
    config: ContactsIndexerConfig,
    // Original SparseArray's monitor spans creation/put/start and delete/shutdown.
    users: Mutex<Vec<(i32, Arc<ContactsIndexerUserInstance>)>>,
    users_monitor: Monitor,
    provider_package: Mutex<Option<String>>,
}
/// Original service allocation; its resident LocalService has only an inward edge.
pub struct ContactsIndexerManagerService {
    fields: Arc<Fields>,
    local: Arc<ContactsIndexerLocalService>,
}
struct LocalFields {
    _manager: Weak<Fields>,
}
/// Same original LocalService. Escaping Registry views root the original Fields,
/// while the containing service's resident view has no strong backedge.
pub struct ContactsIndexerLocalService {
    fields: Arc<LocalFields>,
    _outward: Option<Arc<Fields>>,
}
impl ContactsIndexerManagerService {
    /// Original field construction, with no Provider lookup or observer publication.
    pub fn new(context: NativeApplicationContext, config: ContactsIndexerConfig) -> Arc<Self> {
        let fields = Arc::new(Fields {
            context,
            config,
            users: Mutex::new(Vec::new()),
            users_monitor: Monitor::new(),
            provider_package: Mutex::new(None),
        });
        Arc::new(Self {
            local: Arc::new(ContactsIndexerLocalService {
                fields: Arc::new(LocalFields {
                    _manager: Arc::downgrade(&fields),
                }),
                _outward: None,
            }),
            fields,
        })
    }
    /// Exact queryContentProviders(null,0,flags0), authority-first match/fallback,
    /// all-user receiver and same typed Registry registration, in original order.
    pub fn on_start(&self, register: &ContactsLocalRegister) -> Result<()> {
        let pm = self
            .fields
            .context
            .package_manager()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let providers = pm.query_content_providers(None, 0, 0)?;
        let package = providers
            .into_iter()
            .find(|provider| provider.authority.as_deref() == Some("com.android.contacts"))
            .map(|provider| provider.packageName)
            .unwrap_or_else(|| "com.android.providers.contacts".to_owned());
        *lock(&self.fields.provider_package) = Some(package.clone());
        let mut filter = IntentFilter::default();
        filter.add_action(PACKAGE_CHANGED);
        filter.add_action(DATA_CLEARED);
        filter.add_data_scheme("package");
        filter.scheme_specific_parts.push(DataPattern {
            kind: PatternKind::Literal,
            value: package,
        });
        let class = "com.android.server.appsearch.contactsindexer.ContactsIndexerManagerService$ContactsProviderChangedReceiver";
        let object = NativeBroadcastReceiverObject::new_with_class(
            class,
            Box::new(ProviderChangedReceiver(self.fields.clone())),
        );
        let receiver = platform_receiver_in_context(&self.fields.context, &object, None)?;
        receiver
            .register_filter(ReceiverRegistrationSpec {
                filter,
                package_name: self.fields.context.package_name(),
                feature_id: self.fields.context.attribution_tag().map(str::to_owned),
                receiver_id: Some(format!("{class}@{}", object.identity_hash_code())),
                required_permission: None,
                user_id: -1,
                flags: 0,
            })
            .map_err(|error| error.into_callback_failure())?;
        // Accepted receiver is owned by LoadedApk/AMS even if addManager throws.
        register(Arc::new(ContactsIndexerLocalService {
            fields: self.local.fields.clone(),
            _outward: Some(self.fields.clone()),
        }))
    }
    /// Original sparse-array critical section and map-put-before-startAsync.
    pub fn on_user_unlocking(&self, user: i32) -> Result<()> {
        let result = (|| {
            let _monitor = self.fields.users_monitor.enter();
            let existing = lock(&self.fields.users)
                .iter()
                .find(|(id, _)| *id == user)
                .map(|(_, value)| value.clone());
            let instance = match existing {
                Some(value) => value,
                None => {
                    let context = self.fields.context.create_context_as_user(user, 0)?;
                    let directory = crate::environment::appsearch_directory(user)?
                        .child(Some(&"contacts".to_utf16_vec()))
                        .map_err(|error| crate::environment::operation_error(error.into()))?;
                    let instance = ContactsIndexerUserInstance::create(
                        context,
                        directory,
                        self.fields.config.clone(),
                    )?;
                    let mut users = lock(&self.fields.users);
                    // An original reentrant constructor call may have inserted
                    // this key. SparseArray.put replaces that entry, not panic.
                    match users.binary_search_by_key(&user, |(id, _)| *id) {
                        Ok(index) => users[index].1 = instance.clone(),
                        Err(index) => users.insert(index, (user, instance.clone())),
                    }
                    instance
                }
            };
            instance.start_async()
        })();
        match result {
            Err(error) if is_runtime_exception(&error) => log_wtf(
                "ContactsIndexerManagerService.onUserUnlocking() failed ",
                &error,
            ),
            result => result,
        }
    }
    /// Original delete-before-shutdown; only InterruptedException is the inner catch.
    pub fn on_user_stopping(&self, user: i32) -> Result<()> {
        let result = (|| {
            let _monitor = self.fields.users_monitor.enter();
            let instance = {
                let mut users = lock(&self.fields.users);
                users
                    .binary_search_by_key(&user, |(id, _)| *id)
                    .ok()
                    .map(|index| users.remove(index).1)
            };
            if let Some(instance) = instance {
                if let Err(error) = instance.shutdown() {
                    if let super::startup::ShutdownFailure::Await(error) = error {
                        // The selected private TPE ConditionObject await path
                        // produces only InterruptedException or unchecked
                        // illegal-monitor errors (AQS exception.rs21-22,
                        // ConditionObject.await_nanos563-591). This marked
                        // await operation is not a generic Throwable classifier.
                        // Native gaps never match.
                        if native_throwable_sdk::borrowed_readout(&error).map_or(false, |view| {
                            !view.context.is_null()
                                && !view.operations.runtime_exception
                                && !view.operations.java_error
                                && !view.operations.thread_death
                        }) {
                            log_failure(
                                5,
                                TAG,
                                &format!(
                                    "Failed to shutdown contacts indexer for UserHandle{{{user}}}"
                                ),
                                &error,
                            )?;
                        } else {
                            return Err(error);
                        }
                    } else {
                        return Err(error.into_failure());
                    }
                }
            }
            Ok(())
        })();
        match result {
            Err(error) if is_runtime_exception(&error) => log_wtf(
                "ContactsIndexerManagerService.onUserStopping() failed ",
                &error,
            ),
            result => result,
        }
    }
}
fn log_wtf(message: &str, error: &CallbackFailure) -> Result<()> {
    let cause = native_throwable_sdk::retained_cause(error).ok_or_else(|| error.clone())?;
    unsafe {
        native_framework::native_log_wtf::wtf_exception(3, TAG, message, cause)
            .map(|_| ())
            .map_err(|error| error.into_callback_failure())
    }
}
struct ProviderChangedReceiver(Arc<Fields>);
impl NativeBroadcastReceiver for ProviderChangedReceiver {
    fn on_receive(
        &mut self,
        delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult,
    ) -> std::result::Result<(), ReceiverCallbackError> {
        let result = (|| {
            let intent = &delivery.intent;
            let action = intent
                .action
                .as_deref()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if action != PACKAGE_CHANGED && action != DATA_CLEARED {
                return crate::config::log(5, TAG, &format!("Received unknown intent: {intent}"));
            }
            let data = intent.matching_data();
            if intent.data_uri.is_none() && !intent.data.has_uri {
                return Err(native_throwable_sdk::null_pointer_failure());
            }
            let package = lock(&self.0.provider_package)
                .clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if data.scheme_specific_part.as_deref() != Some(package.as_str()) {
                return Ok(());
            }
            let uid = intent.extra_uid.unwrap_or(-1);
            if uid == -1 {
                return crate::config::log(
                    5,
                    TAG,
                    &format!("uid is missing in the intent: {intent}"),
                );
            }
            // This positive background branch is outside the startup prefix.
            // Do not invent an opaque cancellation object or return success
            // because the per-user instance may not have been created yet.
            Err(crate::module::diagnostic(
                "ContactsProviderChangedReceiver new CancellationSignal/doFullUpdateForUser",
            ))
        })();
        match result {
            Err(error) if is_runtime_exception(&error) => log_wtf(
                "ContactsProviderChangedReceiver.onReceive() failed ",
                &error,
            ),
            result => result,
        }
        .map_err(ReceiverCallbackError::from)
    }
}
