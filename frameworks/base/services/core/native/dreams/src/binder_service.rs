// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IDreamManager queries on the same owner as DreamManagerInternal.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_dream_manager_service::DreamManagerService;
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode};
use binder::{ExceptionCode, Status, StatusCode};
use native_framework::native_framework_binder_dispatch_client::{Endpoint, Transaction};
use std::{ffi::{c_void, CString}, sync::{Arc, Once}};

pub(in crate::native_dream_manager_service) struct DreamBinder(pub(in crate::native_dream_manager_service) Arc<DreamManagerService>);
impl DreamBinder {
    fn check_permission(&self, permission: &str) -> binder::Result<()> {
        if self.0.context.check_calling_or_self_permission(permission)? != 0 {
            let message = CString::new(format!("Access denied to process: {}, must have permission {}",
                binder::ThreadState::get_calling_pid(), permission)).unwrap();
            return Err(Status::new_exception(ExceptionCode::SECURITY, Some(&message)));
        }
        Ok(())
    }
    fn is_dreaming(&self, include_preview: bool) -> binder::Result<bool> {
        self.check_permission("android.permission.READ_DREAM_STATE")?;
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        Ok(self.0.is_dreaming(include_preview))
    }
    fn awaken(&self) -> binder::Result<()> {
        self.check_permission("android.permission.WRITE_DREAM_STATE")?;
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let power = self.0.power.as_ref().ok_or_else(|| Status::new_exception_str(
            ExceptionCode::NULL_POINTER, None::<&str>))?;
        let now = native_framework::native_handler_runtime::uptime_millis() as i64;
        power.user_activity(now, false)?;
        self.0.stop_dream(false, "request awaken").map_err(|error| {
            let failure = native_framework::native_handler_runtime::CallbackFailure::from_boxed(error);
            native_framework::native_binder_death::failure::callback_failure_to_status(failure)
        })
    }
}

/// Original IDreamManager.asInterface/isDreaming for the same services product.
/// A local DreamBinder calls the actual owner directly; other Binder objects
/// use the original descriptor/wire and exception reader, without a type probe.
pub fn is_dreaming_from_binder(service: &binder::SpIBinder)
    -> Result<bool, native_framework::native_binder_death::failure::BinderTransactionFailure> {
    use native_framework::native_binder_death::failure::{BinderTransactionFailure,
        read_exception, status_to_callback_failure, transact_with_descriptor};
    if let Ok(local) = Binder::<DreamBinder>::try_from(service.clone()) {
        return local.is_dreaming(false).map_err(|status| BinderTransactionFailure {
            remote_exception: native_framework::native_binder_death::is_remote_aidl_exception_status(&status),
            failure: status_to_callback_failure(status),
        });
    }
    let reply = transact_with_descriptor(service,
        &"android.service.dreams.IDreamManager".to_utf16_vec(),
        7, 0, true, |_| Ok(()))?;
    let parcel = reply.parcel.as_ref().ok_or_else(|| BinderTransactionFailure {
        failure: native_framework::native_throwable_sdk::null_pointer_failure(),
        remote_exception: false,
    })?;
    read_exception(parcel.borrowed_ref())?;
    Ok(native_framework::native_binder_death::proxy::read_int(parcel.borrowed_ref()) != 0)
}

/// IDreamManager.awaken from PhoneWindowManager, with the original checked
/// RemoteException distinction on local or remote Binder.
pub fn awaken_from_binder(service: &binder::SpIBinder)
    -> Result<(), native_framework::native_binder_death::failure::BinderTransactionFailure> {
    use native_framework::native_binder_death::failure::{BinderTransactionFailure,
        read_exception, status_to_callback_failure, transact_with_descriptor};
    if let Ok(local) = Binder::<DreamBinder>::try_from(service.clone()) {
        return local.awaken().map_err(|status| BinderTransactionFailure {
            remote_exception: native_framework::native_binder_death::is_remote_aidl_exception_status(&status),
            failure: status_to_callback_failure(status),
        });
    }
    let result = transact_with_descriptor(service,
        &"android.service.dreams.IDreamManager".to_utf16_vec(), 2, 0, true, |_| Ok(()))?;
    let parcel = result.parcel.as_ref().ok_or_else(|| BinderTransactionFailure {
        failure: native_framework::native_throwable_sdk::null_pointer_failure(),
        remote_exception: false,
    })?;
    read_exception(parcel.borrowed_ref())
}
fn endpoint(code: u32) -> Option<Endpoint> {
    let (method, trace) = match code {
        2 => ("awaken", "AIDL::java::IDreamManager::awaken::server"),
        7 => ("isDreaming", "AIDL::java::IDreamManager::isDreaming::server"),
        8 => ("isDreamingOrInPreview", "AIDL::java::IDreamManager::isDreamingOrInPreview::server"),
        9 => ("finishSelf", "AIDL::java::IDreamManager::finishSelf::server"),
        10 => ("startDozing", "AIDL::java::IDreamManager::startDozing::server"),
        11 => ("stopDozing", "AIDL::java::IDreamManager::stopDozing::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "com.android.server.dreams.DreamManagerService$BinderService",
        method_name: method, transaction_code: code as i32, trace_name: Some(trace) })
}
extern "C" fn before_header(code: u32, _: *const c_void, _: *mut c_void, flags: u32,
    _: *mut c_void) -> *mut c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |entry|
        native_framework::native_framework_binder_dispatch_client::preopen(entry, flags))
}
impl Remotable for DreamBinder {
    fn get_descriptor() -> &'static str { "android.service.dreams.IDreamManager" }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            native_framework::native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("Dream Binder class initialized") }
    }
    fn on_transact(&self, code: TransactionCode, data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
        let mut dispatch = Transaction::enter(entry)?;
        let queried = match code {
            2 => self.awaken().map(|()| None),
            7 | 8 => self.is_dreaming(code == 8).map(Some),
            9..=11 => {
                let token: Option<binder::SpIBinder> = data.read()?;
                let immediate: Option<bool> = if code == 9 { Some(data.read()?) } else { None };
                let override_state: Option<(i32, i32)> = if code == 10 {
                    Some((data.read()?, data.read()?))
                } else {
                    None
                };
                match token {
                    None => Err(Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT,
                        Some("token must not be null"))),
                    Some(token) => {
                        use native_framework::native_binder_death::failure::callback_failure_to_status;
                        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
                        match (immediate, override_state) {
                            (Some(immediate), _) => self.0.finish_self(&token, immediate)
                                .map_err(native_framework::native_handler_runtime::CallbackFailure::from_boxed),
                            (_, Some((state, brightness))) => self.0.start_dozing(&token, state, brightness),
                            _ => self.0.stop_dozing(&token),
                        }.map(|()| None).map_err(callback_failure_to_status)
                    }
                }
            }
            _ => unreachable!("Dream binder endpoint is matched above"),
        };
        let result = match queried {
            Ok(Some(value)) => reply.write(&Status::ok()).and_then(|()| reply.write(&value)),
            Ok(None) => reply.write(&Status::ok()),
            Err(error) => dispatch.recover_service_failure(&error, reply),
        };
        dispatch.finish(data, reply);
        result
    }
    fn on_dump(&self, _: &std::fs::File, _: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        Err(StatusCode::UNKNOWN_TRANSACTION)
    }
}
