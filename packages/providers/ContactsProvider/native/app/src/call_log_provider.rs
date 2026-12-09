// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The actual CallLogProvider and ShadowCallLogProvider objects. The shadow is
//! the original subclass selection, not an independently implemented database.
use super::abstract_provider::ThreadField;
use super::call_log_database::CallLogDatabaseHelper;
use super::call_log_insertion::DefaultCallLogInsertionHelper;
use super::task_scheduler::{PerformTask, TaskScheduler};
use super::voicemail_permissions::VoicemailPermissions;
use native_application_abi::{Reference, SourceBinding};
use native_content_provider_client::ContentProvider;
use native_context_sdk::{
    BroadcastDelivery, BroadcastPendingResult, Context, NativeBroadcastReceiver,
    NativeBroadcastReceiverObject, ReceiverCallbackError, SubscriptionManager,
};
use native_count_down_latch_client::CountDownLatch;
use native_handler_runtime::CallbackFailure;
use native_provider_access_stats_client::ProviderAccessStats;
use std::ffi::c_void;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

pub(crate) const CLASS: &str = "com.android.providers.contacts.CallLogProvider";
pub(crate) const SHADOW_CLASS: &str = "com.android.providers.contacts.ShadowCallLogProvider";
const PHONE_ACCOUNT_REGISTERED: &str = "android.telecom.action.PHONE_ACCOUNT_REGISTERED";
fn units(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}
pub(crate) fn verbose() -> bool {
    static VALUE: once_cell::sync::OnceCell<bool> = once_cell::sync::OnceCell::new();
    *VALUE.get_or_init(|| native_log_output::is_loggable("CallLogProvider", 2))
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn required<T>(value: Option<T>) -> Result<T, CallbackFailure> {
    value.ok_or_else(native_throwable_sdk::null_pointer_failure)
}

#[derive(Default)]
struct Fields {
    source: Option<SourceBinding>,
    helper: Option<Arc<CallLogDatabaseHelper>>,
    strict_comparison: bool,
    min_match: i32,
    permissions: Option<Arc<VoicemailPermissions>>,
    insertion: Option<Arc<DefaultCallLogInsertionHelper>>,
    read_access: Option<Arc<CountDownLatch>>,
    scheduler: Option<Arc<TaskScheduler<()>>>,
    subscriptions: Option<SubscriptionManager>,
}

pub(crate) struct CallLogProvider {
    base: ContentProvider,
    shadow: bool,
    receiver: NativeBroadcastReceiverObject,
    // These are per-concrete-Provider keys in the original CoreOj Thread maps;
    // never APP pthread TLS or an APP map indexed by thread id.
    applying_batch: ThreadField<bool>,
    calling_uid: ThreadField<i32>,
    pub(crate) stats: ProviderAccessStats,
    fields: Mutex<Fields>,
}

impl CallLogProvider {
    pub(crate) fn new(shadow: bool) -> Result<Arc<Self>, CallbackFailure> {
        // Preserve the original concrete class's process-local final snapshot.
        verbose();
        super::call_log_query::initialize_globals()?;
        let base = ContentProvider::new()?;
        // Match the original field initialization prefix after super().
        let applying_batch = ThreadField::new()?;
        let calling_uid = ThreadField::new()?;
        let stats = ProviderAccessStats::new()?;
        Ok(Arc::new_cyclic(|owner| Self {
            base,
            shadow,
            receiver: NativeBroadcastReceiverObject::new(
                "com.android.providers.contacts.CallLogProvider$1",
                Box::new(PhoneAccountReceiver(owner.clone())),
            ),
            applying_batch,
            calling_uid,
            stats,
            fields: Mutex::new(Fields::default()),
        }))
    }

    pub(crate) fn superclass(&self) -> native_content_provider_abi::Reference {
        self.base.as_reference()
    }
    pub(crate) fn class_name(&self) -> &'static str {
        if self.shadow {
            SHADOW_CLASS
        } else {
            CLASS
        }
    }
    pub(crate) fn simple_name(&self) -> &'static str {
        if self.shadow {
            "ShadowCallLogProvider"
        } else {
            "CallLogProvider"
        }
    }
    pub(crate) fn context(&self) -> Result<Context, CallbackFailure> {
        Ok(Context::from_borrowed(&required(self.base.context())?))
    }
    pub(crate) fn helper(&self) -> Result<Arc<CallLogDatabaseHelper>, CallbackFailure> {
        required(lock(&self.fields).helper.clone())
    }
    pub(crate) fn permissions(&self) -> Result<Arc<VoicemailPermissions>, CallbackFailure> {
        required(lock(&self.fields).permissions.clone())
    }
    pub(crate) fn calling_package(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        self.base.calling_package()
    }
    pub(crate) fn is_shadow(&self) -> bool {
        self.shadow
    }
    pub(crate) fn applying_batch(&self) -> Result<bool, CallbackFailure> {
        Ok(self.applying_batch.get()?.map_or(false, |value| *value))
    }
    pub(crate) fn mutation_uid(&self) -> Result<i32, CallbackFailure> {
        if self.applying_batch()? {
            return Ok(*required(self.calling_uid.get()?)?);
        }
        extern "C" {
            fn native_binder_process_get_calling_uid() -> u32;
        }
        Ok(unsafe { native_binder_process_get_calling_uid() } as i32)
    }

    // The external Framework registration/queue roots this SAME whole object;
    // neither the inward receiver nor a field inside this object owns the image.
    pub(crate) fn reference(self: &Arc<Self>) -> Reference {
        // API: M:android.content.Context#registerReceiver(android.content.BroadcastReceiver,android.content.IntentFilter)
        unsafe extern "C" fn retain(data: *const c_void) {
            Arc::increment_strong_count(data.cast::<CallLogProvider>());
        }
        // API: M:android.content.Context#registerReceiver(android.content.BroadcastReceiver,android.content.IntentFilter)
        unsafe extern "C" fn release(data: *const c_void) {
            drop(Arc::from_raw(data.cast::<CallLogProvider>()));
        }
        unsafe { Reference::from_raw_parts(
            Arc::into_raw(self.clone()).cast(),
            retain,
            release,
        ) }
    }

    pub(crate) fn on_create(
        self: &Arc<Self>,
        source: SourceBinding,
    ) -> Result<bool, CallbackFailure> {
        self.receiver.bind_source_binding(&source)?;
        lock(&self.fields).source = Some(source.clone());
        if verbose() {
            self.log(
                2,
                &format!(
                    "onCreate: {} user={}",
                    self.simple_name(),
                    native_process_uid::my_uid() / 100_000
                ),
            )?;
        }
        self.base.set_app_ops(6, 7);
        self.performance("start")?;
        let context = self.context()?;
        let code = required(source.rooted())?;
        let helper = if self.shadow {
            CallLogDatabaseHelper::shadow_instance(&context, &code)?
        } else {
            CallLogDatabaseHelper::instance(&context, &code)?
        };
        lock(&self.fields).helper = Some(helper);
        let resources =
            required(context.context_resources().map_err(
                native_system_resources_client::ResourceReadError::into_callback_failure,
            )?)?;
        let strict = resources
            .boolean(super::resource_ids::framework::CONFIG_USE_STRICT_PHONE_NUMBER_COMPARATION)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        lock(&self.fields).strict_comparison = strict;
        let min_match = resources
            .integer(super::resource_ids::framework::CONFIG_PHONENUMBER_COMPARE_MIN_MATCH)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        lock(&self.fields).min_match = min_match;
        lock(&self.fields).permissions = Some(Arc::new(VoicemailPermissions::new(context.clone())));
        let insertion = DefaultCallLogInsertionHelper::instance(&context, &source)?;
        lock(&self.fields).insertion = Some(insertion);
        let read_access = CountDownLatch::new(1)
            .map_err(|failure| unsafe { CallbackFailure::from_uncaught(failure) })?;
        lock(&self.fields).read_access = Some(Arc::new(read_access));
        let scheduler = TaskScheduler::new(&units(self.simple_name()), &source);
        lock(&self.fields).scheduler = Some(scheduler.clone());
        // The worker is allowed to run now, before the later subscription field
        // assignment/receiver registration, exactly as in the original onCreate.
        scheduler.schedule(self.clone(), 0, None)?;
        let subscriptions = context
            .subscription_manager()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        lock(&self.fields).subscriptions = Some(subscriptions);
        context
            .register_receiver(
                &self.receiver,
                native_context_sdk::ReceiverRegistrationSpec {
                    filter: native_context_sdk::IntentFilter {
                        actions: vec![PHONE_ACCOUNT_REGISTERED.into()],
                        ..Default::default()
                    },
                    required_permission: None,
                    flags: 0,
                },
                None,
            )
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        self.performance("finish")?;
        Ok(true)
    }

    pub(crate) fn wait_for_access(&self) -> Result<(), CallbackFailure> {
        let latch = lock(&self.fields).read_access.clone();
        let Some(latch) = latch else { return Ok(()); };
        loop {
            match latch.await_interruptibly() {
                Ok(()) => return Ok(()),
                Err(_interrupted) => {
                    // The original loop restores interrupt status and retries;
                    // it does not substitute a timeout or return success early.
                    let failure = native_thread_client::Thread::current().interrupt();
                    assert!(
                        failure.payload.is_null(),
                        "original self-interrupt has no blocker"
                    );
                }
            }
        }
    }
    pub(crate) fn log(&self, priority: i32, message: &str) -> Result<(), CallbackFailure> {
        let tag = units("CallLogProvider");
        let message = units(message);
        match priority {
            2 => {
                native_log_output::verbose_nullable(
                    native_log_output::MAIN,
                    Some(&tag),
                    Some(&message),
                )?;
            }
            4 => {
                native_log_output::info_nullable(
                    native_log_output::MAIN,
                    Some(&tag),
                    Some(&message),
                )?;
            }
            _ => {
                native_log_output::error_nullable(
                    native_log_output::MAIN,
                    Some(&tag),
                    Some(&message),
                )?;
            }
        }
        Ok(())
    }
    fn performance(&self, suffix: &str) -> Result<(), CallbackFailure> {
        if native_log_output::is_loggable("ContactsPerf", 3) {
            native_log_output::debug_nullable(
                native_log_output::MAIN,
                Some(&units("ContactsPerf")),
                Some(&units(&format!("{}.onCreate {suffix}", self.simple_name()))),
            )?;
        }
        Ok(())
    }
}

