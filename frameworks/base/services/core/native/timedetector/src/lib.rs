// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 TimeDetectorService startup and the reached latestNetworkTime query.
//! Strategy, config and NtpTrustedTime retain their original independent owners. Unreached
//! suggestion and management transactions remain outside this reached query path.

#[cfg(target_os = "android")]
use native_framework::native_core_oj;
mod config;
mod lifecycle;
mod settings_client;
pub use lifecycle::TimeDetectorLifecycle;
pub use settings_client::NativeTimeDetectorSettingsClient;
mod strategy;
mod r {
    include!(concat!(env!("OUT_DIR"), "/timedetector_resource_ids.rs"));
}

use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode};
use binder::{ExceptionCode, Interface, SpIBinder, Status, StatusCode};
use config::Accessor;
use native_framework::native_activity_thread_runtime::NativeSystemActivityThread;
use native_framework::native_context_impl::NativeApplicationContext;
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor};
use native_framework::native_ntp_trusted_time::NtpTrustedTime;
use native_framework::native_timedetector_client::{TimeDetectorLocal, UnixEpochTime, DESCRIPTOR, SERVICE_NAME};
use std::error::Error;
use std::ffi::c_void;
use std::sync::{Arc, Mutex, MutexGuard, Once};
use strategy::Strategy;

type Failure = Box<dyn Error + Send + Sync>;
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn missing(message: &'static str) -> Failure {
    Box::new(Status::new_exception_str(
        ExceptionCode::NULL_POINTER,
        Some(message),
    ))
}

struct Internal {
    _context: NativeApplicationContext,
    _handler: Handler,
    _accessor: Arc<Accessor>,
    strategy: Arc<Strategy>,
}
unsafe extern "C" fn release_internal(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Arc<Internal>>()));
}
unsafe extern "C" fn internal_latest_network(
    context: *mut c_void,
    complete: native_framework::native_timedetector_client::LatestNetworkTimeComplete,
    output: *mut c_void,
) {
    let state = &*context.cast::<Arc<Internal>>();
    match state.strategy.latest_network_suggestion() {
        Some((elapsed, epoch)) => complete(
            output,
            true,
            UnixEpochTime {
                elapsed_realtime_millis: elapsed,
                unix_epoch_time_millis: epoch,
            },
        ),
        None => complete(
            output,
            false,
            UnixEpochTime {
                elapsed_realtime_millis: 0,
                unix_epoch_time_millis: 0,
            },
        ),
    }
}
#[repr(C)]
struct InternalTable {
    latest_network_suggestion: unsafe extern "C" fn(
        *mut c_void,
        native_framework::native_timedetector_client::LatestNetworkTimeComplete,
        *mut c_void,
    ),
}
static INTERNAL_TABLE: InternalTable = InternalTable {
    latest_network_suggestion: internal_latest_network,
};

struct Core {
    _context: NativeApplicationContext,
    handler: Handler,
    _accessor: Arc<Accessor>,
    _strategy: Arc<Strategy>,
    ntp: NtpTrustedTime,
    listeners: Mutex<Vec<SpIBinder>>,
}

