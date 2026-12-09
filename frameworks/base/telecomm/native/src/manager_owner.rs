// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! TelecomManager's original sTelecomService/CACHE_LOCK/SERVICE_DEATH, shared by all images.
//! PhoneAccountRegistrar and TelecomServiceImpl retain all selection and security authority.

#[cfg(not(native_framework_libcore))]
extern crate self as native_telecom_manager;
#[cfg(not(native_framework_libcore))]
extern crate native_intent;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;
#[cfg(not(native_framework_libcore))]
extern crate native_log_wtf;

#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
pub(super) mod abi;
use abi::{Account, Receive, Status};
use native_binder_death::BinderDeathRecipient;
use once_cell::sync::Lazy;
use std::ffi::c_void;
use std::sync::Mutex;
use native_handler_runtime::CallbackFailure;
use crate::native_intent::Utf16ComponentName;

static SERVICE: Mutex<Option<binder::SpIBinder>> = Mutex::new(None);
static DEATH: Lazy<BinderDeathRecipient> = Lazy::new(|| BinderDeathRecipient::new(|_| {
    let mut cache = SERVICE.lock().unwrap_or_else(|error| error.into_inner());
    if let Some(service) = cache.as_ref() {
        // Original reset unlinks before clearing. An unchecked unlink failure leaves the
        // cache intact and reaches BinderProxy's original caught death-callback failure.
        DEATH.unlink(service)?;
        *cache = None;
    }
    Ok(())
}));

fn service() -> Result<Option<binder::SpIBinder>, native_binder_death::BinderFailure> {
    if SERVICE.lock().unwrap_or_else(|error| error.into_inner()).is_none() {
        // ServiceManager lookup is outside CACHE_LOCK, followed by the original second check.
        let candidate = native_framework_service_manager::get_service("telecom")?;
        let mut cache = SERVICE.lock().unwrap_or_else(|error| error.into_inner());
        if cache.is_none() {
            if let Some(candidate) = candidate {
                *cache = Some(candidate);
                // TelecomManager catches Exception (not only RemoteException) here. Use the
                // shared Java Binder/BinderProxy contract: a local link is a successful no-op.
                if DEATH.link(cache.as_ref().unwrap()).is_err() { *cache = None; }
            }
        }
    }
    Ok(SERVICE.lock().unwrap_or_else(|error| error.into_inner()).clone())
}

fn default_phone_app(service: &binder::SpIBinder) -> binder::Result<Option<Utf16ComponentName>> {
    use native_binder_death::proxy;
    // API34 ITelecomService.getDefaultPhoneApp is the 22nd declared method. This original
    // unversioned proxy reads its reply even when transact returns false; no default policy.
    let reply = proxy::transact_with_descriptor_typed(service,
        &"com.android.internal.telecom.ITelecomService".to_utf16_vec(),
        binder::binder_impl::FIRST_CALL_TRANSACTION + 21, 0, true, |_| Ok(()))?;
    let reply = reply.parcel.expect("synchronous Framework AIDL reply");
    let parcel = reply.borrowed_ref();
    proxy::read_native_aidl_exception(parcel)?;
    if proxy::read_int(parcel) == 0 { return Ok(None); }
    // ComponentName.CREATOR reads String16 without a lossy UTF-8 round trip, and checks each
    // field immediately. Retain its constructor error, not a guessed absent component.
    let required = |message| native_binder_death::proxy::project_native_aidl_status(
        binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER, Some(message)));
    let package = proxy::read_string16(parcel).ok_or_else(|| required("package name is null"))?;
    let class = proxy::read_string16(parcel).ok_or_else(|| required("class name is null"))?;
    Ok(Some(Utf16ComponentName::from_utf16(package, class)))
}

fn get_default_phone_app() -> Result<Option<Utf16ComponentName>, CallbackFailure> {
    let Some(service) = service().map_err(CallbackFailure::new)? else { return Ok(None); };
    match default_phone_app(&service) {
        Ok(component) => Ok(component),
        Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => {
            // The original TelecomManager catches only RemoteException. Log.e prints this
            // same Throwable; an unavailable producer or failed printer cannot fake null.
            let original = error.local_exception();
            let readout = original.and_then(|original| unsafe {
                original.readout().cast::<native_throwable_print_abi::LocalExceptionReadout>().as_ref()
            });
            let (Some(original), Some(readout)) = (original, readout) else {
                return Err(native_binder_death::failure::status_to_callback_failure(error));
            };
            if readout.print_stack.is_none() {
                return Err(native_binder_death::failure::status_to_callback_failure(error));
            }
            unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 6,
                &"TelecomManager".to_utf16_vec(),
                &"RemoteException attempting to get the default phone app.".to_utf16_vec(),
                native_throwable_print_abi::BorrowedException {
                    context: original.object(), operations: *readout,
                }) }
                .map_err(|error| CallbackFailure::new(crate::native_log_wtf::LogPrintFailure::from(error)))?;
            Ok(None)
        }
        Err(error) => Err(native_binder_death::failure::status_to_callback_failure(error)),
    }
}

