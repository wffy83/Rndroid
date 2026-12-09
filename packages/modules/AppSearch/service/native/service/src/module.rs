// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppSearchModule.Lifecycle's original publication and user-event entry.
//! Only the original synchronous startup and asynchronous Contacts prefix are
//! paired here. Missing background work is a Native diagnostic, not a Java
//! failure manufactured to enter an original catch or a completed indexing job.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{
    contacts_indexer::{
        ContactsIndexerConfig, ContactsIndexerManagerService, ContactsLocalRegister,
    },
    lifecycle_events::StorageStatsLookup,
    AppSearchManagerService,
};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_context_impl::NativeApplicationContext;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};
type Result<T> = std::result::Result<T, CallbackFailure>;
const TAG: &str = "AppSearchModule";
fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
/// Original Lifecycle fields, constructed before SystemServiceManager.onStart.
pub struct AppSearchModuleLifecycle {
    context: NativeApplicationContext,
    properties: SystemServerDeviceConfig,
    storage_stats: StorageStatsLookup,
    contacts_register: ContactsLocalRegister,
    manager: Mutex<Option<Arc<AppSearchManagerService>>>,
    contacts: Mutex<Option<Arc<ContactsIndexerManagerService>>>,
    // Diagnostic configuration, fixed before onStart/publication. This is not
    // DeviceConfig's contacts_indexer_enabled or an indexing/readiness state.
    contacts_deferred_for_core_diagnostic: bool,
}
impl AppSearchModuleLifecycle {
    /// Same original SystemService Context; registry functions do not run here.
    pub fn new(
        context: NativeApplicationContext,
        properties: SystemServerDeviceConfig,
        storage_stats: StorageStatsLookup,
        contacts_register: ContactsLocalRegister,
    ) -> Self {
        Self {
            context,
            properties,
            storage_stats,
            contacts_register,
            manager: Mutex::new(None),
            contacts: Mutex::new(None),
            contacts_deferred_for_core_diagnostic: false,
        }
    }
    /// Explicit core-recovery-only deferral of the independent Contacts background group.
    /// Configure before onStart, so no Contacts LocalService, receiver, observer,
    /// executor/user task or maintenance scheduling source can be published first.
    /// Normal construction keeps the real DeviceConfig and original paths unchanged.
    pub fn defer_contacts_indexer_for_core_diagnostic(&mut self) {
        self.contacts_deferred_for_core_diagnostic = true;
    }
    /// Original manager assignment outside catch(Exception), then conditional
    /// Contacts construction outside its catch(Throwable). Native gaps escape.
    pub fn on_start(&self) -> Result<()> {
        let manager = AppSearchManagerService::new(self.context.clone(), self.properties.clone())?;
        *lock(&self.manager) = Some(manager.clone());
        if let Err(error) = manager.on_start(&self.storage_stats) {
            if is_exception(&error) {
                log_failure(6, TAG, "Failed to start AppSearch service", &error)?;
                return Ok(());
            }
            return Err(error);
        }
        if self.contacts_deferred_for_core_diagnostic {
            return crate::config::log(5, TAG,
                "CORE DIAGNOSTIC: ContactsIndexer construction, publication and background work deferred; not disabled or index-ready");
        }
        let config = ContactsIndexerConfig::new(self.properties.clone());
        if config.enabled()? {
            let contacts = ContactsIndexerManagerService::new(self.context.clone(), config);
            *lock(&self.contacts) = Some(contacts.clone());
            if let Err(error) = contacts.on_start(&self.contacts_register) {
                if is_throwable(&error) {
                    log_failure(6, TAG, "Failed to start ContactsIndexer service", &error)?;
                    *lock(&self.contacts) = None;
                } else {
                    return Err(error);
                }
            }
        } else {
            crate::config::log(4, TAG, "ContactsIndexer service is disabled.")?;
        }
        Ok(())
    }
    fn manager(&self) -> Result<Arc<AppSearchManagerService>> {
        lock(&self.manager)
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    /// Real PHASE_BOOT_COMPLETED is forwarded only to the original Manager.
    pub fn on_boot_phase(&self, phase: i32) -> Result<()> {
        self.manager()?.on_boot_phase(phase)
    }
    /// Original AppSearch-first user-unlocking order. Actual disabled/failed
    /// Contacts cancels the pending original maintenance job, not a readiness bit.
    pub fn on_user_unlocking(&self, user: i32, target_text: String) -> Result<()> {
        self.manager()?.on_user_unlocking(user, target_text)?;
        if self.contacts_deferred_for_core_diagnostic {
            // Do not interpret the intentionally unconstructed Contacts field as
            // the original disabled/failed service and cancel persisted jobs.
            return crate::config::log(5, TAG, &format!(
                "CORE DIAGNOSTIC: ContactsIndexer user {user} work deferred; existing maintenance jobs are not cancelled"));
        }
        let contacts = lock(&self.contacts).clone();
        match contacts {
            Some(contacts) => contacts.on_user_unlocking(user),
            None => {
                crate::contacts_indexer::startup::cancel_pending_full_update(&self.context, user)
            }
        }
    }
    /// Original AppSearch-first user-stop order and the same Contacts instance.
    pub fn on_user_stopping(&self, user: i32) -> Result<()> {
        self.manager()?.on_user_stopping(user)?;
        if self.contacts_deferred_for_core_diagnostic {
            // This process never constructed Contacts resources to unregister,
            // cancel or stop. Keep AppSearch's preceding real stop unchanged.
            return crate::config::log(5, TAG, &format!(
                "CORE DIAGNOSTIC: ContactsIndexer user {user} stop deferred; no Contacts resources were constructed"));
        }
        let contacts = { lock(&self.contacts).clone() };
        if let Some(contacts) = contacts {
            contacts.on_user_stopping(user)?;
        }
        Ok(())
    }
}
/// Actual producer readout, not a class-name or Native diagnostic inference.
pub(crate) fn is_throwable(error: &CallbackFailure) -> bool {
    native_throwable_sdk::borrowed_readout(error).map_or(false, |view| !view.context.is_null())
}
fn is_exception(error: &CallbackFailure) -> bool {
    native_throwable_sdk::borrowed_readout(error).map_or(false, |view| {
        !view.context.is_null() && !view.operations.java_error && !view.operations.thread_death
    })
}
/// Original unchecked catch uses the same retained producer's parent fact.
pub(crate) fn is_runtime_exception(error: &CallbackFailure) -> bool {
    native_throwable_sdk::borrowed_readout(error).map_or(false, |view| {
        !view.context.is_null() && view.operations.runtime_exception
    })
}
/// Original main-buffer Throwable log; formatting/replacement failures escape.
pub(crate) fn log_failure(
    priority: i32,
    tag: &str,
    message: &str,
    error: &CallbackFailure,
) -> Result<()> {
    let view = native_throwable_sdk::borrowed_readout(error).ok_or_else(|| error.clone())?;
    unsafe {
        native_log_output::write_exception_utf16(
            0,
            priority,
            &tag.to_utf16_vec(),
            &message.to_utf16_vec(),
            view,
        )
        .map(|_| ())
    }
}
/// Explicit diagnostic-image Native gap. No Throwable/catch fact is fabricated.
pub(crate) fn diagnostic(operation: &str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
        format!("Native Contacts startup diagnostic: {operation} is not paired; background work is unfinished")))
}
