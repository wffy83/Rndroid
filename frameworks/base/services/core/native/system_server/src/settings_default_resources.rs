// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SettingsProvider resource calls borrow its actual retained Context; no host default policy.
use super::{callback, dependency_context, ErrorBuffer};
use native_framework::native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

pub(super) type Receive = unsafe extern "C" fn(*mut c_void, u32, *const u8, usize);
pub(super) type ReadDefaultResource = unsafe extern "C" fn(*mut c_void, u32, u32, i32, i32,
    *mut c_void, Receive, *mut ErrorBuffer) -> i32;
pub(super) type SupportedModems = unsafe extern "C" fn(*mut c_void, *mut i32, *mut ErrorBuffer) -> i32;
pub(super) type OpenDefaultXml = unsafe extern "C" fn(*mut c_void, u32, *mut *mut c_void,
    *mut ErrorBuffer) -> i32;
pub(super) type DatabasePath = unsafe extern "C" fn(*mut c_void, *const u8, usize,
    *mut c_void, Receive) -> *mut c_void;
pub(super) type StringArgument = unsafe extern "C" fn(*mut c_void, u32, *const u8, usize,
    *mut c_void, Receive, *mut ErrorBuffer) -> i32;

pub(super) unsafe extern "C" fn string_argument(raw: *mut c_void, id: u32, value: *const u8, size: usize,
    receiver: *mut c_void, receive: Receive, error: *mut ErrorBuffer) -> i32 {
    callback(error, || {
        if value.is_null() { return Err("Settings device-name String argument is null".to_owned()); }
        let argument = unsafe { std::str::from_utf8(std::slice::from_raw_parts(value, size)) }.map_err(|e| e.to_string())?;
        let context = &unsafe { dependency_context(raw)? }.provider_context.application_context;
        let value = context.context_string_with_argument(id, argument)?;
        unsafe { receive(receiver, 0, value.as_ptr(), value.len()) };
        Ok(())
    })
}

pub(super) unsafe extern "C" fn database_path(raw: *mut c_void, name: *const u8, size: usize,
    receiver: *mut c_void, receive: Receive) -> *mut c_void {
    let result = (|| -> Result<(), CallbackFailure> {
        if name.is_null() {
            return Err(CallbackFailure::from_boxed(
                "NullPointerException: database name is null".into()));
        }
        let name = unsafe { std::str::from_utf8(std::slice::from_raw_parts(name, size)) }
            .map_err(|error| CallbackFailure::from_boxed(error.into()))?;
        let dependencies = unsafe { dependency_context(raw) }
            .map_err(|error| CallbackFailure::from_boxed(error.into()))?;
        let context = &dependencies.provider_context.application_context;
        let path = context.get_database_path(name)?;
        let text = String::from_utf16(path.as_utf16())
            .map_err(|error| CallbackFailure::from_boxed(error.into()))?;
        unsafe { receive(receiver, 0, text.as_ptr(), text.len()) };
        Ok(())
    })();
    // The original Context failure is transferred once, without a String/error-buffer bridge.
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

pub(super) unsafe extern "C" fn open_default_xml(raw: *mut c_void, id: u32,
    output: *mut *mut c_void, error: *mut ErrorBuffer) -> i32 {
    callback(error, || {
        let output = unsafe { output.as_mut() }
            .ok_or_else(|| "Settings resource XML output is null".to_owned())?;
        *output = std::ptr::null_mut();
        let context = &unsafe { dependency_context(raw)? }.provider_context.application_context;
        let parser = context.context_xml(id)?;
        // Transfer only after all fallible work. Settings returns this handle to Resources.
        *output = parser.into_raw();
        Ok(())
    })
}

pub(super) unsafe extern "C" fn supported_modems(raw: *mut c_void, output: *mut i32,
    error: *mut ErrorBuffer) -> i32 {
    callback(error, || {
        let context = &unsafe { dependency_context(raw)? }.provider_context.application_context;
        let output = unsafe { output.as_mut() }
            .ok_or_else(|| "Settings modem count output is null".to_owned())?;
        // The installed system provider has its actual default LoadedApk Context; no
        // SubscriptionManager operation or Binder lookup is used by these getters.
        *output = native_framework::native_telephony_manager_current_path::supported_modem_count_for_resources(
            |id| context.system_context_boolean(id))?;
        Ok(())
    })
}

pub(super) unsafe extern "C" fn read_default_resource(raw: *mut c_void, kind: u32, id: u32,
    base: i32, parent_base: i32, receiver: *mut c_void, receive: Receive,
    error: *mut ErrorBuffer) -> i32 {
    callback(error, || {
        let context = &unsafe { dependency_context(raw)? }.provider_context.application_context;
        let mut text = None;
        let data = match kind {
            1 => u32::from(context.system_context_boolean(id)?),
            2 => context.context_integer(id)? as u32,
            3 => { text = Some(context.system_context_string(id)?); 0 },
            4 => context.context_fraction(id, base, parent_base)?.to_bits(),
            _ => return Err("invalid Settings resource accessor".to_owned()),
        };
        let bytes = text.as_deref().unwrap_or("").as_bytes();
        // A complete synchronous byte view preserves empty strings and embedded NULs.
        unsafe { receive(receiver, data, bytes.as_ptr(), bytes.len()) };
        Ok(())
    })
}
