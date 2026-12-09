// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless public Context/PackageManager/PackageInfo capabilities for APP consumers.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

/// Public ApplicationInfo fields read from the SAME PackageInfo query object.
#[derive(Clone)]
pub struct ApplicationInfoFields {
    /// Original nullable ApplicationInfo.name.
    pub name: Option<Vec<u16>>,
    /// Original nullable ApplicationInfo.packageName.
    pub package_name: Option<Vec<u16>>,
    /// Original ApplicationInfo.targetSdkVersion.
    pub target_sdk_version: i32,
}
/// Borrowed UTF-16 field projection during one synchronous public-field read.
#[repr(C)]
pub struct ApplicationInfoView {
    /// Nullable original ApplicationInfo.name.
    pub name: *const u16,
    /// Number of code units in name.
    pub name_size: usize,
    /// Distinguishes a null name from an empty string.
    pub name_present: bool,
    /// Nullable original ApplicationInfo.packageName.
    pub package_name: *const u16,
    /// Number of package-name code units.
    pub package_name_size: usize,
    /// Distinguishes a null package name from an empty string.
    pub package_name_present: bool,
    /// Original targetSdkVersion.
    pub target_sdk_version: i32,
}
/// Opaque original PackageInfo object; APP cache/result retain its identity.
#[repr(C)]
#[derive(Clone)]
pub struct PackageInfo {
    /// Resident original object, not a Framework Rust layout exposed to the APP.
    pub object: native_application_abi::SharedReference,
    /// Reads the original nullable public applicationInfo field synchronously.
    pub application_info: unsafe extern "C" fn(*const c_void, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const ApplicationInfoView)) -> *mut c_void,
}
impl PackageInfo {
    /// Same query's nullable ApplicationInfo, with no additional PackageManager query.
    pub fn application_info(&self) -> Result<Option<ApplicationInfoFields>, CallbackFailure> {
        // API: F:android.content.pm.PackageInfo#applicationInfo, F:android.content.pm.PackageItemInfo#name, F:android.content.pm.PackageItemInfo#packageName, F:android.content.pm.ApplicationInfo#targetSdkVersion
        unsafe extern "C" fn receive(output: *mut c_void, fields: *const ApplicationInfoView) {
            unsafe fn units(data: *const u16, size: usize) -> Vec<u16> {
                if size == 0 { Vec::new() } else { std::slice::from_raw_parts(data, size).to_vec() }
            }
            *output.cast::<Option<Option<ApplicationInfoFields>>>() = Some(fields.as_ref().map(|fields|
                ApplicationInfoFields {
                    name: fields.name_present.then(|| units(fields.name, fields.name_size)),
                    package_name: fields.package_name_present.then(|| units(fields.package_name, fields.package_name_size)),
                    target_sdk_version: fields.target_sdk_version,
                }));
        }
        let mut output: Option<Option<ApplicationInfoFields>> = None;
        let error = unsafe { (self.application_info)(self.object.as_ptr(),
            (&mut output as *mut Option<Option<ApplicationInfoFields>>).cast(), receive) };
        if !error.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(error) }); }
        output.ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, "PackageInfo applicationInfo omitted its synchronous result")))
    }
}
/// Same cached Context ApplicationPackageManager, independent of the Context field
/// that TargetPackageInfoGetterTask clears immediately after obtaining this reference.
#[repr(C)]
#[derive(Clone)]
pub struct PackageManager {
    /// Opaque reference to this actual cached manager.
    pub object: Reference,
    /// Original flags-zero query. Null result denotes its NameNotFound outcome;
    /// all other original failures escape as owned CallbackFailure.
    pub package_info: unsafe extern "C" fn(*const c_void, *const u16, usize, bool,
        *mut c_void, unsafe extern "C" fn(*mut c_void, *const PackageInfo)) -> *mut c_void,
}
/// Original checked NameNotFound branch versus an actual escaped failure.
pub enum PackageInfoError {
    /// Same flags-zero query returned no PackageInfo, its checked catch outcome.
    NameNotFound,
    /// Original exception/error, never converted to absence.
    Failure(CallbackFailure),
}
impl PackageManager {
    /// The actual getPackageInfo(package, 0) consumer, including nullable package
    /// through the shared cache/IPC rather than an APP-side absence shortcut.
    pub fn package_info(&self, package: Option<&[u16]>) -> Result<PackageInfo, PackageInfoError> {
        // API: M:android.content.pm.PackageManager#getPackageInfo(String,int)
        unsafe extern "C" fn receive(output: *mut c_void, info: *const PackageInfo) {
            *output.cast::<Option<Option<PackageInfo>>>() = Some(info.as_ref().cloned());
        }
        let mut output: Option<Option<PackageInfo>> = None;
        let error = unsafe { (self.package_info)(self.object.as_ptr(),
            package.map_or(std::ptr::null(), |s| s.as_ptr()), package.map_or(0, |s| s.len()),
            package.is_some(), (&mut output as *mut Option<Option<PackageInfo>>).cast(), receive) };
        if !error.is_null() { return Err(PackageInfoError::Failure(unsafe {
            CallbackFailure::from_owned_handle(error) })); }
        match output {
            Some(Some(info)) => Ok(info),
            Some(None) => Err(PackageInfoError::NameNotFound),
            None => Err(PackageInfoError::Failure(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other, "PackageManager getPackageInfo omitted its synchronous result")))),
        }
    }
}