impl PerformTask<()> for CallLogProvider {
    fn on_perform_task(
        self: Arc<Self>,
        task: i32,
        _arg: Option<()>,
    ) -> Result<(), CallbackFailure> {
        if task != 0 {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other,
                "CallLog non-startup PhoneAccount task is not paired",
            )));
        }
        let body = (|| {
            let helper = self.helper()?;
            helper.update_migration_pending()?;
            if helper.migration().is_pending()? {
                self.log(
                    4,
                    "performBackgroundTask for pending PhoneAccountHandle migration",
                )?;
                helper.migrate_icc_to_sub_id()?;
            }
            super::call_log_sync::sync_entries(&self)
        })();
        // Java finally always counts down, even when the body throws Error or
        // an opaque original failure. The field itself remains the same latch.
        let access = lock(&self.fields).read_access.clone();
        required(access)?.count_down();
        body
    }
}

struct PhoneAccountReceiver(Weak<CallLogProvider>);
impl NativeBroadcastReceiver for PhoneAccountReceiver {
    fn outward_reference(&self) -> Result<Option<Reference>, CallbackFailure> {
        Ok(Some(required(self.0.upgrade())?.reference()))
    }
    fn on_receive(
        &self,
        _receiver: &NativeBroadcastReceiverObject,
        delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult,
        _outer: &Reference,
    ) -> Result<(), ReceiverCallbackError> {
        if delivery.intent.action.as_deref() != Some(PHONE_ACCOUNT_REGISTERED) {
            return Ok(());
        }
        // No startup producer for this Telecom callback is admitted. Do not
        // manufacture an absent PhoneAccountHandle or pretend migration ran.
        Err(ReceiverCallbackError::Original(CallbackFailure::new(
            std::io::Error::new(
                std::io::ErrorKind::Other,
                "CallLog PhoneAccount registered callback is not paired",
            ),
        )))
    }
}
