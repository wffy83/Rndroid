// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! WifiFrameworkInitializer and WifiManager original process-local owner, API 34.
//! The Context fetcher owns getServiceOrThrow/FEATURE_WIFI and calls this only if both pass.
#![allow(missing_docs)]

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode,
    FLAG_ONEWAY}, Interface, SpIBinder, Status, StatusCode};
use crate::native_binder_death::{self, proxy};
use crate::native_binder_process::BinderCallingIdentity;
use crate::native_context_impl::ManagerOuterContext;
use crate::native_framework_binder_dispatch_client::{self, Endpoint, Transaction};
use crate::native_handler_runtime::{CallbackFailure, HandlerThread, MessageQueue, THREAD_PRIORITY_DEFAULT};
use once_cell::sync::Lazy;
use std::{ffi::c_void, sync::{Arc, Mutex, Once}};

// NoPreloadHolder.INSTANCE: this stays process-wide, lazy, and owns exactly one HandlerThread.
// A constructor failure after getInstanceLooper does not stop this original static thread.
static WIFI_MANAGER_THREAD: Lazy<Mutex<Option<HandlerThread>>> = Lazy::new(|| Mutex::new(None));
const WIFI_SERVICE_DESCRIPTOR: &str = "android.net.wifi.IWifiManager";

fn get_instance_looper() -> std::io::Result<Option<MessageQueue>> {
    let mut thread = WIFI_MANAGER_THREAD.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if thread.is_none() {
        *thread = Some(HandlerThread::start("WifiManagerThread", THREAD_PRIORITY_DEFAULT)?);
    }
    Ok(thread.as_ref().expect("started WifiManagerThread").looper_queue())
}

pub type EnergyCalculatorCallback =
    dyn Fn(i64, i64, i64) -> Result<i64, CallbackFailure> + Send + Sync;
pub type ActivityInfoCallback =
    dyn Fn(Option<WifiActivityEnergyInfo>) -> Result<(), CallbackFailure> + Send + Sync;

/// The fields on the original Parcelable wire and its calculated CREATOR result.
#[derive(Clone, Copy)]
pub struct WifiActivityEnergyInfo {
    pub timestamp_ms: i64,
    pub stack_state: i32,
    pub tx_duration_ms: i64,
    pub rx_duration_ms: i64,
    pub scan_duration_ms: i64,
    pub idle_duration_ms: i64,
    pub energy_used_uj: i64,
}

/// Context-cached reference to the original WifiManager fields.
#[derive(Clone)]
pub struct WifiManager(Arc<WifiManagerFields>);

struct WifiManagerFields {
    _context: Arc<ManagerOuterContext>,
    service: SpIBinder,
    _looper: Option<MessageQueue>,
    _target_sdk_version: i32,
    _verbose_logging_enabled: bool,
}

const ACTIVITY_LISTENER_DESCRIPTOR: &str =
    "android.net.wifi.IOnWifiActivityEnergyInfoListener";
const ACTIVITY_CALLBACK_ENDPOINT: Endpoint = Endpoint {
    binder_class: "android.net.wifi.IOnWifiActivityEnergyInfoListener$Stub",
    method_name: "onWifiActivityEnergyInfo", transaction_code: 1,
    trace_name: Some("AIDL::java::IOnWifiActivityEnergyInfoListener::onWifiActivityEnergyInfo::server"),
};
// ABI-INTEROP: JavaBBinder
extern "C" fn before_activity_header(code: u32, _: *const c_void, _: *mut c_void,
    flags: u32, _: *mut c_void) -> *mut c_void {
    if code == 1 { native_framework_binder_dispatch_client::preopen(ACTIVITY_CALLBACK_ENDPOINT, flags) }
    else { std::ptr::null_mut() }
}


struct ActivityCallbackBinder {
    // The original Parcelable CREATOR reads PowerProfile before entering proxy.mLock.
    energy: Arc<EnergyCalculatorCallback>,
    listener: Mutex<Option<Arc<ActivityInfoCallback>>>,
}
impl Interface for ActivityCallbackBinder {}

enum ActivityDecodeFailure {
    Parcel(StatusCode),
    Creator(Status),
}

