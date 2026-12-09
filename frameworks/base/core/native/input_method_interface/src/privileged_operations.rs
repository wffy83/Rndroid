// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original privileged-operations Binder identity passed in IInputMethod.InitParams.
//! Required methods dispatch to the same IMMS and token; this owns no service state.
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY,
    Proxy, TransactionCode};
use binder::{declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::CallbackFailure;
use crate::native_ime_tracker_token::Token;
use std::sync::Arc;

/// Original generated descriptor.
pub const DESCRIPTOR: &str = "com.android.internal.inputmethod.IInputMethodPrivilegedOperations";
const SET_IME_WINDOW_STATUS: TransactionCode = FIRST_CALL_TRANSACTION;
const REPORT_START_INPUT: TransactionCode = FIRST_CALL_TRANSACTION + 1;
const REPORT_FULLSCREEN: TransactionCode = FIRST_CALL_TRANSACTION + 3;
const HIDE_MY_SOFT_INPUT: TransactionCode = FIRST_CALL_TRANSACTION + 6;
const APPLY_IME_VISIBILITY: TransactionCode = FIRST_CALL_TRANSACTION + 13;

/// No default callback successes; the constructor's actual IMMS supplies the bodies.
pub trait IInputMethodPrivilegedOperations: Interface {
    /// Original Object.toString of this interface allocation, used by set's
    /// duplicate-operation diagnostic, not its underlying Binder token.
    fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure>;
    /// Original setImeWindowStatusAsync(vis,backDisposition).
    fn set_ime_window_status(&self, visibility: i32, back_disposition: i32)
        -> Result<(), CallbackFailure>;
    /// Original reportStartInputAsync(nullable startInputToken).
    fn report_start_input(&self, token: Option<SpIBinder>) -> Result<(), CallbackFailure>;
    /// Original reportFullscreenModeAsync(fullscreen).
    fn report_fullscreen(&self, fullscreen: bool) -> Result<(), CallbackFailure>;
    /// Original oneway IME acknowledgement, scoped to this privileged Binder's token.
    fn apply_ime_visibility(&self, window: Option<SpIBinder>, visible: bool,
        stats: Option<Arc<Token>>) -> Result<(), CallbackFailure>;
    /// Original hideMySoftInput(flags, reason, future); `future` is the caller's remote
    /// IAndroidFuture Binder, completed after the hide.
    fn hide_my_soft_input(&self, flags: i32, reason: i32, future: Option<SpIBinder>)
        -> Result<(), CallbackFailure>;
}
declare_binder_interface! {
    IInputMethodPrivilegedOperations[DESCRIPTOR] {
        native: BnInputMethodPrivilegedOperations(on_transact),
        proxy: BpInputMethodPrivilegedOperations {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure,
    }
}
impl IInputMethodPrivilegedOperations for Binder<BnInputMethodPrivilegedOperations> {
    fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        self.0.to_string_utf16()
    }
    fn set_ime_window_status(&self, visibility: i32, back_disposition: i32)
        -> Result<(), CallbackFailure> { self.0.set_ime_window_status(visibility, back_disposition) }
    fn report_start_input(&self, token: Option<SpIBinder>) -> Result<(), CallbackFailure> {
        self.0.report_start_input(token)
    }
    fn report_fullscreen(&self, fullscreen: bool) -> Result<(), CallbackFailure> {
        self.0.report_fullscreen(fullscreen)
    }
    fn apply_ime_visibility(&self, window: Option<SpIBinder>, visible: bool,
        stats: Option<Arc<Token>>) -> Result<(), CallbackFailure> {
        self.0.apply_ime_visibility(window, visible, stats)
    }
    fn hide_my_soft_input(&self, flags: i32, reason: i32, future: Option<SpIBinder>)
        -> Result<(), CallbackFailure> { self.0.hide_my_soft_input(flags, reason, future) }
}
impl BpInputMethodPrivilegedOperations {
    fn send<F>(&self, code: TransactionCode, write: F) -> Result<(), CallbackFailure>
    where F: FnOnce(BorrowedParcel<'_>) -> binder::Result<()> {
        let result = native_binder_death::proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), code, FLAG_ONEWAY, false, write)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        drop(result);
        Ok(())
    }
}
impl IInputMethodPrivilegedOperations for BpInputMethodPrivilegedOperations {
    fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        // This is the actual generated Proxy allocation's Object identity,
        // not BinderProxy.toString or a newly looked-up IMMS.
        Ok(format!("com.android.internal.inputmethod.IInputMethodPrivilegedOperations$Stub$Proxy@{:x}",
            self as *const Self as usize as u32).to_utf16_vec())
    }
    fn set_ime_window_status(&self, visibility: i32, back_disposition: i32)
        -> Result<(), CallbackFailure> {
        self.send(SET_IME_WINDOW_STATUS, |mut parcel| {
            native_binder_death::proxy::write_int(&mut parcel, visibility)?;
            native_binder_death::proxy::write_int(&mut parcel, back_disposition)
        })
    }
    fn report_start_input(&self, token: Option<SpIBinder>) -> Result<(), CallbackFailure> {
        self.send(REPORT_START_INPUT, |mut parcel|
            native_binder_death::proxy::write_strong_binder(&mut parcel, token.as_ref()))
    }
    fn report_fullscreen(&self, fullscreen: bool) -> Result<(), CallbackFailure> {
        self.send(REPORT_FULLSCREEN, |mut parcel|
            native_binder_death::proxy::write_int(&mut parcel, i32::from(fullscreen)))
    }
    fn apply_ime_visibility(&self, window: Option<SpIBinder>, visible: bool,
        stats: Option<Arc<Token>>) -> Result<(), CallbackFailure> {
        self.send(APPLY_IME_VISIBILITY, |mut parcel| {
            native_binder_death::proxy::write_strong_binder(&mut parcel, window.as_ref())?;
            native_binder_death::proxy::write_int(&mut parcel, i32::from(visible))?;
            crate::native_ime_tracker_token::write_typed(&mut parcel, stats.as_deref())
        })
    }
    fn hide_my_soft_input(&self, flags: i32, reason: i32, future: Option<SpIBinder>)
        -> Result<(), CallbackFailure> {
        self.send(HIDE_MY_SOFT_INPUT, |mut parcel| {
            use native_binder_death::proxy::write_int;
            write_int(&mut parcel, flags)?;
            write_int(&mut parcel, reason)?;
            // writeTypedObject(not-done AndroidFuture): present, done=false, IAndroidFuture.
            match future {
                None => write_int(&mut parcel, 0),
                Some(future) => {
                    write_int(&mut parcel, 1)?;
                    write_int(&mut parcel, 0)?;
                    native_binder_death::proxy::write_strong_binder(&mut parcel, Some(&future))
                }
            }
        })
    }
}
/// Original asInterface local direct call, otherwise proxy around the same Binder.
pub fn from_binder(binder: SpIBinder)
    -> binder::Result<Strong<dyn IInputMethodPrivilegedOperations>> {
    if let Ok(local) = Binder::<BnInputMethodPrivilegedOperations>::try_from(binder.clone()) {
        return Ok(Strong::new(Box::new(local)));
    }
    Ok(Strong::new(Box::new(BpInputMethodPrivilegedOperations::from_binder(binder)?)))
}
fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let (method, trace) = match code {
        SET_IME_WINDOW_STATUS => ("setImeWindowStatusAsync",
            "AIDL::java::IInputMethodPrivilegedOperations::setImeWindowStatusAsync::server"),
        REPORT_START_INPUT => ("reportStartInputAsync",
            "AIDL::java::IInputMethodPrivilegedOperations::reportStartInputAsync::server"),
        REPORT_FULLSCREEN => ("reportFullscreenModeAsync",
            "AIDL::java::IInputMethodPrivilegedOperations::reportFullscreenModeAsync::server"),
        HIDE_MY_SOFT_INPUT => ("hideMySoftInput",
            "AIDL::java::IInputMethodPrivilegedOperations::hideMySoftInput::server"),
        APPLY_IME_VISIBILITY => ("applyImeVisibilityAsync",
            "AIDL::java::IInputMethodPrivilegedOperations::applyImeVisibilityAsync::server"),
        _ => return None,
    };
    Some(Endpoint {
        binder_class: "com.android.server.inputmethod.InputMethodManagerService$InputMethodPrivilegedOperationsImpl",
        method_name: method, transaction_code: code as i32, trace_name: Some(trace),
    })
}
fn on_transact(service: &dyn IInputMethodPrivilegedOperations, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(entry)?;
    let result = (|| {
        use native_binder_death::proxy::{read_int, read_strong_binder};
        match code {
            SET_IME_WINDOW_STATUS => {
                let visibility = read_int(data);
                let disposition = read_int(data);
                crate::native_parcel_owner::enforce_no_data_avail(data)?;
                service.set_ime_window_status(visibility, disposition)
            },
            REPORT_START_INPUT => {
                let token = read_strong_binder(data);
                crate::native_parcel_owner::enforce_no_data_avail(data)?;
                service.report_start_input(token)
            },
            REPORT_FULLSCREEN => {
                let fullscreen = read_int(data) != 0;
                crate::native_parcel_owner::enforce_no_data_avail(data)?;
                service.report_fullscreen(fullscreen)
            },
            HIDE_MY_SOFT_INPUT => {
                let flags = read_int(data);
                let reason = read_int(data);
                let future = if read_int(data) != 0 {
                    if read_int(data) != 0 {
                        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                            "Unpaired: original already-done AndroidFuture argument")));
                    }
                    read_strong_binder(data)
                } else { None };
                crate::native_parcel_owner::enforce_no_data_avail(data)?;
                service.hide_my_soft_input(flags, reason, future)
            },
            APPLY_IME_VISIBILITY => {
                let window = read_strong_binder(data);
                let visible = read_int(data) != 0;
                let stats = crate::native_ime_tracker_token::read_typed(data)?;
                crate::native_parcel_owner::enforce_no_data_avail(data)?;
                service.apply_ime_visibility(window, visible, stats)
            },
            _ => unreachable!("endpoint checked the selected transaction"),
        }
    })();
    super::finish_dispatch(&mut dispatch, result, data, reply)
}
fn configure(class: binder::binder_impl::InterfaceClass) {
    // API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
    extern "C" fn before_header(code: u32, _: *const std::ffi::c_void,
        _: *mut std::ffi::c_void, flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
        endpoint(code).map_or(std::ptr::null_mut(), |entry|
            native_framework_binder_dispatch_client::preopen(entry, flags))
    }
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}
