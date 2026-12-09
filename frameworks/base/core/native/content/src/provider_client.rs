// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless original ContentProvider superclass API; no transport, Context or TLS is copied.

#[cfg(not(native_framework_libcore))]
extern crate self as native_content_provider_client;

use native_content_provider_abi as abi;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
/// Original nullable ContentProvider.maybeAddUserId; no APP-owned URI parsing/routing state.
pub fn maybe_add_user_id(uri: Option<&native_uri_client::Uri>, user: i32)
    -> Result<Option<native_uri_client::Uri>, CallbackFailure> {
    extern "C" { fn native_content_provider_maybe_add_user_id(
        uri: *const native_uri_abi::UriReference, user: i32,
        output: *mut native_uri_abi::UriReference, present: *mut bool) -> *mut c_void; }
    let mut output = std::mem::MaybeUninit::uninit();
    let mut present = false;
    let failure = unsafe { native_content_provider_maybe_add_user_id(
        uri.map_or(std::ptr::null(), |uri| uri.as_reference()), user, output.as_mut_ptr(), &mut present) };
    if !failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(failure) }); }
    if !present { return Ok(None); }
    let reference = unsafe { output.assume_init() };
    Ok(Some(native_uri_client::Uri::from_reference(&reference)))
}
extern "C" {
    fn native_content_provider_sdk_new(output: *mut abi::Reference) -> *mut c_void;
    fn native_content_provider_sdk_set_app_ops(owner: *const c_void, read: i32, write: i32);
    fn native_content_provider_sdk_set_read_permission(owner: *const c_void, text: *const u16,
        length: usize, present: bool) -> *mut c_void;
    fn native_content_provider_sdk_set_write_permission(owner: *const c_void, text: *const u16,
        length: usize, present: bool) -> *mut c_void;
    fn native_content_provider_sdk_attach_info(reference: abi::Reference,
        context: *const native_application_abi::Context, info: *const abi::AttachmentInfo,
        simple_name: *const u16, simple_name_length: usize, on_create: *mut bool) -> *mut c_void;
}
/// Original mutable ProviderInfo fields consumed by ContentProvider.attachInfo. Default is
/// new ProviderInfo(), not a synthesized installed Provider or a second factory invocation.
#[derive(Default)]
pub struct ProviderInfo {
    /// Nullable authority String.
    pub authority: Option<Vec<u16>>,
    /// Nullable read permission.
    pub read_permission: Option<Vec<u16>>,
    /// Nullable write permission.
    pub write_permission: Option<Vec<u16>>,
    /// Original flags, including SINGLE_USER.
    pub flags: i32,
    /// Original exported default false.
    pub exported: bool,
    /// Whether the original path-permission array is nonempty.
    pub has_path_permissions: bool,
}
fn text(value: Option<&[u16]>) -> abi::Text {
    abi::Text { data: value.map_or(std::ptr::null(), <[u16]>::as_ptr),
        length: value.map_or(0, <[u16]>::len), present: value.is_some() }
}
/// Original superclass allocation shared with this APP's real Provider transport.
pub struct ContentProvider(abi::Reference);
// Issuer operations synchronize the attached immutable fields; calling attribution remains TLS.
unsafe impl Send for ContentProvider {}
unsafe impl Sync for ContentProvider {}
impl ContentProvider {
    /// Original nullable getAppOpsManager: retains the manager already captured
    /// by attachInfo, not a newly selected Context service facade.
    pub fn app_ops_manager(&self) -> Option<native_application_abi::Reference> {
        extern "C" {
            fn native_content_provider_sdk_get_app_ops_manager(owner: *const c_void,
                present: *mut bool, output: *mut native_application_abi::Reference);
        }
        let mut present = false;
        let mut output = std::mem::MaybeUninit::uninit();
        unsafe { native_content_provider_sdk_get_app_ops_manager(self.0.data,
            &mut present, output.as_mut_ptr()); }
        present.then(|| unsafe { output.assume_init() })
    }
    /// Original nullable getContext, preserving this Provider's actual attached Context.
    pub fn context(&self) -> Option<native_application_abi::Context> {
        extern "C" {
            fn native_content_provider_sdk_get_context(owner: *const c_void,
                present: *mut bool, output: *mut native_application_abi::Context);
        }
        let mut present = false;
        let mut output = std::mem::MaybeUninit::uninit();
        unsafe { native_content_provider_sdk_get_context(self.0.data,
            &mut present, output.as_mut_ptr()); }
        present.then(|| unsafe { output.assume_init() })
    }
    /// Runs the original no-argument superclass constructor once, before the APP body.
    pub fn new() -> Result<Self, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_content_provider_sdk_new(output.as_mut_ptr()) };
        if failure.is_null() { Ok(Self(unsafe { output.assume_init() })) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Borrows this same superclass lease for the original component constructor receipt.
    pub fn as_reference(&self) -> abi::Reference { self.0 }
    /// Original final setAppOps; state remains in this SAME Framework superclass.
    pub fn set_app_ops(&self, read: i32, write: i32) {
        unsafe { native_content_provider_sdk_set_app_ops(self.0.data, read, write); }
    }
    /// Public attachInfo on this SAME superclass. The once-only superclass block calls the
    /// actual derived onCreate synchronously, after capture/ProviderInfo/logging. Its bool
    /// result is discarded exactly as in Java attachInfo; failures are not caught here.
    pub fn attach_info(&self, context: &native_application_abi::Context,
        info: Option<&ProviderInfo>, simple_name: &[u16],
        on_create: impl FnOnce() -> Result<bool, CallbackFailure>) -> Result<(), CallbackFailure> {
        let info = info.map(|info| abi::AttachmentInfo {
            authority: text(info.authority.as_deref()), read_permission: text(info.read_permission.as_deref()),
            write_permission: text(info.write_permission.as_deref()), flags: info.flags,
            exported: info.exported, has_path_permissions: info.has_path_permissions,
        });
        let mut call = false;
        let failure = unsafe { native_content_provider_sdk_attach_info(self.0, context,
            info.as_ref().map_or(std::ptr::null(), |info| info), simple_name.as_ptr(), simple_name.len(), &mut call) };
        if !failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(failure) }); }
        if call { on_create()?; }
        Ok(())
    }
    /// Original permission setter; updates this same superclass, not APP-side shadow state.
    pub fn set_read_permission(&self, permission: Option<&[u16]>) -> Result<(), CallbackFailure> {
        self.set_permission(false, permission)
    }
    /// Original write permission setter, including a nullable String.
    pub fn set_write_permission(&self, permission: Option<&[u16]>) -> Result<(), CallbackFailure> {
        self.set_permission(true, permission)
    }
    fn set_permission(&self, write: bool, permission: Option<&[u16]>) -> Result<(), CallbackFailure> {
        let operation = if write { native_content_provider_sdk_set_write_permission }
            else { native_content_provider_sdk_set_read_permission };
        let failure = unsafe { operation(self.0.data, permission.map_or(std::ptr::null(), <[u16]>::as_ptr),
            permission.map_or(0, <[u16]>::len), permission.is_some()) };
        if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original getCallingPackage on the currently executing request's thread.
    pub fn calling_package(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        // API: M:android.content.ContentProvider#getCallingPackage()
        unsafe extern "C" fn receive(output: *mut c_void, units: *const u16, length: usize, present: bool) {
            *output.cast::<Option<Option<Vec<u16>>>>() = Some(present.then(|| {
                if length == 0 { Vec::new() } else { std::slice::from_raw_parts(units, length).to_vec() }
            }));
        }
        let mut output: Option<Option<Vec<u16>>> = None;
        let failure = unsafe { (self.0.calling_package)(self.0.data,
            (&mut output as *mut Option<Option<Vec<u16>>>).cast(), receive) };
        if failure.is_null() { Ok(output.expect("same getCallingPackage synchronous result")) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
}
impl Drop for ContentProvider {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.data); } }
}