impl Core {
    fn latest_network_time(&self) -> Result<UnixEpochTime, CallbackFailure> {
        // API-34 TimeDetectorNetworkTimeHelper.isInUse() is the compile-time false branch.
        // This is the NtpTrustedTime singleton's volatile cached result, not the strategy's
        // separate network-suggestion history and not an NTP request.
        if let Some(result) = self.ntp.get_cached_time_result() {
            // Original NetworkTimeSuggestion construction validates the cached uncertainty
            // before returning its UnixEpochTime. This failure is outside the missing-fix PE.
            if result.uncertainty_millis < 0 {
                const MESSAGE: &[u16] = &[117,110,99,101,114,116,97,105,110,116,121,77,105,108,108,105,115,32,60,32,48];
                return Err(native_framework::native_throwable_sdk::illegal_argument_message(Some(MESSAGE)));
            }
            return Ok(UnixEpochTime { elapsed_realtime_millis: result.elapsed_realtime_millis,
                unix_epoch_time_millis: result.unix_epoch_millis });
        }
        // Original new ParcelableException(new DateTimeException(...)), on this caller.
        // A failed DateTime constructor is not a missing-fix success or a new wrapper.
        const MESSAGE: &[u16] = &[77,105,115,115,105,110,103,32,110,101,116,119,111,114,107,32,116,105,109,101,32,102,105,120];
        let result = unsafe { native_core_oj::native_throwable_sdk_owner::date_time_message(Some(MESSAGE)) };
        let cause = unsafe { native_framework::native_throwable_sdk::from_constructor(result) }?
            .into_callback_failure();
        Err(native_framework::native_parcelable_exception::ParcelableException::new(Some(&cause))?.into_failure())
    }

    fn configuration_changed_on_fg_thread(&self) -> Result<(), CallbackFailure> {
        // Original ArrayMap order is significant once addListener is paired. There is no
        // current listener registration producer; a nonempty table cannot be treated as empty.
        if !lock(&self.listeners).is_empty() {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "TimeDetector ITimeDetectorListener oneway notification is unfinished",
            )));
        }
        Ok(())
    }
}

unsafe extern "C" fn release_local(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Arc<Core>>()));
}
// Same-platform typed call from Stub.asInterface; no error traverses a C callback ABI.
unsafe fn local_latest_network(context: *mut c_void) -> Result<UnixEpochTime, CallbackFailure> {
    (&*context.cast::<Arc<Core>>()).latest_network_time()
}

static LOCAL_TABLE: TimeDetectorLocal = TimeDetectorLocal {
    latest_network_time: local_latest_network,
};

fn query_endpoint() -> native_framework::native_framework_binder_dispatch_client::Endpoint {
    native_framework::native_framework_binder_dispatch_client::Endpoint {
        binder_class: "com.android.server.timedetector.TimeDetectorService", method_name: "latestNetworkTime",
        transaction_code: native_framework::native_timedetector_client::LATEST_NETWORK_TIME_TRANSACTION as i32,
        trace_name: Some("AIDL::java::ITimeDetectorService::latestNetworkTime::server"),
    }
}
// ABI-INTEROP: ABBinder::onTransact
extern "C" fn before_query_header(code: u32, _: *const c_void, _: *mut c_void,
    flags: u32, _: *mut c_void) -> *mut c_void {
    if code == native_framework::native_timedetector_client::LATEST_NETWORK_TIME_TRANSACTION {
        native_framework::native_framework_binder_dispatch_client::preopen(query_endpoint(), flags)
    } else { std::ptr::null_mut() }
}

struct DetectorBinder(Arc<Core>);
impl Interface for DetectorBinder {}
impl Remotable for DetectorBinder {
    fn get_descriptor() -> &'static str {
        DESCRIPTOR
    }

    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            native_framework::native_framework_binder_dispatch_client::install_header_hooks(class, before_query_header);
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("ITimeDetectorService class") }
    }

    fn on_transact(
        &self,
        code: TransactionCode,
        data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>,
    ) -> Result<(), StatusCode> {
        if code == native_framework::native_timedetector_client::LATEST_NETWORK_TIME_TRANSACTION {
            let mut dispatch = native_framework::native_framework_binder_dispatch_client::Transaction::enter(query_endpoint())?;
            let result: Result<(), CallbackFailure> = (|| {
                use native_framework::native_binder_death::proxy::{write_int, write_long};
                let status = native_framework::native_binder_failure_sdk::status_to_callback_failure;
                native_framework::native_binder_failure_sdk::enforce_no_data_avail(data)?;
                let time = self.0.latest_network_time()?;
                native_framework::native_parcel_owner::write_no_exception(reply)?;
                write_int(reply, 1).map_err(status)?;
                write_long(reply, time.elapsed_realtime_millis).map_err(status)?;
                write_long(reply, time.unix_epoch_time_millis).map_err(status)
            })();
            if let Err(original) = result {
                return match unsafe { native_framework::native_binder_failure_sdk::recover_callback_failure(
                    dispatch.platform_session(), original, reply) } {
                    Ok(Ok(())) => { dispatch.finish(data, reply); Ok(()) },
                    Ok(Err(status)) => Err(status),
                    Err(original) => std::panic::panic_any(original),
                };
            }
            dispatch.finish(data, reply);
            return Ok(());
        }
        if (1..=11).contains(&code) {
            reply.write(&Status::new_exception_str(
                ExceptionCode::UNSUPPORTED_OPERATION,
                Some("ITimeDetectorService transaction outside paired startup/query path"),
            ))
        } else {
            Err(StatusCode::UNKNOWN_TRANSACTION)
        }
    }

    fn on_dump(&self, _file: &std::fs::File, _args: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        Err(StatusCode::UNKNOWN_TRANSACTION)
    }
}

