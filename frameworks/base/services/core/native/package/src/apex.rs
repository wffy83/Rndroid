// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Safe Rust side of the narrow apexd C++ bridge.

use crate::native_package_state::scanner::ActiveApex;
use crate::native_package_state::staging::ApexSessionQuery;
use std::ffi::{c_char, c_void, CStr};
use std::path::PathBuf;

/// APEX metadata returned by apexd for a staged PackageInstaller session.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApexInfo {
    pub module_name: String,
    pub module_path: String,
    pub version_code: i64,
    pub version_name: String,
    pub has_class_path_jars: bool,
}

/// Owner-local seam used to test StagingManager state independently of the mature C++ apexd API.
pub trait ApexInfoSource: Send + Sync {
    fn staged_apex_infos(&self, query: &ApexSessionQuery) -> Result<Vec<ApexInfo>, String>;
}

/// Owner-local source for active APEX boot scan roots.
pub trait ActiveApexInfoSource {
    fn active_apex_infos(&self) -> Result<Vec<ActiveApex>, String>;
}

/// One APEX container returned by apexd's complete boot package list.
///
/// Package parses the container's Android manifest to recover the package-name to module-name
/// mapping that AOSP's `ApexManager.notifyScanResult` owns.  The module name is never used as a
/// substitute for the manifest package name.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApexContainerInfo {
    pub module_name: String,
    pub module_path: PathBuf,
    pub is_factory: bool,
    pub is_active: bool,
}

/// Owner-local source for the complete APEX container scan set.
pub trait ApexContainerInfoSource {
    fn all_apex_container_infos(&self) -> Result<Vec<ApexContainerInfo>, String>;
}

/// Production source backed by the existing apexd Binder authority.
#[derive(Debug, Default)]
pub struct NativeApexInfoSource;