impl Remotable for ActivityCallbackBinder {
    fn get_descriptor() -> &'static str { ACTIVITY_LISTENER_DESCRIPTOR }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            native_framework_binder_dispatch_client::install_header_hooks(class, before_activity_header);
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("IOnWifiActivityEnergyInfoListener class") }
    }
    fn on_transact(
        &self,
        code: TransactionCode,
        data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>,
    ) -> Result<(), StatusCode> {
        if code != 1 { return Err(StatusCode::UNKNOWN_TRANSACTION); }
        let mut dispatch = Transaction::enter(ACTIVITY_CALLBACK_ENDPOINT)?;
        let decoded = self.read_activity_info(data);
        let result = match decoded {
            Err(ActivityDecodeFailure::Parcel(error)) =>
                dispatch.recover_parcel_decode_failure(error, reply),
            Err(ActivityDecodeFailure::Creator(error)) =>
                dispatch.recover_service_failure(&error, reply),
            Ok(info) => {
                let listener = self.listener.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).take();
                let outcome = if let Some(listener) = listener {
                    // Original proxy clears its Executor/Listener under mLock, then clears
                    // Binder identity and executes the BSS direct executor outside the lock.
                    let _identity = BinderCallingIdentity::clear();
                    listener(info).map_err(native_binder_death::failure::callback_failure_to_status)
                } else { Ok(()) };
                match outcome {
                    Ok(()) => Ok(()),
                    Err(error) => dispatch.recover_service_failure(&error, reply),
                }
            }
        };
        dispatch.finish(data, reply);
        result
    }
    fn on_dump(&self, _file: &std::fs::File, _args: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        Err(StatusCode::UNKNOWN_TRANSACTION)
    }
}
impl ActivityCallbackBinder {
    fn read_activity_info(&self, data: &BorrowedParcel<'_>)
        -> Result<Option<WifiActivityEnergyInfo>, ActivityDecodeFailure> {
        let present = data.read::<i32>().map_err(ActivityDecodeFailure::Parcel)?;
        if present == 0 {
            if data.get_data_position() != data.get_data_size() {
                return Err(ActivityDecodeFailure::Parcel(StatusCode::BAD_VALUE));
            }
            return Ok(None);
        }
        let timestamp_ms = data.read::<i64>().map_err(ActivityDecodeFailure::Parcel)?;
        let stack_state = data.read::<i32>().map_err(ActivityDecodeFailure::Parcel)?;
        let tx_duration_ms = data.read::<i64>().map_err(ActivityDecodeFailure::Parcel)?;
        let rx_duration_ms = data.read::<i64>().map_err(ActivityDecodeFailure::Parcel)?;
        let scan_duration_ms = data.read::<i64>().map_err(ActivityDecodeFailure::Parcel)?;
        let idle_duration_ms = data.read::<i64>().map_err(ActivityDecodeFailure::Parcel)?;
        if data.get_data_position() != data.get_data_size() {
            return Err(ActivityDecodeFailure::Parcel(StatusCode::BAD_VALUE));
        }
        // A CREATOR failure is delivered before the proxy callback and before clearing identity.
        let energy_used_uj = (self.energy)(tx_duration_ms, rx_duration_ms, idle_duration_ms)
            .map_err(native_binder_death::failure::callback_failure_to_status)
            .map_err(ActivityDecodeFailure::Creator)?;
        Ok(Some(WifiActivityEnergyInfo { timestamp_ms, stack_state, tx_duration_ms,
            rx_duration_ms, scan_duration_ms, idle_duration_ms, energy_used_uj }))
    }
}

impl WifiManagerFields {
    fn service_long(&self, code: u32) -> binder::Result<i64> {
        let descriptor = WIFI_SERVICE_DESCRIPTOR.to_utf16_vec();
        let reply = proxy::transact_with_descriptor(
            &self.service, &descriptor, code, 0, true, |_parcel: BorrowedParcel<'_>| Ok(()),
        )?.parcel.expect("synchronous IWifiManager reply");
        proxy::read_exception(reply.borrowed_ref())?;
        reply.borrowed_ref().read::<i64>().map_err(Status::from)
    }

    fn service_int(&self, code: u32) -> binder::Result<i32> {
        let descriptor = WIFI_SERVICE_DESCRIPTOR.to_utf16_vec();
        let reply = proxy::transact_with_descriptor(
            &self.service, &descriptor, code, 0, true, |_parcel: BorrowedParcel<'_>| Ok(()),
        )?.parcel.expect("synchronous IWifiManager reply");
        proxy::read_exception(reply.borrowed_ref())?;
        reply.borrowed_ref().read::<i32>().map_err(Status::from)
    }
}

impl WifiManager {
    /// Constructs the manager after the Context has found the Binder and checked FEATURE_WIFI.
    pub(crate) fn new(
        context: Arc<ManagerOuterContext>,
        service: SpIBinder,
        read_target_sdk: impl FnOnce() -> Result<i32, CallbackFailure>,
    ) -> Result<Self, CallbackFailure> {
        let looper = get_instance_looper().map_err(CallbackFailure::new)?;
        let target_sdk = read_target_sdk()?;
        let mut fields = WifiManagerFields {
            _context: context,
            service,
            _looper: looper,
            _target_sdk_version: target_sdk,
            _verbose_logging_enabled: false,
        };
        // updateVerboseLoggingEnabledFromService, IWifiManager transaction 98.
        fields._verbose_logging_enabled = fields.service_int(98)
            .map_err(native_binder_death::failure::status_to_callback_failure)? > 0;
        Ok(Self(Arc::new(fields)))
    }

    /// Original WIFI_FEATURE_LINK_LAYER_STATS bit query, IWifiManager transaction 1.
    pub fn is_enhanced_power_reporting_supported(&self) -> binder::Result<bool> {
        self.0.service_long(1).map(|features| features & (1_i64 << 16) != 0)
    }

    /// Transfers the calculator and one-shot listener into the original callback Binder.
    pub fn get_wifi_activity_energy_info_async(
        &self,
        energy: Arc<EnergyCalculatorCallback>,
        listener: Arc<ActivityInfoCallback>,
    ) -> binder::Result<()> {
        let callback = Binder::new(ActivityCallbackBinder {
            energy,
            listener: Mutex::new(Some(listener)),
        }).as_binder();
        let descriptor = WIFI_SERVICE_DESCRIPTOR.to_utf16_vec();
        // getWifiActivityEnergyInfoAsync, IWifiManager transaction 2 (one-way).
        proxy::transact_with_descriptor(
            &self.0.service, &descriptor, 2, FLAG_ONEWAY, false,
            |mut parcel| parcel.write(&Some(callback)),
        ).map(|_| ())
    }
}
