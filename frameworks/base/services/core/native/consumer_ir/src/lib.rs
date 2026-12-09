// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! API-34 ConsumerIrService: one SystemServer owner, original HAL order and Binder ABI.
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode};
use binder::{ExceptionCode, Interface, SpIBinder, Status, StatusCode, ThreadState};
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextPermissionEnforcer};
use native_framework::native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_monitor_client::Monitor;
use native_framework::native_power_manager_client::PowerWakeLock;
use std::{ffi::c_void, ptr::NonNull, sync::{Arc, Once}};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
const TAG: &str = "ConsumerIrService";
const FEATURE: &str = "android.hardware.consumerir";
const PERMISSION: &str = "android.permission.TRANSMIT_IR";

#[repr(C)]
#[derive(Clone, Copy)]
struct HalStatus { exception: i32, service_error: i32 }
extern "C" {
    fn native_consumer_ir_hal_open() -> *mut c_void;
    fn native_consumer_ir_hal_close(hal: *mut c_void);
    fn native_consumer_ir_hal_transmit(hal: *mut c_void, frequency: i32,
        pattern: *const i32, length: usize) -> HalStatus;
    fn native_consumer_ir_hal_frequencies(hal: *mut c_void, output: *mut *mut i32,
        length: *mut usize, is_null: *mut bool) -> HalStatus;
    fn native_consumer_ir_hal_free(output: *mut c_void);
}

struct Hal(NonNull<c_void>);
// The C++ HAL handle contains the original Binder/HIDL proxies; mHalLock serializes all calls.
unsafe impl Send for Hal {}
unsafe impl Sync for Hal {}
impl Drop for Hal { fn drop(&mut self) { unsafe { native_consumer_ir_hal_close(self.0.as_ptr()) } } }

/// The one SystemServer ConsumerIrService instance and its retained Context/HAL state.
pub struct ConsumerIrService {
    _context: NativeApplicationContext,
    enforcer: NativeContextPermissionEnforcer,
    _wake_lock: PowerWakeLock,
    hal: Option<Hal>,
    hal_lock: Monitor,
}
impl ConsumerIrService {
    /// Original SystemServer conditional caller constructs and then publishes `consumer_ir`.
    /// HAL discovery occurs before the feature/HAL consistency check and never creates a proxy
    /// service when neither AIDL nor HIDL is present.
    pub fn construct(context: NativeApplicationContext) -> Result<Arc<Self>> {
        // Generated Stub constructor retains the System Context's PermissionEnforcer first.
        let enforcer = context.permission_enforcer()?;
        let power = context.power_manager()?.ok_or_else(||
            Status::new_exception_str(ExceptionCode::NULL_POINTER,
                Some("ConsumerIrService PowerManager is null")))?;
        let wake_lock = power.new_wake_lock(1, TAG)?; // PARTIAL_WAKE_LOCK
        wake_lock.set_reference_counted(true);
        let hal = NonNull::new(unsafe { native_consumer_ir_hal_open() }).map(Hal);
        let packages = context.package_manager()?.ok_or_else(||
            Status::new_exception_str(ExceptionCode::NULL_POINTER,
                Some("ConsumerIrService PackageManager is null")))?;
        let feature = packages.has_system_feature(Some(FEATURE), 0)?;
        if feature && hal.is_none() {
            return Err("FEATURE_CONSUMER_IR present, but no IR HAL loaded!".into());
        }
        if !feature && hal.is_some() {
            return Err("IR HAL present, but FEATURE_CONSUMER_IR is not set!".into());
        }
        Ok(Arc::new(Self { _context: context, enforcer, _wake_lock: wake_lock,
            hal, hal_lock: Monitor::new() }))
    }