fn dialer_package(context: &native_application_abi::Context, system: bool)
    -> Result<Option<Vec<u16>>, CallbackFailure> {
    use native_binder_death::proxy;
    let Some(service) = service().map_err(CallbackFailure::new)? else { return Ok(None); };
    // mContext is the constructor-selected Application/attributed caller. Package
    // is evaluated only after the original nullable process service lookup.
    let package: Vec<u16> = context.package_name()
        .to_utf16_vec();
    let result = (|| {
        let reply = proxy::transact_with_descriptor_typed(&service,
            &"com.android.internal.telecom.ITelecomService".to_utf16_vec(),
            binder::binder_impl::FIRST_CALL_TRANSACTION + if system { 24 } else { 22 },
            0, true, |mut parcel| proxy::write_string16(&mut parcel, Some(&package)))?;
        let reply = reply.parcel.expect("synchronous original ITelecomService reply");
        let parcel = reply.borrowed_ref();
        proxy::read_native_aidl_exception(parcel)?;
        Ok(proxy::read_string16(parcel))
    })();
    match result {
        Ok(package) => Ok(package),
        Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => {
            let failure = native_binder_death::failure::status_to_callback_failure(error);
            // Print this same producer Throwable at the original Remote-only catch.
            let readout = native_throwable_sdk::borrowed_readout(&failure).ok_or_else(|| failure.clone())?;
            let message = if system { "RemoteException attempting to get the system dialer package name." }
                else { "RemoteException attempting to get the default dialer package name." };
            unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 6,
                &"TelecomManager".to_utf16_vec(),
                &message.to_utf16_vec(), readout) }
                .map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)?;
            Ok(None)
        },
        Err(error) => Err(native_binder_death::failure::status_to_callback_failure(error)),
    }
}

/// Original TelecomManager's two nullable dialer-package getters.
/// # Safety
/// The constructor-selected Context and synchronous receiver remain live.
// API: M:android.telecom.TelecomManager#getDefaultDialerPackage(), M:android.telecom.TelecomManager#getSystemDialerPackage()
#[no_mangle]
pub unsafe extern "C" fn native_telecom_manager_dialer_package(context: *const native_application_abi::Context,
    system: bool, output: *mut c_void, receive: unsafe extern "C" fn(*mut c_void, *const u16, usize)) -> *mut c_void {
    match dialer_package(&*context, system) {
        Ok(value) => { receive(output, value.as_ref().map_or(std::ptr::null(), Vec::as_ptr),
            value.as_ref().map_or(0, Vec::len)); std::ptr::null_mut() },
        Err(failure) => failure.into_owned_handle(),
    }
}

fn call_query(service: &binder::SpIBinder, transaction: u32, managed: bool,
    arguments: impl FnOnce(&mut binder::binder_impl::BorrowedParcel<'_>) -> binder::Result<()>)
    -> Result<bool, CallbackFailure> {
    use native_binder_death::proxy;
    let reply = proxy::transact_with_descriptor_typed(service,
        &"com.android.internal.telecom.ITelecomService".to_utf16_vec(),
        binder::binder_impl::FIRST_CALL_TRANSACTION + transaction, 0, true,
        |mut parcel| arguments(&mut parcel));
    let reply = match reply { Ok(reply) => reply,
        Err(error) => return call_query_failure(error, managed) };
    // Native's current endpoint has no producer for these known APIs. AIDL's short-read
    // int cannot serve as false evidence for an unhandled transaction or an absent reply.
    // Keep that backend gap owned and exceptional, not synthesized Remote/IllegalState.
    if !reply.handled {
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "Native Telecom call-query backend transaction is not implemented")));
    }
    let reply = reply.parcel.ok_or_else(|| CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::InvalidData, "Telecom call-query reply is absent")))?;
    let parcel = reply.borrowed_ref();
    if parcel.get_data_size().wrapping_sub(parcel.get_data_position()) < 4 {
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "Telecom call-query exception header is absent")));
    }
    if let Err(error) = proxy::read_native_aidl_exception(parcel) {
        return call_query_failure(error, managed);
    }
    if parcel.get_data_size().wrapping_sub(parcel.get_data_position()) < 4 {
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "Telecom call-query boolean result is absent")));
    }
    Ok(proxy::read_int(parcel) != 0)
}

