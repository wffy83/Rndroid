// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! JobService's lazy per-Service engine. Binder ingress only queues work on the original
//! Service main Looper; callbacks, acknowledgements and caught failures remain Framework-owned.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_job_service_client::{IJobService, JobParameters, new_binder};
use binder::{Interface, SpIBinder};
use native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions,
    TypedEventDispatcher, TypedHandler};
use once_cell::sync::OnceCell;
use native_application_abi::{SharedReference, SourceBinding};
use std::sync::{Arc, Weak};

/// The original JobService override, not a second job or component authority.
pub trait JobServiceCallbacks: Send + Sync + 'static {
    /// Same complete subclass target for accepted work; code is rooted before this call.
    /// In-platform resident callbacks already retain their whole object in the original Arc.
    fn callback_target_root(&self) -> Result<Option<SharedReference>, CallbackFailure> { Ok(None) }
    /// The original Service's onStartJob override on its main Looper.
    fn on_start_job(self: Arc<Self>, params: JobParameters) -> Result<bool, CallbackFailure>;
    /// The original Service's onStopJob override on that same Looper.
    fn on_stop_job(&self, params: JobParameters) -> Result<bool, CallbackFailure>;
    /// The same Service override, including its inherited JobService default when applicable.
    fn on_network_changed(&self, params: JobParameters) -> Result<(), CallbackFailure>;
}

#[derive(Clone, Copy)]
enum Kind { Start, Stop, Finished(bool), Network }
struct Event { owner: Arc<dyn JobServiceCallbacks>, params: JobParameters, kind: Kind,
    source: Option<Arc<CallbackRoots>> }
// Original queued JobService target precedes its independent allocating code source.
struct CallbackRoots { _target: Option<SharedReference>, _code: Arc<SharedReference> }
struct Dispatcher;

fn escaping(status: binder::Status) -> CallbackFailure {
    native_binder_death::failure::status_to_callback_failure(status)
}

struct CaughtFailure { original: CallbackFailure }
impl From<CallbackFailure> for CaughtFailure {
    fn from(original: CallbackFailure) -> Self {
        Self { original }
    }
}
fn acknowledge(result: binder::Result<()>, remote_message: &str) -> Result<(), CaughtFailure> {
    match result {
        Ok(()) => Ok(()),
        Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => {
            crate::native_log_output::error(crate::native_log_output::MAIN, "JobServiceEngine", remote_message);
            Ok(())
        },
        Err(error) => {
            Err(CaughtFailure { original: escaping(error) })
        },
    }
}

impl TypedEventDispatcher<Event> for Dispatcher {
    fn dispatch(&self, event: Event) { self.try_dispatch(event).expect("JobServiceEngine callback failed"); }
    fn try_dispatch(&self, event: Event) -> Result<(), CallbackFailure> {
        let result = (|| {
        let Event { owner, params, kind, source: _source } = event;
        let result = match kind {
            Kind::Start => owner.on_start_job(params.clone()).map_err(CaughtFailure::from).and_then(|ongoing|
                ack_or_debug(&params, || params.callback.as_ref().expect("non-null callback")
                    .acknowledge_start_message(params.job_id, ongoing),
                    "System unreachable for starting job.")),
            Kind::Stop => owner.on_stop_job(params.clone()).map_err(CaughtFailure::from).and_then(|reschedule|
                ack_or_debug(&params, || params.callback.as_ref().expect("non-null callback")
                    .acknowledge_stop_message(params.job_id, reschedule),
                    "System unreachable for stopping job.")),
            Kind::Finished(reschedule) => return match &params.callback {
                Some(callback) => acknowledge(callback.job_finished(params.job_id, reschedule),
                    "Error reporting job finish to system: binder has goneaway.")
                    .map_err(|error| error.original),
                None => { crate::native_log_output::error(crate::native_log_output::MAIN,
                    "JobServiceEngine", "finishJob() called for a nonexistent job id."); Ok(()) },
            },
            Kind::Network => owner.on_network_changed(params.clone()).map_err(CaughtFailure::from),
        };
        match result {
            Ok(()) => Ok(()),
            Err(CaughtFailure { original: error }) => {
                let Some(readout) = native_throwable_sdk::borrowed_readout(&error) else {
                    // Opaque Native diagnostics are not evidence of catch(Exception).
                    return Err(error);
                };
                if readout.context.is_null() || readout.operations.java_error { return Err(error); }
                if !readout.operations.runtime_exception && native_throwable_sdk::catch_membership(&error).is_none() {
                    // An undeclared producer is not evidence of catch(Exception).
                    return Err(error);
                }
                match kind {
                    Kind::Start | Kind::Network => { crate::native_log_output::error(crate::native_log_output::MAIN,
                        "JobServiceEngine", &format!("Error while executing job: {}", params.job_id)); },
                    Kind::Stop => unsafe {
                        crate::native_log_output::printlns(crate::native_log_output::MAIN, 6,
                            Some(&"JobServiceEngine".to_utf16_vec()),
                            Some(&"Application unable to handle onStopJob.".to_utf16_vec()),
                            (!readout.context.is_null()).then_some(readout))
                            .map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)?;
                    },
                    Kind::Finished(_) => unreachable!(),
                }
                let cause = native_throwable_sdk::retained_cause(&error)
                    .expect("the caught original Exception still owns its readout");
                Err(native_throwable_sdk::runtime_exception_cause(cause))
            },
        }
        })();
        result
    }
}