    /// The original Framework `IConsumerIrService` Binder published by SystemServer.
    pub fn binder(self: &Arc<Self>) -> SpIBinder {
        Binder::new(ServiceBinder(self.clone())).as_binder()
    }
    fn has_ir_emitter(&self) -> bool { self.hal.is_some() }
    fn enforce_transmit_ir(&self) -> binder::Result<()> {
        self.enforcer.enforce_permission(PERMISSION,
            ThreadState::get_calling_pid(), ThreadState::get_calling_uid() as i32)
    }
    fn require_hal(&self) -> binder::Result<&Hal> {
        self.hal.as_ref().ok_or_else(|| Status::new_exception_str(
            ExceptionCode::UNSUPPORTED_OPERATION, Some("IR emitter not available")))
    }
    fn transmit(&self, frequency: i32, pattern: Option<Vec<i32>>) -> binder::Result<()> {
        // Generated Stub's @EnforcePermission runs before the Java method body.
        self.enforce_transmit_ir()?;
        let pattern = pattern.ok_or_else(|| Status::new_exception_str(
            ExceptionCode::NULL_POINTER, Some("IR pattern is null")))?;
        let mut total = 0i64;
        for slice in &pattern {
            if *slice <= 0 { return Err(Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT,
                Some("Non-positive IR slice"))); }
            total += i64::from(*slice);
        }
        if total > 2_000_000 { return Err(Status::new_exception_str(
            ExceptionCode::ILLEGAL_ARGUMENT, Some("IR pattern too long"))); }
        let hal = self.require_hal()?;
        let _guard = self.hal_lock.enter();
        let result = unsafe { native_consumer_ir_hal_transmit(hal.0.as_ptr(), frequency,
            pattern.as_ptr(), pattern.len()) };
        if result.exception == -129 { // The original catches only HAL RemoteException.
            native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM, TAG,
                &format!("Error transmitting frequency: {frequency}"));
            return Ok(());
        }
        hal_status(result)
    }
    fn carrier_frequencies(&self) -> binder::Result<Option<Vec<i32>>> {
        self.enforce_transmit_ir()?;
        let hal = self.require_hal()?;
        let _guard = self.hal_lock.enter();
        let mut output = std::ptr::null_mut();
        let mut length = 0usize;
        let mut is_null = false;
        let result = unsafe { native_consumer_ir_hal_frequencies(hal.0.as_ptr(), &mut output,
            &mut length, &mut is_null) };
        if result.exception == -129 { return Ok(None); } // Original RemoteException catch.
        hal_status(result)?;
        if is_null { return Ok(None); }
        let values = if length == 0 { Vec::new() } else {
            // HAL bridge owns the allocation until copied, including on future owner teardown.
            let values = unsafe { std::slice::from_raw_parts(output, length).to_vec() };
            unsafe { native_consumer_ir_hal_free(output.cast()) };
            values
        };
        Ok(Some(values))
    }
}

fn hal_status(status: HalStatus) -> binder::Result<()> {
    let error = match status.exception {
        0 => return Ok(()),
        -7 => Status::new_exception_str(ExceptionCode::UNSUPPORTED_OPERATION,
            Some("Consumer IR HAL unsupported operation")),
        -3 => Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT,
            Some("Consumer IR HAL illegal argument")),
        -8 => Status::new_service_specific_error_str(status.service_error,
            Some("Consumer IR HAL service error")),
        _ => Status::new_exception_str(ExceptionCode::ILLEGAL_STATE,
            Some("Consumer IR HAL failure")),
    };
    Err(error)
}

struct ServiceBinder(Arc<ConsumerIrService>);
fn endpoint(code: u32) -> Option<Endpoint> {
    let method = match code {
        1 => "hasIrEmitter", 2 => "transmit", 3 => "getCarrierFrequencies", _ => return None,
    };
    Some(Endpoint { binder_class: "com.android.server.ConsumerIrService", method_name: method,
        transaction_code: code as i32, trace_name: None })
}
extern "C" fn before_header(code: u32, _: *const c_void, _: *mut c_void, flags: u32,
    _: *mut c_void) -> *mut c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |entry|
        native_framework::native_framework_binder_dispatch_client::preopen(entry, flags))
}
impl Remotable for ServiceBinder {
    fn get_descriptor() -> &'static str { "android.hardware.IConsumerIrService" }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            native_framework::native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("ConsumerIrService Binder class") }
    }
    fn on_dump(&self, _: &std::fs::File, _: &[&std::ffi::CStr]) -> std::result::Result<(), StatusCode> {
        Ok(()) // Original Stub inherits Binder's empty dump.
    }
    fn on_transact(&self, code: TransactionCode, data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>) -> std::result::Result<(), StatusCode> {
        let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
        let mut dispatch = Transaction::enter(entry)?;
        let result = (|| {
            let arguments = if code == 2 {
                let decoded = (|| {
                    let package: Option<String> = data.read()?;
                    let frequency: i32 = data.read()?;
                    let pattern: Option<Vec<i32>> = data.read()?;
                    if data.get_data_position() != data.get_data_size() {
                        return Err(StatusCode::BAD_VALUE);
                    }
                    Ok((package, frequency, pattern))
                })();
                match decoded {
                    Ok(value) => Some(value),
                    Err(error) => return dispatch.recover_parcel_decode_failure(error, reply),
                }
            } else { None }; // API-34 generator does not enforceNoDataAvail on no-arg methods.
            match code {
                1 => { reply.write(&Status::ok())?; reply.write(&self.0.has_ir_emitter()) },
                2 => {
                    let (_, frequency, pattern) = arguments.expect("transmit decoded arguments");
                    match self.0.transmit(frequency, pattern) {
                        Ok(()) => reply.write(&Status::ok()),
                        Err(error) => dispatch.recover_service_failure(&error, reply),
                    }
                },
                3 => match self.0.carrier_frequencies() {
                    Ok(values) => { reply.write(&Status::ok())?; reply.write(&values) },
                    Err(error) => dispatch.recover_service_failure(&error, reply),
                },
                _ => unreachable!(),
            }
        })();
        dispatch.finish(data, reply);
        result
    }
}
