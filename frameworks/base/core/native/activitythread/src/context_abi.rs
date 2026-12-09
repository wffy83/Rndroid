// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Borrowed metadata and owned Application/PackageManager handles at the Framework C boundary.
//! This module contains declarations and transport only: no cache, Context or authority state.
#![allow(missing_docs)]
use binder::binder_impl::{Deserialize, Parcel, Serialize};
use binder::unstable_api::AsNative;
use binder::{ExceptionCode, Status};
use std::ffi::c_void;

pub use native_binder_failure_sdk::StatusRef;

// Callbacks are synchronous, exactly once, and may not unwind. Bytes/message are borrowed;
// successful handles transfer ownership exactly once, including their release function.
pub type MetadataResult = unsafe extern "C" fn(*mut c_void, *const u8, usize, u8, StatusRef);
pub type MetadataQuery = unsafe extern "C" fn(*const c_void, *const u8, usize, MetadataResult, *mut c_void);
pub type PackageManagerResult = unsafe extern "C" fn(*mut c_void, PackageManagerRef, StatusRef);
pub type UserManagerResult = unsafe extern "C" fn(*mut c_void, UserManagerRef, StatusRef);
pub type UserSerialResult = unsafe extern "C" fn(*mut c_void, i64, StatusRef);
pub type ContextReferenceResult = unsafe extern "C" fn(*mut c_void, *const native_application_abi::Reference, StatusRef);
pub type ContextStringResult = unsafe extern "C" fn(*mut c_void, *const u8, usize, StatusRef);

/// Borrowed text for a synchronous ContextImpl -> ActivityThread call, not a Parcel encoding.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct BroadcastText { pub data: *const u8, pub length: usize }
impl BroadcastText {
    pub fn borrowed(value: Option<&str>) -> Self {
        value.map_or(Self { data: std::ptr::null(), length: 0 },
            |value| Self { data: value.as_ptr(), length: value.len() })
    }
    /// # Safety
    /// Non-null text is valid UTF-8 retained by the synchronous caller for the returned borrow.
    pub unsafe fn read(&self) -> Option<&str> {
        if self.data.is_null() { None } else {
            Some(std::str::from_utf8_unchecked(std::slice::from_raw_parts(self.data, self.length)))
        }
    }
}

/// Admitted scalar Intent values and original null-result broadcast arguments.
/// This is a borrowed C projection at an existing owner boundary, not a second Intent table.
#[repr(C)]
pub struct ContextOrderedBroadcastArgs {
    pub calling_package: BroadcastText,
    pub attribution_tag: BroadcastText,
    pub action: BroadcastText,
    pub package_name: BroadcastText,
    pub receiver_permission: BroadcastText,
    pub ordered: bool,
    pub user_id: i32,
    pub flags: u32,
    pub initial_code: i32,
    pub has_device_type: bool,
    pub device_type: i32,
    pub has_is_active: bool,
    pub is_active: bool,
    pub has_realtime_ns: bool,
    pub realtime_ns: i64,
    pub automatic_zen_rule_id: BroadcastText,
    pub has_automatic_zen_rule_status: bool,
    pub automatic_zen_rule_status: i32,
    /// Actual selected BroadcastOptions Bundle projection; false keeps original null options.
    pub has_delivery_options: bool,
    /// Original BroadcastOptions delivery group policy.
    pub delivery_group_policy: i32,
    /// Original BroadcastOptions defer-until-active value.
    pub defer_until_active: bool,
    /// Borrow of the actual ACTION_INPUT_METHOD_CHANGED extra; absent is not an empty ID.
    pub input_method_id: BroadcastText,
    /// Original WallpaperManager.EXTRA_FROM_FOREGROUND_APP, including explicit false.
    pub has_from_foreground_app: bool,
    pub from_foreground_app: bool,
    /// Explicit ComponentName for the original manifest receiver resolution.
    pub component_package: BroadcastText,
    pub component_class: BroadcastText,
    /// Actual EXTRA_APPWIDGET_ID, absent independently of a signed id.
    pub has_app_widget_id: bool,
    pub app_widget_id: i32,
    /// Actual EXTRA_APPWIDGET_IDS: absence, null array and empty array differ.
    pub has_app_widget_ids: bool,
    pub app_widget_ids_is_null: bool,
    pub app_widget_ids: *const i32,
    pub app_widget_ids_length: usize,
    /// Original BroadcastOptions interactive flag, independent of urgency/BAL.
    pub interactive: bool,
    /// Original basic options CUR_DEVELOPMENT upper bound, not the null-options bound.
    pub maximum_target_sdk: i32,
}