impl ApexInfoSource for NativeApexInfoSource {
    fn staged_apex_infos(&self, query: &ApexSessionQuery) -> Result<Vec<ApexInfo>, String> {
        let mut state = CallbackState::default();
        let mut error: [c_char; 512] = [0; 512];
        let (children, child_count) = if query.child_session_ids.is_empty() {
            (std::ptr::null(), 0)
        } else {
            (
                query.child_session_ids.as_ptr(),
                query.child_session_ids.len(),
            )
        };
        // SAFETY: all pointers remain valid for the synchronous bridge call. The callback copies
        // every C++-owned string before returning and never unwinds across the C ABI.
        let result = unsafe {
            native_package_get_staged_apex_infos(
                query.session_id,
                children,
                child_count,
                (&mut state as *mut CallbackState).cast(),
                collect_apex_info,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        if result != 0 {
            // SAFETY: the bridge always NUL-terminates a non-empty error buffer.
            let message = unsafe { CStr::from_ptr(error.as_ptr()) }.to_string_lossy();
            return Err(format!("apexservice query failed ({result}): {message}"));
        }
        if let Some(error) = state.error {
            return Err(error);
        }
        Ok(state.infos)
    }
}

impl ActiveApexInfoSource for NativeApexInfoSource {
    fn active_apex_infos(&self) -> Result<Vec<ActiveApex>, String> {
        let mut state = ActiveCallbackState::default();
        let mut error: [c_char; 512] = [0; 512];
        // SAFETY: the synchronous bridge owns every string for the callback duration. The
        // callback copies validated UTF-8 and never unwinds across the C ABI.
        let result = unsafe {
            native_package_get_active_apex_infos(
                (&mut state as *mut ActiveCallbackState).cast(),
                collect_active_apex,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        if result != 0 {
            // SAFETY: the bridge always NUL-terminates a non-empty error buffer.
            let message = unsafe { CStr::from_ptr(error.as_ptr()) }.to_string_lossy();
            return Err(format!(
                "apexservice active query failed ({result}): {message}"
            ));
        }
        if let Some(error) = state.error {
            return Err(error);
        }
        Ok(state.infos)
    }
}

impl ApexContainerInfoSource for NativeApexInfoSource {
    fn all_apex_container_infos(&self) -> Result<Vec<ApexContainerInfo>, String> {
        let mut state = ContainerCallbackState::default();
        let mut error: [c_char; 512] = [0; 512];
        // SAFETY: the synchronous bridge owns every string for the callback duration. The
        // callback copies validated UTF-8 and never unwinds across the C ABI.
        let result = unsafe {
            native_package_get_all_apex_container_infos(
                (&mut state as *mut ContainerCallbackState).cast(),
                collect_apex_container,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        if result != 0 {
            // SAFETY: the bridge always NUL-terminates a non-empty error buffer.
            let message = unsafe { CStr::from_ptr(error.as_ptr()) }.to_string_lossy();
            return Err(format!(
                "apexservice complete container query failed ({result}): {message}"
            ));
        }
        if let Some(error) = state.error {
            return Err(error);
        }
        Ok(state.infos)
    }
}

#[derive(Default)]
struct CallbackState {
    infos: Vec<ApexInfo>,
    error: Option<String>,
}

#[derive(Default)]
struct ActiveCallbackState {
    infos: Vec<ActiveApex>,
    error: Option<String>,
}

#[derive(Default)]
struct ContainerCallbackState {
    infos: Vec<ApexContainerInfo>,
    error: Option<String>,
}

unsafe extern "C" fn collect_apex_info(
    context: *mut c_void,
    module_name: *const c_char,
    module_path: *const c_char,
    version_code: i64,
    version_name: *const c_char,
    has_class_path_jars: u8,
) {
    let Some(state) = context.cast::<CallbackState>().as_mut() else {
        return;
    };
    if state.error.is_some() {
        return;
    }
    let decode = |value: *const c_char, field: &str| -> Result<String, String> {
        if value.is_null() {
            return Err(format!("apexservice returned null {field}"));
        }
        // SAFETY: the C++ bridge passes a live `std::string::c_str()` for this callback only.
        CStr::from_ptr(value)
            .to_str()
            .map(str::to_owned)
            .map_err(|_| format!("apexservice returned non-UTF-8 {field}"))
    };
    let info = (|| {
        Ok(ApexInfo {
            module_name: decode(module_name, "moduleName")?,
            module_path: decode(module_path, "modulePath")?,
            version_code,
            version_name: decode(version_name, "versionName")?,
            has_class_path_jars: has_class_path_jars != 0,
        })
    })();
    match info {
        Ok(info) => state.infos.push(info),
        Err(error) => state.error = Some(error),
    }
}

unsafe extern "C" fn collect_active_apex(
    context: *mut c_void,
    module_name: *const c_char,
    _module_path: *const c_char,
    preinstalled_module_path: *const c_char,
    is_factory: u8,
    active_apex_changed: u8,
) {
    let Some(state) = context.cast::<ActiveCallbackState>().as_mut() else {
        return;
    };
    if state.error.is_some() {
        return;
    }
    let decode = |value: *const c_char, field: &str| -> Result<String, String> {
        if value.is_null() {
            return Err(format!("apexservice returned null {field}"));
        }
        // SAFETY: the C++ bridge passes a live `std::string::c_str()` for this callback only.
        CStr::from_ptr(value)
            .to_str()
            .map(str::to_owned)
            .map_err(|_| format!("apexservice returned non-UTF-8 {field}"))
    };
    let info = (|| {
        let module_name = decode(module_name, "moduleName")?;
        let mount_path = PathBuf::from("/apex").join(&module_name);
        Ok(ActiveApex::new(
            module_name,
            mount_path,
            decode(preinstalled_module_path, "preinstalledModulePath")?,
            is_factory != 0,
            active_apex_changed != 0,
        ))
    })();
    match info {
        Ok(info) => state.infos.push(info),
        Err(error) => state.error = Some(error),
    }
}

unsafe extern "C" fn collect_apex_container(
    context: *mut c_void,
    module_name: *const c_char,
    module_path: *const c_char,
    is_factory: u8,
    is_active: u8,
) {
    let Some(state) = context.cast::<ContainerCallbackState>().as_mut() else {
        return;
    };
    if state.error.is_some() {
        return;
    }
    let decode = |value: *const c_char, field: &str| -> Result<String, String> {
        if value.is_null() {
            return Err(format!("apexservice returned null {field}"));
        }
        // SAFETY: the C++ bridge passes a live `std::string::c_str()` for this callback only.
        CStr::from_ptr(value)
            .to_str()
            .map(str::to_owned)
            .map_err(|_| format!("apexservice returned non-UTF-8 {field}"))
    };
    let info = (|| {
        Ok(ApexContainerInfo {
            module_name: decode(module_name, "moduleName")?,
            module_path: PathBuf::from(decode(module_path, "modulePath")?),
            is_factory: is_factory != 0,
            is_active: is_active != 0,
        })
    })();
    match info {
        Ok(info) => state.infos.push(info),
        Err(error) => state.error = Some(error),
    }
}

extern "C" {
    fn native_package_get_staged_apex_infos(
        session_id: i32,
        child_session_ids: *const i32,
        child_session_count: usize,
        context: *mut c_void,
        callback: unsafe extern "C" fn(
            *mut c_void,
            *const c_char,
            *const c_char,
            i64,
            *const c_char,
            u8,
        ),
        error_message: *mut c_char,
        error_message_size: usize,
    ) -> i32;

    fn native_package_get_active_apex_infos(
        context: *mut c_void,
        callback: unsafe extern "C" fn(
            *mut c_void,
            *const c_char,
            *const c_char,
            *const c_char,
            u8,
            u8,
        ),
        error_message: *mut c_char,
        error_message_size: usize,
    ) -> i32;

    fn native_package_get_all_apex_container_infos(
        context: *mut c_void,
        callback: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char, u8, u8),
        error_message: *mut c_char,
        error_message_size: usize,
    ) -> i32;
}
