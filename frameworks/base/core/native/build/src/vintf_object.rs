// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/VintfObject.java
//   Copyright (C) 2017 The Android Open Source Project
// frameworks/base/core/jni/android_os_VintfObject.cpp
//   Copyright (C) 2017 The Android Open Source Project

//! Complete core/java/android/os/VintfObject.java. libvintf remains the sole
//! authority/cache owner; no verifier, manifest or matrix is copied into Rust.
//! Holding table: returned Strings/arrays/map / transferred canonical Core values /
//! caller retention / final caller Drop; per-call C++ shared_ptr loans / external
//! call scope / shared original libvintf snapshot / C++ return; LOG_TAG / constant /
//! process lifetime. VM Class/MethodID cache globals are replaced by direct typed
//! Core calls, without class initialization or another String/HashMap owner.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use crate::native_build_time_owner::vintf_common as io;
use native_core_oj::{
    native_integer_hash_map::{HashMap, Key},
    native_java_lang_string::value::SharedUtf16,
};
use native_handler_runtime::CallbackFailure;
use std::{
    cmp::Ordering,
    sync::Arc,
    ffi::{c_char, c_void},
};

const LOG_TAG: &str = "VintfObject";
/// Original String-key projection for the returned VNDK HashMap. It retains the
/// canonical Core String. Its UTF-16 equality/hash/comparable operations select
/// Core's existing String map algorithms, not a Framework map implementation.
#[derive(Clone)]
pub struct VndkVersion(SharedUtf16);
impl VndkVersion {
    /// Projects a caller's same canonical String as an original VNDK map key.
    pub fn new(value: SharedUtf16) -> Self {
        Self(value)
    }
    /// Same original String reference; callers can retain its normal Core clone.
    pub fn string(&self) -> &SharedUtf16 {
        &self.0
    }
}
impl PartialEq for VndkVersion {
    fn eq(&self, other: &Self) -> bool {
        self.0.as_slice() == other.0.as_slice()
    }
}
impl Eq for VndkVersion {}
impl Key for VndkVersion {
    fn class_hash(&self) -> i32 {
        self.0.as_slice().iter().fold(0i32, |hash, unit| {
            hash.wrapping_mul(31).wrapping_add(i32::from(*unit))
        })
    }
    fn compare(&self, other: &Self) -> Ordering {
        self.0.as_slice().cmp(other.0.as_slice())
    }
    fn comparable_order(&self,other:&Self)->Option<Ordering>{Some(self.compare(other))}
}
/// Original fresh HashMap of VNDK version Strings to nonnull library-name arrays.
pub type VndkSnapshots = HashMap<VndkVersion, Arc<Vec<SharedUtf16>>>;
type BeginMap = unsafe extern "C" fn(*mut c_void, bool) -> *mut c_void;
type Entry = unsafe extern "C" fn(*mut c_void, *const c_char, usize) -> *mut c_void;
type Commit = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
extern "C" {
    fn native_vintf_object_report(
        context: *mut c_void,
        begin: io::Begin,
        receive: io::Receive,
    ) -> *mut c_void;
    fn native_vintf_object_verify_without_avb() -> i32;
    fn native_vintf_object_hal_names(
        context: *mut c_void,
        begin: io::Begin,
        receive: io::Receive,
    ) -> *mut c_void;
    fn native_vintf_object_sepolicy(context: *mut c_void, receive: io::Receive) -> *mut c_void;
    fn native_vintf_object_platform_sepolicy(
        context: *mut c_void,
        receive: io::Receive,
        fail: io::Receive,
    ) -> *mut c_void;
    fn native_vintf_object_vndk(
        context: *mut c_void,
        begin: BeginMap,
        entry: Entry,
        library: io::Receive,
        commit: Commit,
    ) -> *mut c_void;
    fn native_vintf_object_target_fcm(present: *mut bool) -> i64;
}
/// Original static facade; its private constructor creates no Native instance.
pub struct VintfObject {
    _private: (),
}
impl VintfObject {
    /// Original four fetches and XML order, skipping only an unavailable schema.
    pub fn report() -> Result<Vec<SharedUtf16>, CallbackFailure> {
        io::array(native_vintf_object_report)
    }
    /// Original deprecated package-array branch checks length only, including an
    /// array whose elements are all null. It logs SYSTEM and never parses them.
    pub fn verify(package_info: Option<&[Option<SharedUtf16>]>) -> i32 {
        if package_info.is_some_and(|value| !value.is_empty()) {
            crate::native_log_output::warning(crate::native_log_output::SYSTEM,LOG_TAG,
                "VintfObject.verify() with non-empty packageInfo is deprecated. Skipping compatibility checks for update package.");
            return 0;
        }
        crate::native_log_output::warning(
            crate::native_log_output::SYSTEM,
            LOG_TAG,
            "VintfObject.verify() is deprecated. Call verifyWithoutAvb() instead.",
        );
        Self::verify_without_avb()
    }
    /// Same original singleton checkCompatibility and DISABLE_AVB_CHECK flag.
    /// A nonzero status and original C++ warning are retained, not converted to CF.
    pub fn verify_without_avb() -> i32 {
        unsafe { native_vintf_object_verify_without_avb() }
    }
    /// Original device/framework manifest set union, in original std::set order.
    pub fn hal_names_and_versions() -> Result<Vec<SharedUtf16>, CallbackFailure> {
        io::array(native_vintf_object_hal_names)
    }
    /// Original nullable device-manifest sepolicy version and warning branch.
    pub fn sepolicy_version() -> Result<Option<SharedUtf16>, CallbackFailure> {
        io::text(native_vintf_object_sepolicy)
    }
    /// Original maximum range endpoint or one of the original RuntimeExceptions.
    pub fn platform_sepolicy_version() -> Result<SharedUtf16, CallbackFailure> {
        let mut result = None;
        io::finish(unsafe {
            native_vintf_object_platform_sepolicy(
                (&mut result as *mut Option<SharedUtf16>).cast(),
                io::receive_text,
                io::runtime_error,
            )
        })?;
        Ok(result.expect("original successful platform sepolicy result is nonnull"))
    }
    /// Original null on missing/wrong-type framework manifest, otherwise a fresh
    /// Core HashMap. Libraries preserve original native array order and map puts.
    pub fn vndk_snapshots() -> Result<Option<VndkSnapshots>, CallbackFailure> {
        let mut result = VndkCollector {
            map: None,
            key: None,
            libraries: Vec::new(),
        };
        io::finish(unsafe {
            native_vintf_object_vndk(
                (&mut result as *mut VndkCollector).cast(),
                begin_map,
                begin_entry,
                library,
                commit_entry,
            )
        })?;
        Ok(result.map)
    }
    /// Original unspecified/missing null vs the signed jlong projection of Level.
    /// Native callers use the typed nullable value, without VM Long boxing caches.
    pub fn target_framework_compatibility_matrix_version() -> Option<i64> {
        let mut present = false;
        let value = unsafe { native_vintf_object_target_fcm(&mut present) };
        present.then_some(value)
    }
}
struct VndkCollector {
    map: Option<VndkSnapshots>,
    key: Option<VndkVersion>,
    libraries: Vec<SharedUtf16>,
}
// ABI-INTEROP: android_os_VintfObject_getVndkSnapshots
unsafe extern "C" fn begin_map(context: *mut c_void, present: bool) -> *mut c_void {
    // Every V is the SAME actual immutable array Arc; Clone has no virtual calls.
    (*context.cast::<VndkCollector>()).map = present.then(|| HashMap::new());
    std::ptr::null_mut()
}
// ABI-INTEROP: android_os_VintfObject_getVndkSnapshots
unsafe extern "C" fn begin_entry(
    context: *mut c_void,
    key: *const c_char,
    size: usize,
) -> *mut c_void {
    let collector = &mut *context.cast::<VndkCollector>();
    match io::string(key) {
        Ok(Some(key)) => collector.key = Some(VndkVersion(key)),
        Ok(None) => unreachable!("original std::string VNDK version is nonnull"),
        Err(original) => return original.into_owned_handle(),
    }
    collector.libraries = Vec::new();
    io::reserve(&mut collector.libraries, size)
}
// ABI-INTEROP: android_os_VintfObject_getVndkSnapshots
unsafe extern "C" fn library(context: *mut c_void, name: *const c_char) -> *mut c_void {
    let collector = &mut *context.cast::<VndkCollector>();
    match io::string(name) {
        Ok(Some(name)) => {
            collector.libraries.push(name);
            std::ptr::null_mut()
        }
        Ok(None) => unreachable!("original std::string library is nonnull"),
        Err(original) => original.into_owned_handle(),
    }
}
// ABI-INTEROP: android_os_VintfObject_getVndkSnapshots
unsafe extern "C" fn commit_entry(context: *mut c_void) -> *mut c_void {
    let collector = &mut *context.cast::<VndkCollector>();
    let key = collector
        .key
        .take()
        .expect("same original native entry began");
    let libraries = std::mem::take(&mut collector.libraries);
    match collector
        .map
        .as_mut()
        .expect("same original manifest map began")
        .put(key, Arc::new(libraries))
    {
        Ok(_) => std::ptr::null_mut(),
        Err(original) => original.into_owned_handle(),
    }
}