/// ContextImpl's reference to its actual ActivityThread broadcast path. The producer retains
/// the same ActivityManager connection; no lookup cache, queue or Binder is created here.
#[repr(C)]
#[derive(Clone)]
pub struct ContextOrderedBroadcastSender {
    pub owner: native_application_abi::Reference,
    /// Returns null or transfers the original shared Runtime CallbackFailure.
    pub send: unsafe extern "C" fn(*const c_void, *const ContextOrderedBroadcastArgs) -> *mut c_void,
}
// The paired ActivityThread owner retains a thread-safe connection and is resident while leased.
unsafe impl Send for ContextOrderedBroadcastSender {}
unsafe impl Sync for ContextOrderedBroadcastSender {}

/// Context-owned UserManager.getUsers(), projected to IDs only after the full owner query.
#[repr(C)]
#[derive(Clone)]
pub struct ContextUsers {
    pub context: native_application_abi::SharedReference,
    pub user_id: unsafe extern "C" fn(*const c_void) -> i32,
    pub query: unsafe extern "C" fn(*const c_void,
        unsafe extern "C" fn(*mut c_void, *const i32, usize, StatusRef), *mut c_void),
}
impl ContextUsers {
    // Shared borrowed-array collector. The original callback is reused for the same
    // synchronous owner/result/status contract, not a second private C bridge.
    unsafe extern "C" fn receive<T: Copy>(output: *mut c_void, values: *const T,
        length: usize, status: StatusRef) {
        *output.cast::<Option<binder::Result<Vec<T>>>>() = Some(status.copy_result().map(|()| {
            if length == 0 { Vec::new() } else { std::slice::from_raw_parts(values, length).to_vec() }
        }));
    }
    pub fn user_id(&self) -> i32 { unsafe { (self.user_id)(self.context.as_ptr()) } }
    pub fn user_ids(&self) -> binder::Result<Vec<i32>> {
        let mut result = None;
        unsafe { (self.query)(self.context.as_ptr(), Self::receive::<i32>,
            (&mut result as *mut Option<binder::Result<Vec<i32>>>).cast()); }
        result.expect("Context users query did not return a result")
    }
}

/// Original Context's PermissionManager lookup and attribution query. The borrowed AParcel
/// retains Binder objects (never marshal it to bytes); no service is acquired at construction.
#[repr(C)]
#[derive(Clone)]
pub struct ContextAttributionTrust {
    pub context: native_application_abi::SharedReference,
    pub query: unsafe extern "C" fn(*const c_void, *mut c_void,
        unsafe extern "C" fn(*mut c_void, bool, StatusRef), *mut c_void),
}
impl ContextAttributionTrust {
    pub fn registered(&self, source: &mut Parcel) -> binder::Result<bool> {
        unsafe extern "C" fn receive(output: *mut c_void, value: bool, status: StatusRef) {
            *output.cast::<Option<binder::Result<bool>>>() = Some(status.copy_result().map(|()| value));
        }
        let mut result = None;
        unsafe { (self.query)(self.context.as_ptr(), source.as_native_mut().cast(), receive,
            (&mut result as *mut Option<binder::Result<bool>>).cast()); }
        result.expect("Context attribution query did not return a result")
    }
}

/// Retained actual Context and its original getString operation, including Resources errors.
#[repr(C)]
#[derive(Clone)]
pub struct ContextStrings {
    pub context: native_application_abi::SharedReference,
    pub read: unsafe extern "C" fn(*const c_void, u32, native_resources_read_abi::Strings,
        *mut c_void, *const native_resources_read_abi::ReadFailure) -> i32,
}
impl ContextStrings {
    pub fn string(&self, id: u32) -> Result<String, native_resources_read_abi::ResourceReadError> {
        unsafe extern "C" fn emit(output: *mut c_void, bytes: *const u8, length: usize) {
            *output.cast::<Option<String>>() = Some(std::str::from_utf8_unchecked(
                std::slice::from_raw_parts(bytes, length)).to_owned());
        }
        let mut value = None;
        let mut error = None;
        let status = unsafe { (self.read)(self.context.as_ptr(), id, emit,
            (&mut value as *mut Option<String>).cast(),
            &native_resources_read_abi::ReadFailure::receiver(&mut error)) };
        if status == 0 { Ok(value.expect("Context getString returned no value")) }
        else { Err(error.expect("Context getString returned no Resources error")) }
    }
}