fn call_query_failure(error: binder::Status, managed: bool) -> Result<bool, CallbackFailure> {
    if !native_binder_death::is_remote_aidl_exception_status(&error) {
        return Err(native_binder_death::failure::status_to_callback_failure(error));
    }
    let failure = native_binder_death::failure::status_to_callback_failure(error);
    let Some(original) = failure.uncaught() else { return Err(failure); };
    struct Lease(*mut c_void, unsafe extern "C" fn(*mut c_void));
    impl Drop for Lease { fn drop(&mut self) { unsafe { (self.1)(self.0) }; } }
    let _lease = Lease(original.error.payload,
        original.error.destroy.expect("original Telecom RemoteException lease release"));
    if original.readout.context.is_null() { return Err(failure); }
    if managed {
        unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 6,
            &"TelecomManager".to_utf16_vec(),
            &"RemoteException calling isInManagedCall().".to_utf16_vec(),
            original.readout) }
            .map_err(|error| CallbackFailure::new(crate::native_log_wtf::LogPrintFailure::from(error)))?;
        Ok(false)
    } else {
        let Some(describe) = original.readout.operations.describe else { return Err(failure); };
        // Reuse Throwable's mature owned text sink. The supplied getter already emits
        // toString, so no class prefix is added; the same original exception remains held
        // through formatting/logging. Description drops its text in the allocating owner.
        let text = unsafe { native_throwable_text_abi::Description::described(
            "", original.readout.context, describe) };
        if text.code() != 0 {
            use native_throwable_print_abi::{CallResult, FormatCode};
            let code = match text.code() { 2 => FormatCode::Allocation,
                3 => FormatCode::InvalidNativeText, _ => FormatCode::UnsupportedReadout };
            return Err(CallbackFailure::new(crate::native_log_wtf::LogPrintFailure::from(
                CallResult::FormatCode(code))));
        }
        let text = String::from_utf16(text.message().expect("described original Throwable text"))
            .map_err(CallbackFailure::new)?;
        crate::native_log_output::error(crate::native_log_output::MAIN, "TelecomManager",
            &format!("RemoteException isInSelfManagedCall: {text}"));
        Err(native_binder_death::remote_exception::rethrow_callback_failure_from_system_server(failure))
    }
}

fn telecom_service_not_present() -> CallbackFailure {
    use native_throwable_print_abi::{leaf, LocalExceptionReadout};
    static READOUT: LocalExceptionReadout = LocalExceptionReadout { print_no_args: None,
        describe: Some(leaf::native_throwable_leaf_describe_utf8),
        print_stack: Some(leaf::native_throwable_leaf_print),
        leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
        java_error: false, thread_death: false, runtime_exception: true,
        unknown_host: false, dead_system: false,
    };
    extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
    let trace = unsafe { native_stack_trace_capture() };
    let description = native_throwable_text_abi::Description::utf8(
        "java.lang.IllegalStateException", Some("Telecom service is not present"));
    let original = unsafe { binder::LocalException::from_owned(
        leaf::native_throwable_leaf_create(description, trace),
        (&READOUT as *const LocalExceptionReadout).cast(),
        leaf::native_throwable_leaf_retain, leaf::native_throwable_leaf_release) };
    native_binder_death::failure::status_to_callback_failure(binder::Status::new_exception_str(
        binder::ExceptionCode::ILLEGAL_STATE, Some("Telecom service is not present"))
        .with_local_exception(original))
}

/// Original public TelecomManager.isInManagedCall; Context arguments remain lazy after the
/// nullable service lookup. A returned failure owns one shared Runtime lease.
/// # Safety
/// The selected Context lease and output remain live for the synchronous call.
// API: M:android.telecom.TelecomManager#isInManagedCall()
#[no_mangle]
pub unsafe extern "C" fn native_telecom_manager_is_in_managed_call(
    context: *const native_application_abi::Context, output: *mut bool) -> *mut c_void {
    let result = (|| {
        let Some(service) = service().map_err(CallbackFailure::new)? else { return Ok(false); };
        let package: Vec<u16> = native_application_client::context_op_package_name(&*context)?
            .to_utf16_vec();
        let tag = native_application_client::context_attribution_tag(&*context)
            .map(|tag| tag.to_utf16_vec());
        call_query(&service, 29, true, |parcel| {
            native_binder_death::proxy::write_string16(parcel, Some(&package))?;
            native_binder_death::proxy::write_string16(parcel, tag.as_deref())
        })
    })();
    match result { Ok(value) => { *output = value; std::ptr::null_mut() },
        Err(error) => error.into_owned_handle() }
}

