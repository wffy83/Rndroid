// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Image-side typed Resources client for DatabaseHelper. Formatting remains Settings/libcore.
use super::{Dependencies, ErrorBuffer};
use native_settings_provider::{SettingsDatabaseContext, SettingsDatabaseResources, SettingsDatabaseTelephony};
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

impl SettingsDatabaseContext for Dependencies {
    fn database_path(&self, name: &str)
        -> Result<std::path::PathBuf, native_handler_runtime::CallbackFailure> {
        let mut result = Reply::default();
        let ops = &self.0.operations;
        let failure = unsafe {
            ops.database_path.expect("validated callback")(ops.context, name.as_ptr(), name.len(),
                (&mut result as *mut Reply).cast(), receive)
        };
        if !failure.is_null() {
            return Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) });
        }
        if let Some(error) = result.error { return Err(database_protocol_failure(error)); }
        result.value.map(|(_, value)| value.into())
            .ok_or_else(|| database_protocol_failure("Context database path callback missing".to_owned()))
    }
}

#[derive(Debug)]
struct DatabaseProtocolFailure(String);
impl std::fmt::Display for DatabaseProtocolFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "NativeBoundary: Settings database path callback: {}", self.0)
    }
}
impl std::error::Error for DatabaseProtocolFailure {}
fn database_protocol_failure(detail: String) -> native_handler_runtime::CallbackFailure {
    native_handler_runtime::CallbackFailure::new(DatabaseProtocolFailure(detail))
}

impl SettingsDatabaseTelephony for Dependencies {
    fn supported_modem_count(&self) -> Result<i32, String> {
        let mut value = 0;
        self.call(|ops, error| unsafe {
            ops.supported_modems.expect("validated callback")(ops.context, &mut value, error)
        })?;
        Ok(value)
    }
}

#[derive(Default)]
struct Reply { value: Option<(u32, String)>, error: Option<String> }

unsafe extern "C" fn receive(context: *mut c_void, data: u32, bytes: *const u8, size: usize) {
    let result = &mut *context.cast::<Reply>();
    if result.value.is_some() || result.error.is_some() {
        result.error = Some("Settings resource callback repeated".to_owned());
        return;
    }
    if bytes.is_null() && size != 0 {
        result.error = Some("Settings resource string is null".to_owned());
        return;
    }
    let bytes = if size == 0 { &[] } else { std::slice::from_raw_parts(bytes, size) };
    match std::str::from_utf8(bytes) {
        Ok(text) => result.value = Some((data, text.to_owned())),
        Err(error) => result.error = Some(error.to_string()),
    }
}

impl Dependencies {
    fn read_default_resource(&self, kind: u32, id: u32, base: i32, parent: i32)
        -> Result<(u32, String), String> {
        let mut result = Reply::default();
        self.call(|ops, error| unsafe {
            ops.read_default_resource.expect("validated callback")(ops.context, kind, id,
                base, parent, (&mut result as *mut Reply).cast(), receive, error)
        })?;
        if let Some(error) = result.error { return Err(error); }
        result.value.ok_or_else(|| "Settings resource callback missing".to_owned())
    }
}

impl SettingsDatabaseResources for Dependencies {
    fn string_with_argument(&self, id: u32, argument: &str) -> Result<String, String> {
        let mut result = Reply::default();
        self.call(|ops, error| unsafe {
            ops.string_argument.expect("validated callback")(ops.context, id, argument.as_ptr(), argument.len(),
                (&mut result as *mut Reply).cast(), receive, error)
        })?;
        if let Some(error) = result.error { return Err(error); }
        result.value.map(|(_, value)| value).ok_or_else(|| "Resources formatted string callback missing".to_owned())
    }
    fn xml(&self, id: u32) -> Result<native_system_resources_client::XmlResourceParser, String> {
        let mut handle = std::ptr::null_mut();
        self.call(|ops, error| unsafe {
            ops.open_default_xml.expect("validated callback")(ops.context, id, &mut handle, error)
        })?;
        unsafe { native_system_resources_client::XmlResourceParser::adopt(handle) }
            .ok_or_else(|| "Resources returned no XML parser".to_owned())
    }
    fn boolean(&self, id: u32) -> Result<bool, String> {
        match self.read_default_resource(1, id, 0, 0)?.0 {
            0 => Ok(false), 1 => Ok(true), _ => Err("invalid Resources boolean".to_owned()),
        }
    }
    fn integer(&self, id: u32) -> Result<i32, String> {
        Ok(self.read_default_resource(2, id, 0, 0)?.0 as i32)
    }
    fn string(&self, id: u32) -> Result<String, String> {
        Ok(self.read_default_resource(3, id, 0, 0)?.1)
    }
    fn optional_string_array(&self, id: u32) -> Result<Option<Vec<Option<String>>>, String> {
        let context = self.attached_context()?;
        let resources = context.context_resources().map_err(|error| error.to_string())?
            .ok_or_else(|| "SettingsProvider Context.getResources returned null".to_owned())?;
        match resources.string_array_classified(id) {
            Ok(values) => Ok(Some(values)),
            Err(error) if error.not_found => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }
    fn fraction(&self, id: u32, base: i32, parent: i32) -> Result<f32, String> {
        Ok(f32::from_bits(self.read_default_resource(4, id, base, parent)?.0))
    }
}