/// Owned reference to the actual Context-cached UserManager; only its allocating owner may
/// interpret data. The consumer must release a non-null reference once, even if unused.
#[repr(C)]
pub struct UserManagerRef {
    pub data: *const c_void,
    pub release: Option<unsafe extern "C" fn(*const c_void)>,
    pub serial_number: Option<unsafe extern "C" fn(*const c_void, i32, UserSerialResult, *mut c_void)>,
}
impl UserManagerRef {
    pub const NULL: Self = Self { data: std::ptr::null(), release: None, serial_number: None };
}
pub type PermissionCheckResult = unsafe extern "C" fn(*mut c_void, i32, StatusRef);
pub type PermissionProtectionResult = unsafe extern "C" fn(*mut c_void, i32, bool, StatusRef);

/// Narrow getPermissionInfo(flags=0) consumer view. Retains the actual Context, not a Manager
/// looked up during construction. The owner performs both original Manager lookups at call time.
#[repr(C)]
#[derive(Clone)]
pub struct ContextPermissionInfo {
    pub context: native_application_abi::SharedReference,
    pub query: unsafe extern "C" fn(*const c_void, *const u8, usize,
        PermissionProtectionResult, *mut c_void),
}
impl ContextPermissionInfo {
    pub fn protection_level(&self, permission: &str) -> binder::Result<Option<i32>> {
        unsafe extern "C" fn receive(output: *mut c_void, value: i32, present: bool,
            status: StatusRef) {
            *output.cast::<Option<binder::Result<Option<i32>>>>() =
                Some(status.copy_result().map(|()| present.then_some(value)));
        }
        let mut result: Option<binder::Result<Option<i32>>> = None;
        unsafe { (self.query)(self.context.as_ptr(), permission.as_ptr(), permission.len(), receive,
            (&mut result as *mut Option<binder::Result<Option<i32>>>).cast()) };
        result.expect("Context permission-info callback must complete synchronously")
    }
}
// Each string has a separate present flag: a null name differs from a present empty string.
pub type PackagePermissionCheck = unsafe extern "C" fn(
    *const c_void, *const u8, usize, u8, *const u8, usize, u8, PermissionCheckResult, *mut c_void,
);

#[repr(C)]
pub struct PackageManagerRef {
    pub data: *const c_void,
    pub release: Option<unsafe extern "C" fn(*const c_void)>,
    pub permission_group: Option<MetadataQuery>,
    pub declared_permissions: Option<MetadataQuery>,
    pub check_permission: Option<PackagePermissionCheck>,
}
impl PackageManagerRef {
    pub const NULL: Self = Self { data: std::ptr::null(), release: None,
        permission_group: None, declared_permissions: None, check_permission: None };
}

/// # Safety
/// The handle/check must belong together and remain alive for this synchronous call. The
/// implementation must call the result callback exactly once and may not retain its arguments.
pub unsafe fn check_package_permission(data: *const c_void, check: PackagePermissionCheck,
    permission: Option<&str>, package: Option<&str>) -> binder::Result<i32>
{
    unsafe extern "C" fn receive(context: *mut c_void, value: i32, status: StatusRef) {
        *context.cast::<Option<binder::Result<i32>>>() = Some(status.copy_result().map(|()| value));
    }
    let mut result: Option<binder::Result<i32>> = None;
    let permission_bytes = permission.unwrap_or("").as_bytes();
    let package_bytes = package.unwrap_or("").as_bytes();
    check(data, permission_bytes.as_ptr(), permission_bytes.len(), u8::from(permission.is_some()),
        package_bytes.as_ptr(), package_bytes.len(), u8::from(package.is_some()), receive,
        (&mut result as *mut Option<binder::Result<i32>>).cast());
    result.unwrap_or_else(|| Err(Status::new_exception_str(ExceptionCode::ILLEGAL_STATE,
        Some("Context permission check callback missing"))))
}

