// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Calendar's actual manifest receivers over the existing typed ActivityThread image ABI.
//! PendingResult/finish, Instrumentation and component error wrapping remain in Framework.
use crate::{error::text, Component};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::size_of, ptr};
const PACKAGE: &str = "com.android.providers.calendar";
#[repr(C)]
struct Bytes { data: *const u8, length: usize }
#[repr(C)]
struct FactoryRequest {
    struct_size: u32, reserved: u32, class_name: Bytes,
    payload: *const u8, payload_size: u64, host_context: *const c_void,
    host_dispatch: Option<unsafe extern "C" fn(*const c_void, *const Request, *mut Response) -> i32>,
    original_failure: *mut *mut c_void,
}
#[repr(C)]
struct Request {
    struct_size: u32, operation: u32, payload: *const u8, payload_size: u64,
    host_context: *const c_void,
    host_dispatch: Option<unsafe extern "C" fn(*const c_void, *const Request, *mut Response) -> i32>,
    outer_application: *const native_application_abi::Reference,
    context: *const native_application_abi::Context,
    source_binding: *const native_application_abi::SourceBinding,
}
#[repr(C)]
struct Response {
    struct_size: u32, reserved: u32, payload: *mut u8, payload_capacity: u64, payload_size: u64,
    error_buffer: *mut u8, error_capacity: u32, error_size: u32, binder: *mut c_void,
}
#[repr(C)]
struct Operations {
    struct_size: u32, reserved: u32, domain: u64,
    dispatch: unsafe extern "C" fn(*mut c_void, *const Request, *mut Response, *mut i32) -> *mut c_void,
}
static OPERATIONS: Operations = Operations { struct_size: size_of::<Operations>() as u32,
    reserved: 0, domain: 0x5245_4345_4956_4552, dispatch };