/// Original @hide TelecomManager.isInSelfManagedCall(String,UserHandle). A null service throws
/// the original IllegalStateException; only the NMS caller decides whether to catch it.
/// # Safety
/// Inputs/selected Context/output stay live for the synchronous call; package is borrowed UTF-16.
// API: M:android.telecom.TelecomManager#isInSelfManagedCall(java.lang.String,android.os.UserHandle)
#[no_mangle]
pub unsafe extern "C" fn native_telecom_manager_is_in_self_managed_call(
    package: *const u16, length: usize, user: i32,
    context: *const native_application_abi::Context, output: *mut bool) -> *mut c_void {
    let result = (|| {
        let service = service().map_err(CallbackFailure::new)?.ok_or_else(telecom_service_not_present)?;
        let package = if length == 0 { &[] } else { std::slice::from_raw_parts(package, length) };
        let calling_package: Vec<u16> = native_application_client::context_op_package_name(&*context)?
            .to_utf16_vec();
        call_query(&service, 70, false, |parcel| {
            native_binder_death::proxy::write_string16(parcel, Some(package))?;
            native_binder_death::proxy::write_int(parcel, 1)?;
            native_binder_death::proxy::write_int(parcel, user)?;
            native_binder_death::proxy::write_string16(parcel, Some(&calling_package))
        })
    })();
    match result { Ok(value) => { *output = value; std::ptr::null_mut() },
        Err(error) => error.into_owned_handle() }
}

/// Original TelecomManager Android API. Null result is a successful callback with a null
/// value; a nonnull return transfers one shared Runtime-owned CallbackFailure reference.
/// # Safety
/// The callback and output stay live through this synchronous call; UTF-16 views are borrowed
/// only for its duration. Failure is released by the shared Runtime, never by this DSO/client.
// API: M:android.telecom.TelecomManager#getDefaultPhoneApp()
#[no_mangle]
pub unsafe extern "C" fn native_telecom_manager_get_default_phone_app(
    receive: abi::ComponentReceive, output: *mut c_void) -> *mut c_void {
    match get_default_phone_app() {
        Ok(component) => {
            let value = component.as_ref().map(|component| abi::Component {
                package: abi::Text { data: component.package_utf16().as_ptr(),
                    length: component.package_utf16().len(), present: true },
                class: abi::Text { data: component.class_utf16().as_ptr(),
                    length: component.class_utf16().len(), present: true },
            });
            receive(output, value.as_ref().map_or(std::ptr::null(), |value| value));
            std::ptr::null_mut()
        }
        Err(error) => error.into_owned_handle(),
    }
}

extern "C" {
    fn native_telecom_sim_query(service: *mut binder::unstable_api::AIBinder,
        for_user: bool, id: i32, package: *const u16, length: usize,
        receive: Receive, context: *mut c_void);
}
struct Forward { receive: Receive, context: *mut c_void, for_user: bool }
unsafe extern "C" fn received(context: *mut c_void, status: *const Status, account: *const Account) {
    let forward = &*context.cast::<Forward>();
    if (*status).exception != 0 && (*status).failure().is_remote_aidl_exception() {
        let method = if forward.for_user { "getSimCallManagerForUser" } else { "getSimCallManager" };
        crate::native_log_output::error(crate::native_log_output::MAIN, "TelecomManager",
            &format!("Error calling ITelecomService#{method}"));
        (forward.receive)(forward.context, &Status::ok(), std::ptr::null());
    } else {
        (forward.receive)(forward.context, status, account);
    }
}

/// Original getSimCallManagerForSubscription / getSimCallManager(user) query bodies.
/// The caller supplies its selected Context's package name; this is not a selection policy.
/// # Safety
/// Package is borrowed for length UTF-16 units; receive/context must remain valid during this
/// synchronous call. Returned views are borrowed only during receive and must be copied.
#[no_mangle]
pub unsafe extern "C" fn native_telecom_manager_sim_query(for_user: bool, id: i32,
    package: *const u16, length: usize, receive: Receive, context: *mut c_void) {
    let service = match service() {
        Ok(Some(service)) => service,
        Ok(None) => { receive(context, &Status::ok(), std::ptr::null()); return; }
        Err(error) => { receive(context, &Status::from_failure(&error), std::ptr::null()); return; }
    };
    let mut forward = Forward { receive, context, for_user };
    native_telecom_sim_query(service.as_raw(), for_user, id, package, length,
        received, (&mut forward as *mut Forward).cast());
}