#[repr(C)]
pub struct ApplicationRef {
    pub data: *const c_void,
    pub release: unsafe extern "C" fn(*const c_void),
    pub package_manager: unsafe extern "C" fn(*const c_void, PackageManagerResult, *mut c_void),
    pub context: unsafe extern "C" fn(*const c_void) -> native_application_abi::Context,
    pub user_manager: unsafe extern "C" fn(*const c_void, UserManagerResult, *mut c_void),
    pub telephony_registry_manager: unsafe extern "C" fn(*const c_void, ContextReferenceResult, *mut c_void),
    pub op_package_name: unsafe extern "C" fn(*const c_void, ContextStringResult, *mut c_void),
}

/// Original ActivityThread.currentOpPackageName through the process's selected initial
/// Application. This stateless client borrows no allocating-owner Rust layout and holds an
/// independent Application lease across the callback, with no process-field lock held.
pub fn current_op_package_name() -> binder::Result<Option<String>> {
    extern "C" {
        fn native_activity_thread_current_acquire() -> *const c_void;
        fn native_activity_thread_current_release(handle: *const c_void);
        fn native_activity_thread_current_application() -> *const c_void;
        fn native_activity_thread_application_op_package_name(handle: *const c_void,
            callback: ContextStringResult, output: *mut c_void);
        fn native_activity_thread_release_application(handle: *const c_void);
    }
    struct CurrentThread(*const c_void);
    impl Drop for CurrentThread {
        fn drop(&mut self) { unsafe { native_activity_thread_current_release(self.0); } }
    }
    struct CurrentApplication(*const c_void);
    impl Drop for CurrentApplication {
        fn drop(&mut self) { unsafe { native_activity_thread_release_application(self.0); } }
    }
    let current = unsafe { native_activity_thread_current_acquire() };
    if current.is_null() { return Ok(None); }
    let _current = CurrentThread(current);
    let application = CurrentApplication(unsafe { native_activity_thread_current_application() });
    if application.0.is_null() { return Ok(None); }
    let mut result: Option<binder::Result<Vec<u8>>> = None;
    unsafe { native_activity_thread_application_op_package_name(application.0, ContextUsers::receive::<u8>,
        (&mut result as *mut Option<binder::Result<Vec<u8>>>).cast()); }
    result.expect("synchronous initial Application operation package")
        .map(|bytes| Some(unsafe { String::from_utf8_unchecked(bytes) }))
}

/// # Safety
/// Callback and context obey MetadataResult's synchronous borrowing contract.
pub unsafe fn reply<T: Serialize>(result: binder::Result<Option<T>>, callback: MetadataResult,
    context: *mut c_void) {
    let encoded = result.and_then(|value| value.map(|value| {
        let mut parcel = Parcel::new();
        parcel.write(&value)?;
        parcel.marshal()
    }).transpose().map_err(Status::from));
    match encoded {
        Ok(value) => {
            let bytes = value.as_deref().unwrap_or(&[]);
            callback(context, bytes.as_ptr(), bytes.len(), u8::from(value.is_some()), StatusRef::OK);
        }
        Err(status) => callback(context, std::ptr::null(), 0, 0, StatusRef::borrow(&status)),
    }
}

/// # Safety
/// The handle/query must belong together and remain alive throughout the synchronous call.
pub unsafe fn query<T: Deserialize>(data: *const c_void, query: MetadataQuery, name: &str)
    -> binder::Result<Option<T>> {
    unsafe extern "C" fn receive<T: Deserialize>(context: *mut c_void, bytes: *const u8,
        length: usize, present: u8, status: StatusRef) {
        let result = status.copy_result().and_then(|()| {
            if present == 0 { return Ok(None); }
            let bytes = if length == 0 { &[] } else { std::slice::from_raw_parts(bytes, length) };
            Parcel::unmarshal(bytes).and_then(|parcel| parcel.read()).map(Some).map_err(Status::from)
        });
        *context.cast::<Option<binder::Result<Option<T>>>>() = Some(result);
    }
    let mut result: Option<binder::Result<Option<T>>> = None;
    query(data, name.as_ptr(), name.len(), receive::<T>,
        (&mut result as *mut Option<binder::Result<Option<T>>>).cast());
    result.expect("Context metadata callback must return exactly once")
}
