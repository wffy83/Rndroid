// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! HintManagerService's original bootstrap and boot-phase callbacks.
//! AppHintSession's positive HAL/session path is not supplied by this startup projection.
#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode};
use binder::{Interface, SpIBinder, StatusCode};
use native_framework::native_activity_manager_framework_client::{RawUidObserver,
    RawUidObserverCallbacks, RawUidObserverRegistrationError};
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_framework::native_handler_runtime::{CallbackFailure, CallbackToken, HandlerError,
    HandlerExecutor, MessageOptions, TypedEventDispatcher};
use native_monitor_client::Monitor;
use native_framework::native_stats_manager::{PullAtomWork, ScheduleOutcome, StatsPullAtomCallback, StatsPullExecutor};
use native_framework::native_stats_event_types::{Builder, StatsEvent};
use crate::native_system_service::{SystemService, SystemServicePhaseFailure};
use std::{collections::BTreeMap, ffi::c_void, sync::{Arc, Mutex, Once}};

const ADPF_SYSTEM_COMPONENT_INFO: i32 = 10173;
extern "C" {
    fn native_hint_manager_init();
    fn native_hint_manager_preferred_rate() -> i64;
}

struct HintManagerService {
    context: NativeApplicationContext,
    lock: Monitor,
    proc_states: Mutex<BTreeMap<i32, i32>>,
    preferred_rate: i64,
    // Original Objects.requireNonNull LocalServices result, retained by the same service.
    // Isolated-process checks consume it only when AppHintSession is implemented/selected.
    #[allow(dead_code)]
    am_internal: ActivityManagerInternal,
}

