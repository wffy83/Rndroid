// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ContactsPackageMonitor's process singleton and original four-action registration.
//! No startup package-event replay is invented. A future unsupported callback
//! still executes its original PendingResult.finish in finally.
use super::contacts_provider::{lock, required};
use super::task_scheduler::{PerformTask, TaskScheduler};
use native_application_abi::{Reference, SourceBinding};
use native_context_sdk::{
    BroadcastAsyncResult, BroadcastDelivery, BroadcastPendingResult, Context,
    NativeBroadcastReceiver, NativeBroadcastReceiverObject, ReceiverCallbackError,
};
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use once_cell::sync::Lazy;
use std::{
    ffi::c_void,
    sync::{Arc, Mutex, Weak},
};

static CLASS_MONITOR: Lazy<Monitor> = Lazy::new(Monitor::new);
static INSTANCE: Mutex<Option<Arc<ContactsPackageMonitor>>> = Mutex::new(None);
fn units(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}

pub(crate) struct PackageEvent {
    package: Option<String>,
    pending: Option<BroadcastAsyncResult>,
}
pub(crate) struct ContactsPackageMonitor {
    context: Context,
    scheduler: Arc<TaskScheduler<PackageEvent>>,
    receiver: NativeBroadcastReceiverObject,
}
impl ContactsPackageMonitor {
    fn new(context: &Context, source: &SourceBinding) -> Result<Arc<Self>, CallbackFailure> {
        let context = context.clone();
        let scheduler = TaskScheduler::new(&units("ContactsPackageMonitor"), source);
        let created = Arc::new_cyclic(|owner| Self {
            context,
            scheduler,
            receiver: NativeBroadcastReceiverObject::new(
                "com.android.providers.contacts.ContactsPackageMonitor$2",
                Box::new(Receiver(owner.clone())),
            ),
        });
        created.receiver.bind_source_binding(source)?;
        Ok(created)
    }
    pub(crate) fn start(context: &Context, source: &SourceBinding) -> Result<(), CallbackFailure> {
        let _monitor = CLASS_MONITOR.enter();
        if lock(&INSTANCE).is_some() {
            return Ok(());
        }
        let created = Self::new(context, source)?;
        *lock(&INSTANCE) = Some(created.clone());
        // Publication precedes start/register. Failure does not clear the
        // singleton or fabricate a second registration on the next start call.
        if super::task_scheduler::verbose_logging() {
            native_log_output::verbose_nullable(
                native_log_output::MAIN,
                Some(&units("ContactsPackageMonitor")),
                Some(&units(&format!(
                    "Starting... user={}",
                    native_process_uid::my_uid() / 100_000
                ))),
            )?;
        }
        let filter = native_context_sdk::IntentFilter {
            actions: [
                "android.intent.action.PACKAGE_ADDED",
                "android.intent.action.PACKAGE_REMOVED",
                "android.intent.action.PACKAGE_REPLACED",
                "android.intent.action.PACKAGE_CHANGED",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
            schemes: vec!["package".into()],
            ..Default::default()
        };
        created
            .context
            .register_receiver(
                &created.receiver,
                native_context_sdk::ReceiverRegistrationSpec {
                    filter,
                    required_permission: None,
                    flags: 0,
                },
                None,
            )
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        Ok(())
    }
    fn reference(self: &Arc<Self>) -> Reference {
        // API: M:android.content.Context#registerReceiver(android.content.BroadcastReceiver,android.content.IntentFilter)
        unsafe extern "C" fn retain(data: *const c_void) {
            Arc::increment_strong_count(data.cast::<ContactsPackageMonitor>());
        }
        // API: M:android.content.Context#registerReceiver(android.content.BroadcastReceiver,android.content.IntentFilter)
        unsafe extern "C" fn release(data: *const c_void) {
            drop(Arc::from_raw(data.cast::<ContactsPackageMonitor>()));
        }
        unsafe { Reference::from_raw_parts(
            Arc::into_raw(self.clone()).cast(),
            retain,
            release,
        ) }
    }
}
impl PerformTask<PackageEvent> for ContactsPackageMonitor {
    fn on_perform_task(
        self: Arc<Self>,
        task: i32,
        event: Option<PackageEvent>,
    ) -> Result<(), CallbackFailure> {
        if task != 0 {
            return Ok(());
        }
        let event = required(event)?;
        let result = (|| {
            if event.package.as_ref().map_or(true, String::is_empty) {
                native_log_output::warning_nullable(
                    native_log_output::MAIN,
                    Some(&units("ContactsPackageMonitor")),
                    Some(&units("Empty package name detected.")),
                )?;
                return Ok(());
            }
            if super::task_scheduler::verbose_logging() {
                native_log_output::debug_nullable(
                    native_log_output::MAIN,
                    Some(&units("ContactsPackageMonitor")),
                    Some(&units(&format!(
                        "onPackageChanged: Scanning package: {}",
                        event.package.as_deref().unwrap_or_default()
                    ))),
                )?;
            }
            Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "ContactsPackageMonitor future package-event acquire/coerce/business callback is not paired")))
        })();
        // Preserve the finally prefix, including a failed verbose log preventing
        // finish exactly as in the original. A normal finish is not business success.
        if super::task_scheduler::verbose_logging() {
            native_log_output::verbose_nullable(
                native_log_output::MAIN,
                Some(&units("ContactsPackageMonitor")),
                Some(&units("Calling PendingResult.finish()...")),
            )?;
        }
        required(event.pending)?.finish()?;
        result
    }
}
struct Receiver(Weak<ContactsPackageMonitor>);
impl NativeBroadcastReceiver for Receiver {
    fn outward_reference(&self) -> Result<Option<Reference>, CallbackFailure> {
        Ok(Some(required(self.0.upgrade())?.reference()))
    }
    fn on_receive(
        &self,
        _receiver: &NativeBroadcastReceiverObject,
        delivery: &BroadcastDelivery,
        pending: &mut BroadcastPendingResult,
        _outer: &Reference,
    ) -> Result<(), ReceiverCallbackError> {
        let Some(package) = delivery.intent.data.scheme_specific_part.as_ref() else { return Ok(()); };
        let owner = required(self.0.upgrade()).map_err(ReceiverCallbackError::Original)?;
        let pending = pending
            .go_async()
            .map_err(ReceiverCallbackError::Original)?;
        let event = PackageEvent {
            package: Some(package.clone()),
            pending,
        };
        owner
            .scheduler
            .schedule(owner.clone(), 0, Some(event))
            .map_err(ReceiverCallbackError::Original)
    }
}

// This only has a real startup consumer when Voicemail's actual source-package
// cursors yielded a package. That positive loop remains explicit under460;
// it must not be replaced by a guessed installed/removed result.
pub(crate) fn is_package_installed(
    _context: &Context,
    _package: &[u16],
) -> Result<bool, CallbackFailure> {
    Err(CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::Other,
        "Voicemail nonempty source-package installation query is not paired",
    )))
}