/// The original Lifecycle.onStart composition, retaining the FgThread, config, strategy, local
/// service and published Binder identities through the same system_server process.
pub struct TimeDetectorService {
    _core: Arc<Core>,
    binder: SpIBinder,
}

impl TimeDetectorService {
    /// Runs original onStart order. A failure after local publication does not roll it back.
    pub fn start(
        context: NativeApplicationContext,
        thread: &NativeSystemActivityThread,
        settings: NativeTimeDetectorSettingsClient,
        device_config: SystemServerDeviceConfig,
    ) -> Result<Self, Failure> {
        let handler = crate::native_fg_thread::FgThread::process_shared()?.handler();
        let accessor = Accessor::new(context.clone(), settings, device_config)?;
        accessor.register_sources(thread)?;
        let strategy = Strategy::create(&context, handler.clone(), accessor.clone())?;

        // TimeDetectorInternalImpl is published before construction of the public service.
        let internal = Arc::new(Internal {
            _context: context.clone(),
            _handler: handler.clone(),
            _accessor: accessor.clone(),
            strategy: strategy.clone(),
        });
        unsafe {
            native_framework::native_local_services::add_service(
                "com.android.server.timedetector.TimeDetectorInternal",
                Box::into_raw(Box::new(internal)).cast(),
                (&INTERNAL_TABLE as *const InternalTable).cast(),
                release_internal,
            )?;
        }

        let ntp = NtpTrustedTime::get_instance(&context)?;
        let core = Arc::new(Core {
            _context: context,
            handler,
            _accessor: accessor.clone(),
            _strategy: strategy,
            ntp,
            listeners: Mutex::new(Vec::new()),
        });
        let service_listener = Arc::clone(&core);
        accessor.add_listener(Arc::new(move || {
            let owner = Arc::clone(&service_listener);
            match HandlerExecutor::new(&owner.handler)
                .execute_fallible(move || owner.configuration_changed_on_fg_thread())
            {
                Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
                Err(error) => Err(CallbackFailure::new(error)),
            }
        }));

        let binder = Binder::new(DetectorBinder(Arc::clone(&core))).as_binder();
        assert!(
            unsafe {
                native_framework::native_framework_binder_client::attach_interface(
                    &binder,
                    DESCRIPTOR,
                    Box::into_raw(Box::new(Arc::clone(&core))).cast(),
                    (&LOCAL_TABLE as *const TimeDetectorLocal).cast(),
                    release_local,
                )
            },
            "TimeDetector Binder local interface attachment"
        );
        native_framework::native_framework_service_manager::add_service(SERVICE_NAME, binder.clone())?;
        Ok(Self {
            _core: core,
            binder,
        })
    }

    /// Returns the exact Binder published as Context.TIME_DETECTOR_SERVICE.
    pub fn as_binder(&self) -> SpIBinder {
        self.binder.clone()
    }
}