/// Engine identity is per-Service. The endpoint's weak reference matches JobInterface;
/// each accepted queued message holds the exact Service strongly until dispatch ends.
pub struct JobServiceEngine {
    // Weak enclosing Application/code binding; a Binder ingress roots it before owner upgrade.
    source: Option<SourceBinding>,
    owner: Weak<dyn JobServiceCallbacks>,
    handler: TypedHandler<Event>,
    binder: OnceCell<SpIBinder>,
}
struct JobInterface(Weak<JobServiceEngine>);
impl Interface for JobInterface {}
impl IJobService for JobInterface {
    fn start_job(&self, params: JobParameters) -> binder::Result<()> {
        self.0.upgrade().map_or(Ok(()), |engine| engine.post(params, Kind::Start)
            .map_err(native_binder_death::failure::callback_failure_to_status))
    }
    fn stop_job(&self, params: JobParameters) -> binder::Result<()> {
        self.0.upgrade().map_or(Ok(()), |engine| engine.post(params, Kind::Stop)
            .map_err(native_binder_death::failure::callback_failure_to_status))
    }
    fn on_network_changed(&self, params: JobParameters) -> binder::Result<()> {
        self.0.upgrade().map_or(Ok(()), |engine| {
            engine.handler.handler().remove_messages(8);
            engine.post(params, Kind::Network)
                .map_err(native_binder_death::failure::callback_failure_to_status)
        })
    }
}
impl JobServiceEngine {
    /// Called only by the first JobService.onBind. No worker or Looper is created.
    pub fn new(main: &Handler, owner: Weak<dyn JobServiceCallbacks>) -> Arc<Self> {
        Self::new_with_source(main, owner, None)
    }
    /// Same Engine constructor with the actual foreign subclass's weak code-source metadata.
    /// No inward strong target or Application edge is installed during construction.
    pub fn new_with_source(main: &Handler, owner: Weak<dyn JobServiceCallbacks>,
        source: Option<SourceBinding>) -> Arc<Self> {
        // The private Handler belongs to this Engine. Its immutable class binding also
        // preserves Handler.getMessageName/toString metadata. Typed events retain the
        // original per-message object and callback lease in the shared queue.
        // API: C:android.os.Handler#<init>(android.os.Looper)
        unsafe extern "C" fn retain(_: *const std::ffi::c_void) {}
        // API: C:android.os.Handler#<init>(android.os.Looper)
        unsafe extern "C" fn release(_: *const std::ffi::c_void) {}
        // API: M:android.os.Handler#handleMessage(android.os.Message)
        unsafe extern "C" fn unmatched(_: *const std::ffi::c_void, _: *const std::ffi::c_void)
            -> *mut std::ffi::c_void {
            crate::native_log_output::error(crate::native_log_output::MAIN, "JobServiceEngine",
                "Unrecognised message received.");
            std::ptr::null_mut()
        }
        let class = "android.app.job.JobServiceEngine$JobHandler";
        let binding = native_handler_runtime::message_abi::HandlerDispatchReference {
            context: std::ptr::null(), retain, release, dispatch: unmatched,
            class_name: class.as_ptr(), class_name_length: class.len() };
        let handler = unsafe { main.create_message_handler(&binding) };
        let engine = Arc::new(Self { source, owner,
            handler: handler.typed(Arc::new(Dispatcher)), binder: OnceCell::new() });
        let _ = engine.binder.set(new_binder(JobInterface(Arc::downgrade(&engine))));
        engine
    }
    /// The one lazy Engine Binder, unchanged across repeated binds of this Service.
    pub fn binder(&self) -> SpIBinder { self.binder.get().expect("complete Engine constructor").clone() }
    fn post(&self, params: JobParameters, kind: Kind) -> Result<(), CallbackFailure> {
        // Root code before even upgrading its resident Framework callback owner: that owner's
        // last drop may release APP weak metadata. No APP operation runs after failed admission.
        let code = self.source.as_ref().map(|binding| binding.rooted_shared().map(Arc::new)
            .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other, "JobService code source retired before callback acceptance"))))
            .transpose()?;
        let Some(owner) = self.owner.upgrade() else { return Ok(()); };
        let source = match code.as_ref() {
            Some(code) => {
                let target = owner.callback_target_root()?;
                Some(Arc::new(CallbackRoots { _target: target,
                    _code: Arc::clone(code) }))
            },
            None => None,
        };
        let what = match kind { Kind::Start => 0, Kind::Stop => 1, Kind::Finished(_) => 2, Kind::Network => 8 };
        match self.handler.send(Event { owner, params, kind, source }, MessageOptions { what, ..Default::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    /// JobService.jobFinished's same main-H message, including original callback lease.
    pub fn job_finished(&self, params: JobParameters, reschedule: bool) -> Result<(), CallbackFailure> {
        self.post(params, Kind::Finished(reschedule))
    }
}

fn ack_or_debug(params: &JobParameters,
    call: impl FnOnce() -> binder::Result<()>,
    remote_message: &str) -> Result<(), CaughtFailure> {
    if params.callback.is_some() { acknowledge(call(), remote_message) }
    else {
        if crate::native_log_output::is_loggable("JobServiceEngine", 3) {
            crate::native_log_output::debug(crate::native_log_output::MAIN, "JobServiceEngine",
                "Attempting to ack a job that has already been processed.");
        }
        Ok(())
    }
}
