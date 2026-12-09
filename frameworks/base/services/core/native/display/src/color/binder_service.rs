// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IColorDisplayManager's reached pre-setup read operations. Mutations and the
//! remaining API are not implemented by this slice; no successful placeholder responses.
use super::{ColorDisplayService, lock};
use binder::{binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode}, Status, StatusCode};
use native_framework::native_framework_binder_dispatch_client::{Endpoint, Transaction};
use std::sync::{Arc, Once};
pub(super) struct ColorBinder(pub Arc<ColorDisplayService>);
fn endpoint(code: u32) -> Option<Endpoint> {
    let (method_name, trace_name) = match code {
        19 => ("isDisplayWhiteBalanceEnabled", "AIDL::java::IColorDisplayManager::isDisplayWhiteBalanceEnabled::server"),
        21 => ("isReduceBrightColorsActivated", "AIDL::java::IColorDisplayManager::isReduceBrightColorsActivated::server"),
        23 => ("getReduceBrightColorsStrength", "AIDL::java::IColorDisplayManager::getReduceBrightColorsStrength::server"),
        25 => ("getReduceBrightColorsOffsetFactor", "AIDL::java::IColorDisplayManager::getReduceBrightColorsOffsetFactor::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "com.android.server.display.color.ColorDisplayService$BinderService",
        method_name, transaction_code: code as i32, trace_name: Some(trace_name) })
}
extern "C" fn before_header(code: u32, _: *const std::ffi::c_void, _: *mut std::ffi::c_void,
    flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |entry| native_framework::native_framework_binder_dispatch_client::preopen(entry, flags))
}
impl Remotable for ColorBinder {
    fn get_descriptor() -> &'static str { "android.hardware.display.IColorDisplayManager" }
    fn on_dump(&self, _: &std::fs::File, _: &[&std::ffi::CStr]) -> std::result::Result<(), StatusCode> { Err(StatusCode::UNKNOWN_TRANSACTION) }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new(); static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe { let class = InterfaceClass::new::<Binder<Self>>();
            native_framework::native_framework_binder_dispatch_client::install_header_hooks(class, before_header); CLASS = Some(class); });
        unsafe { CLASS.expect("ColorDisplay Binder class") }
    }
    fn on_transact(&self, code: TransactionCode, data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>)
        -> std::result::Result<(), StatusCode> {
        let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
        let mut dispatch = Transaction::enter(entry)?;
        // Original getters clear identity, do not enforce a permission or mLock, and restore
        // before writing the reply. No-argument Java AIDL does not enforceNoDataAvail.
        enum Value { Bool(bool), Int(i32), Float(f32) }
        let value = {
            let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
            match code {
                19 => self.0.white_enabled().map(Value::Bool),
                21 => Ok(Value::Bool(lock(&self.0.state).reduce.tint.active())),
                23 => Ok(Value::Int(lock(&self.0.state).reduce.strength)),
                25 => { let state = lock(&self.0.state); let c = state.reduce.coefficients; Ok(Value::Float(c[0] + c[1] + c[2])) },
                _ => unreachable!(),
            }
        };
        let result = (|| match value {
            Ok(value) => { reply.write(&Status::ok())?;
                match value { Value::Bool(value) => reply.write(&value), Value::Int(value) => reply.write(&value), Value::Float(value) => reply.write(&value) } },
            Err(error) => dispatch.recover_service_failure(&Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE, Some(&error.to_string())), reply),
        })();
        dispatch.finish(data, reply); result
    }
}