/// Same service/observer/Binder retained through SystemServiceManager and AMS callbacks.
pub struct HintManagerLifecycle {
    owner: Arc<HintManagerService>,
    binder: SpIBinder,
    observer: RawUidObserver,
}
impl HintManagerLifecycle {
    /// Original constructor: native init, rate query, UidObserver, then AM internal lookup.
    pub fn new(context: NativeApplicationContext) -> Result<Self, CallbackFailure> {
        unsafe { native_hint_manager_init(); }
        let preferred_rate = unsafe { native_hint_manager_preferred_rate() };
        // The original UidObserver construction has no service lookup or callback.
        let pending = Arc::new(Mutex::new(None::<Arc<HintManagerService>>));
        let observer = RawUidObserver::new(Arc::new(UidObserver(pending.clone())));
        let am_internal = ActivityManagerInternal::get()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        let owner = Arc::new(HintManagerService { context, lock: Monitor::new(),
            proc_states: Mutex::new(BTreeMap::new()), preferred_rate, am_internal });
        *pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(owner.clone());
        let binder = Binder::new(HintBinder(owner.clone())).as_binder();
        Ok(Self { owner, binder, observer })
    }
    fn system_ready(&self) -> Result<(), CallbackFailure> {
        native_framework::native_log_output::verbose(native_framework::native_log_output::SYSTEM,
            "HintManagerService", "Initializing HintManager service...");
        match self.observer.register(1 | 2, -1, None) {
            Ok(()) => Ok(()),
            Err(RawUidObserverRegistrationError::Lookup(status)
                | RawUidObserverRegistrationError::Transaction(status)) => {
                if native_framework::native_binder_death::is_remote_aidl_exception_status(&status) {
                    Ok(()) // Original catch(RemoteException); RuntimeException/Error escape.
                } else { Err(native_framework::native_binder_death::failure::status_to_callback_failure(status)) }
            }
            Err(RawUidObserverRegistrationError::ServiceUnavailable) =>
                Err(native_framework::native_throwable_sdk::null_pointer_failure()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    fn register_stats(&self) -> Result<(), CallbackFailure> {
        // Context service lookup precedes BackgroundThread.getExecutor in the original.
        let stats = self.owner.context.stats_manager()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let background = native_framework::native_background_thread::BackgroundThread::process_shared()
            .map_err(native_framework::native_handler_runtime::callback_failure_from_io)?;
        stats.set_pull_atom_callback_queued(ADPF_SYSTEM_COMPONENT_INFO, None,
            Arc::new(PullExecutor(background.executor())), Arc::new(PullCallback(self.owner.clone())))
            .map_err(native_framework::native_stats_manager::Error::into_callback_failure)
    }
}
impl SystemService for HintManagerLifecycle {
    fn name(&self) -> &'static str { "com.android.server.power.hint.HintManagerService" }
    fn on_start(&self) -> Result<(), String> {
        self.on_start_typed().map_err(|failure| format!("{failure:?}"))
    }
    fn on_start_typed(&self) -> Result<(), SystemServicePhaseFailure> {
        native_framework::native_framework_service_manager::add_service_original(
            &"performance_hint".to_utf16_vec(), &self.binder)
            .map_err(SystemServicePhaseFailure::Original)
    }
    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        self.on_boot_phase_typed(phase).map_err(|failure| format!("{failure:?}"))
    }
    fn on_boot_phase_typed(&self, phase: i32) -> Result<(), SystemServicePhaseFailure> {
        match phase { 500 => self.system_ready(), 1000 => self.register_stats(), _ => Ok(()) }
            .map_err(SystemServicePhaseFailure::Original)
    }
}

// UidObserver has its original outer-service root. AMS retains this same Binder until removal.
struct UidObserver(Arc<Mutex<Option<Arc<HintManagerService>>>>);
enum UidEvent { State(i32, i32), Gone(i32) }
struct UidDispatch(Arc<HintManagerService>);
impl TypedEventDispatcher<UidEvent> for UidDispatch {
    fn dispatch(&self, event: UidEvent) { self.try_dispatch(event).expect("Hint UID callback"); }
    fn try_dispatch(&self, event: UidEvent) -> Result<(), CallbackFailure> {
        let _guard = self.0.lock.enter();
        match event {
            UidEvent::State(uid, state) => {
                self.0.proc_states.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(uid, state);
                // No AppHintSession can be published by the selected startup implementation.
                // Therefore the original mActiveSessions.get(uid)==null branch returns here.
            }
            UidEvent::Gone(_uid) => {
                // Original null tokenMap returns BEFORE mProcStatesCache.delete(uid).
                // Positive-session close/traversal remains unimplemented with createSession.
            }
        }
        Ok(())
    }
}
impl UidObserver {
    fn post(&self, event: UidEvent) -> binder::Result<()> {
        let foreground = crate::native_fg_thread::FgThread::process_shared()
            .map_err(native_framework::native_handler_runtime::callback_failure_from_io)
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
        let owner = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("Hint constructor completed before registration").clone();
        match foreground.handler().typed(Arc::new(UidDispatch(owner))).send(event, MessageOptions {
            callback_token: Some(CallbackToken::new()), ..MessageOptions::default()
        }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // original Handler.post false ignored
            Err(HandlerError::CallbackFailed(original)) =>
                Err(native_framework::native_binder_death::failure::callback_failure_to_status(original)),
            Err(error) => Err(native_framework::native_binder_death::failure::callback_failure_to_status(
                CallbackFailure::new(error))),
        }
    }
}
impl RawUidObserverCallbacks for UidObserver {
    fn on_uid_state_changed(&self, uid: i32, state: i32, _: i64, _: i32) -> binder::Result<()> {
        self.post(UidEvent::State(uid, state))
    }
    fn on_uid_gone(&self, uid: i32, _: bool) -> binder::Result<()> { self.post(UidEvent::Gone(uid)) }
}

struct PullCallback(#[allow(dead_code)] Arc<HintManagerService>); // Original bound callback root.
impl StatsPullAtomCallback for PullCallback {
    fn on_pull_atom(&self, atom: i32, events: &mut Vec<StatsEvent>) -> binder::Result<i32> {
        if atom == ADPF_SYSTEM_COMPONENT_INFO {
            let sf = native_framework::native_system_properties::get_boolean("debug.sf.enable_adpf_cpu_hint", false)
                .map_err(CallbackFailure::new)
                .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
            let hwui = native_framework::native_system_properties::get_boolean("debug.hwui.use_hint_manager", false)
                .map_err(CallbackFailure::new)
                .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
            let mut event = Builder::new_builder();
            event.set_atom_id(ADPF_SYSTEM_COMPONENT_INFO);
            event.write_boolean(sf).write_boolean(hwui);
            events.push(event.build());
        }
        Ok(0)
    }
}
struct PullExecutor(HandlerExecutor);
impl StatsPullExecutor for PullExecutor {
    fn execute(&self, work: PullAtomWork) -> ScheduleOutcome {
        match self.0.execute_fallible_original(move || {
            let result = work.run();
            if result.is_normal() { Ok(()) }
            else { Err(unsafe { CallbackFailure::from_uncaught(result.clone_failure()) }) }
        }) {
            Ok(()) => ScheduleOutcome::Accepted,
            Err(failure) => ScheduleOutcome::Thrown(failure.into_future_completion().clone_failure()),
        }
    }
}

struct HintBinder(Arc<HintManagerService>);
fn endpoint(code: u32) -> Option<Endpoint> {
    let (method, trace) = match code {
        1 => ("createHintSession", "AIDL::java::IHintManager::createHintSession::server"),
        2 => ("getHintSessionPreferredRate", "AIDL::java::IHintManager::getHintSessionPreferredRate::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "com.android.server.power.hint.HintManagerService$BinderService",
        method_name: method, transaction_code: code as i32, trace_name: Some(trace) })
}
// Existing Binder.onTransact pre-header hook, not an Android owner-to-owner C API.
// ABI-INTEROP: android::Parcel::enforceInterface
extern "C" fn before_header(code: u32, _: *const c_void, _: *mut c_void, flags: u32,
    _: *mut c_void) -> *mut c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |entry|
        native_framework::native_framework_binder_dispatch_client::preopen(entry, flags))
}
impl Remotable for HintBinder {
    fn get_descriptor() -> &'static str { "android.os.IHintManager" }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            native_framework::native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("Hint Binder class initialized") }
    }
    fn on_transact(&self, code: TransactionCode, data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
        let mut dispatch = Transaction::enter(entry)?;
        let result = (|| {
            if code == 1 {
                // Stub decodes/checks the actual request before entering createHintSession,
                // even when its first statement takes the original unsupported-HAL null path.
                let decoded = (|| {
                    let _: Option<SpIBinder> = data.read()?;
                    let _: Option<Vec<i32>> = data.read()?;
                    let _: i64 = data.read()?;
                    if data.get_data_position() != data.get_data_size() { return Err(StatusCode::BAD_VALUE); }
                    Ok(())
                })();
                if let Err(error) = decoded { return dispatch.recover_parcel_decode_failure(error, reply); }
                if self.0.preferred_rate != -1 {
                    // Positive ADPF sessions are outside this bootstrap projection. Never
                    // answer null or accept a fake session on a supporting HAL.
                    return dispatch.recover_service_failure(&native_framework::native_binder_death::failure::callback_failure_to_status(
                        CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                            "HintManager positive AppHintSession path is not implemented"))), reply);
                }
            }
            if let Err(error) = native_framework::native_binder_death::proxy::write_no_exception(reply) {
                return dispatch.recover_service_failure(&error, reply);
            }
            if code == 1 { reply.write(&None::<SpIBinder>) }
            else { reply.write(&self.0.preferred_rate) }
        })();
        dispatch.finish(data, reply);
        result
    }
    fn on_dump(&self, _: &std::fs::File, _: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        Err(StatusCode::UNKNOWN_TRANSACTION)
    }
}