enum Receiver { Upgrade, BootReminder, ReminderDispatch }
impl Receiver {
    fn class(&self) -> &'static str {
        match self {
            Self::Upgrade => crate::upgrade_receiver::CLASS,
            Self::BootReminder => "com.android.providers.calendar.CalendarReceiver",
            Self::ReminderDispatch => "com.android.providers.calendar.CalendarProviderBroadcastReceiver",
        }
    }
}
fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData, message))
}
struct Decoder<'a> { bytes: &'a [u8], offset: usize }
impl<'a> Decoder<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8], CallbackFailure> {
        let end = self.offset.checked_add(len).ok_or_else(|| boundary("Calendar receiver payload overflow"))?;
        let value = self.bytes.get(self.offset..end).ok_or_else(|| boundary("Calendar receiver payload is truncated"))?;
        self.offset = end; Ok(value)
    }
    fn u32(&mut self) -> Result<u32, CallbackFailure> { Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap())) }
    fn bool(&mut self) -> Result<bool, CallbackFailure> {
        match self.take(1)?[0] { 0 => Ok(false), 1 => Ok(true), _ => Err(boundary("Calendar receiver invalid Boolean")) }
    }
    fn string(&mut self) -> Result<&'a str, CallbackFailure> {
        let length = self.u32()? as usize;
        std::str::from_utf8(self.take(length)?).map_err(|_| boundary("Calendar receiver invalid UTF8"))
    }
    fn optional_string(&mut self) -> Result<Option<&'a str>, CallbackFailure> {
        if self.bool()? { self.string().map(Some) } else { Ok(None) }
    }
}
unsafe fn bytes<'a>(data: *const u8, length: u64) -> Result<&'a [u8], CallbackFailure> {
    let length = usize::try_from(length).map_err(|_| boundary("Calendar receiver payload length overflow"))?;
    if length == 0 { Ok(&[]) }
    else if data.is_null() { Err(boundary("Calendar receiver nonempty payload is null")) }
    else { Ok(std::slice::from_raw_parts(data, length)) }
}
fn validate_facts(input: &[u8], receiver: &Receiver) -> Result<(), CallbackFailure> {
    let mut decoder = Decoder { bytes: input, offset: 0 };
    if decoder.u32()? != 2 { return Err(boundary("Calendar receiver creation schema mismatch")); }
    let component_package = decoder.string()?;
    let class = decoder.string()?;
    let package = decoder.string()?;
    decoder.u32()?; // Real uid is validated against the retained LoadedApk by Framework.
    let process = decoder.string()?;
    let target = decoder.u32()?;
    let permission = decoder.optional_string()?;
    let exported = decoder.bool()?;
    decoder.bool()?; decoder.bool()?; decoder.u32()?; decoder.bool()?;
    let expected_exported = !matches!(receiver, Receiver::ReminderDispatch);
    if decoder.offset != input.len() || component_package != PACKAGE || package != PACKAGE
        || class != receiver.class() || process != PACKAGE || target != 34
        || permission.is_some() || exported != expected_exported {
        return Err(boundary("Calendar receiver creation differs from its original merged manifest"));
    }
    Ok(())
}
// API: M:android.app.AppComponentFactory#instantiateReceiver(ClassLoader,String,android.content.Intent)
#[no_mangle]
unsafe extern "C" fn native_calendar_provider_instantiate_receiver_v2(
    request: *const FactoryRequest, output: *mut Component) -> i32 {
    let Some(output) = output.as_mut() else { return 1; };
    *output = Component { struct_size: 0, interface_abi_version: 0, interface_struct_size: 0,
        reserved: 0, instance: ptr::null_mut(), operations: ptr::null(), destroy_instance: None,
        application_base: native_application_abi::ReferenceTransfer::empty() };
    let Some(request) = request.as_ref() else { return 1; };
    if request.struct_size != size_of::<FactoryRequest>() as u32 || request.reserved != 0
        || request.original_failure.is_null() || !request.host_context.is_null()
        || request.host_dispatch.is_some() || request.class_name.data.is_null() { return 1; }
    let name = std::slice::from_raw_parts(request.class_name.data, request.class_name.length);
    let receiver = if name == crate::upgrade_receiver::CLASS.as_bytes() { Receiver::Upgrade }
        else if name == b"com.android.providers.calendar.CalendarReceiver" { Receiver::BootReminder }
        else if name == b"com.android.providers.calendar.CalendarProviderBroadcastReceiver" { Receiver::ReminderDispatch }
        else { return 2; };
    let result = bytes(request.payload, request.payload_size).and_then(|payload| validate_facts(payload, &receiver));
    if let Err(failure) = result { *request.original_failure = failure.into_owned_handle(); return 3; }
    *output = Component { struct_size: size_of::<Component>() as u32, interface_abi_version: 2,
        interface_struct_size: size_of::<Operations>() as u32, reserved: 0,
        instance: Box::into_raw(Box::new(receiver)).cast(), operations: ptr::addr_of!(OPERATIONS).cast(),
        destroy_instance: Some(destroy), application_base: native_application_abi::ReferenceTransfer::empty() };
    0
}
// API: M:android.app.AppComponentFactory#instantiateReceiver(ClassLoader,String,android.content.Intent)
unsafe extern "C" fn destroy(instance: *mut c_void) { drop(Box::from_raw(instance.cast::<Receiver>())); }
// API: M:android.content.BroadcastReceiver#onReceive(android.content.Context,android.content.Intent)
unsafe extern "C" fn dispatch(instance: *mut c_void, input: *const Request,
    output: *mut Response, status: *mut i32) -> *mut c_void {
    let Some(status) = status.as_mut() else { return boundary("Calendar receiver missing status").into_owned_handle(); };
    *status = 1;
    let result = (|| {
        let output = output.as_mut().ok_or_else(|| boundary("Calendar receiver missing output"))?;
        if output.struct_size != size_of::<Response>() as u32 || output.reserved != 0 {
            return Err(boundary("Calendar receiver output layout mismatch"));
        }
        output.payload_size = 0; output.error_size = 0; output.binder = ptr::null_mut();
        let input = input.as_ref().ok_or_else(|| boundary("Calendar receiver missing delivery"))?;
        if input.struct_size != size_of::<Request>() as u32 || input.operation != 1 {
            return Err(boundary("Calendar receiver operation/layout mismatch"));
        }
        let receiver = instance.cast::<Receiver>().as_ref().ok_or_else(|| boundary("Calendar receiver missing actual allocation"))?;
        let context = input.context.as_ref().ok_or_else(|| boundary("Calendar receiver missing actual Context"))?;
        let context = native_context_sdk::Context::from_borrowed(context);
        let source = input.outer_application.as_ref().ok_or_else(|| boundary("Calendar receiver missing resident Application"))?;
        match receiver {
            Receiver::Upgrade => crate::upgrade_receiver::on_receive(&context, source),
            Receiver::BootReminder | Receiver::ReminderDispatch => {
                let core = native_system_properties_read_sdk::get_boolean("ro.boot.native_core_diagnostic", false)?
                    || native_system_properties_read_sdk::get_boolean("ro.boot.native_core_diagnostic_ams_ready", false)?;
                if core && context.registration_user_id() == 0 {
                    native_log_output::warning_nullable(native_log_output::MAIN,
                        Some(&text("CalendarProvider2")), Some(&text(&format!(
                            "Native core-recovery diagnostic: independent Calendar reminders/alarms receiver {} is deferred; no job/alarm is created or acknowledged as scheduled", receiver.class()))))?;
                    Ok(())
                } else {
                    Err(boundary("Calendar reminders/alarms normal receiver/JobService path is not implemented"))
                }
            }
        }
    })();
    match result { Ok(()) => { *status = 0; ptr::null_mut() }, Err(failure) => failure.into_owned_handle() }
}
