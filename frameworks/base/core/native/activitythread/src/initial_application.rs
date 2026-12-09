// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityThread.java
// Copyright (C) 2006 The Android Open Source Project

//! ActivityThread's initial Application field shared by every loaded Framework consumer.
use crate::native_context_theme_wrapper::BaseContext;
use native_context_abi::{ApplicationRef, PackageManagerResult, UserManagerResult};
use native_handler_runtime::CallbackFailure;
use once_cell::sync::Lazy;
use std::ffi::c_void;
use std::any::Any;
use std::sync::{Arc, Mutex, Weak};

struct ApplicationSourceBinding {
    application: Weak<Application>,
    // Independent image code only, never a reverse strong Application edge.
    // Last field: dropping the weak issuer/callback metadata finishes first.
    _code_source: Option<native_application_abi::SourceLease>,
}
// API: M:android.os.Handler#post(Runnable)
unsafe extern "C" fn retain_source_binding(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<ApplicationSourceBinding>());
}
// API: M:android.os.Handler#post(Runnable)
unsafe extern "C" fn release_source_binding(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<ApplicationSourceBinding>()));
}
// API: M:android.os.Handler#post(Runnable)
unsafe extern "C" fn retain_application_source(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<ApplicationSource>());
}
// API: M:android.os.Handler#post(Runnable)
unsafe extern "C" fn release_application_source(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<ApplicationSource>()));
}
// API: M:android.os.Handler#post(Runnable)
unsafe extern "C" fn acquire_application_source(data: *const c_void,
    output: *mut native_application_abi::SharedReference) -> bool {
    let Some(application) = (*data.cast::<ApplicationSourceBinding>()).application.upgrade()
        else { return false; };
    let source = application.external_source.lock().unwrap_or_else(|error| error.into_inner()).upgrade();
    let Some(source) = source else { return false; };
    let reference = unsafe { native_application_abi::Reference::from_raw_parts(
        Arc::into_raw(source).cast(),
        retain_application_source, release_application_source,
    ) };
    output.write(unsafe { native_application_abi::SharedReference::from_owned(reference) });
    true
}

/// Captures an inward weak object edge and the allocator's independent image code lease.
/// The supplied handle is the existing LoadedApk publication, not opaque APP layout.
/// # Safety
/// handle borrows this owner's live Application allocation. The temporary strong
/// reference covers weak identity and code-lease capture only; no application/field
/// lock crosses a callback. The code lease never upgrades the Application itself.
pub unsafe fn application_source_binding(handle: *const c_void)
    -> native_application_abi::SourceBinding {
    Arc::increment_strong_count(handle.cast::<Application>());
    let application = Arc::from_raw(handle.cast::<Application>());
    let binding = Arc::new(ApplicationSourceBinding {
        application: Arc::downgrade(&application),
        _code_source: application.code_source.clone(),
    });
    unsafe {
        native_application_abi::SourceBinding::from_owner_parts(
            native_application_abi::SharedReference::from_owned(
                native_application_abi::Reference::from_raw_parts(
                    Arc::into_raw(binding).cast(), retain_source_binding, release_source_binding,
                ),
            ),
            acquire_application_source,
            Arc::as_ptr(&application) as usize,
        )
    }
}

pub(crate) struct Application {
    // The original mAllApplications/API root owns this canonical envelope. This
    // inward link never owns an external field lease into its own Application.
    external_source: Mutex<Weak<ApplicationSource>>,
    value: ApplicationRef,
    // Immutable allocator-owned field reader delivered with the same Application.
    // Only ActivityThread's allocator interprets PublishedApplication, not ContextImpl.
    base_context: unsafe fn(*const c_void)
        -> Result<Arc<dyn BaseContext>, CallbackFailure>,
    application_object: unsafe fn(*const c_void)
        -> Arc<dyn Any + Send + Sync>,
    // Not another Application owner. Covers allocator callback/release return.
    code_source: Option<native_application_abi::SourceLease>,
}
// Publication accepts an owner-retained, thread-safe Application and its resident allocator
// reader. The independent code lease remains live after value.release returns, then drops
// last. A Framework-resident Application has no separately loaded package image lease.
unsafe impl Send for Application {}
unsafe impl Sync for Application {}
impl Drop for Application {
    fn drop(&mut self) { unsafe { (self.value.release)(self.value.data) } }
}
static INITIAL_APPLICATION: Lazy<Mutex<Option<Arc<Application>>>> = Lazy::new(|| Mutex::new(None));
// ActivityThread.mAllApplications retains each successfully made Application independently
// of mInitialApplication. Replacing the initial field must not release an older Application.
// The process lifetime is the original lifetime of this list; no worker or Context registry.
struct ApplicationSource {
    application: Arc<Application>,
}
static ALL_APPLICATIONS: Lazy<Mutex<Vec<Arc<ApplicationSource>>>> = Lazy::new(|| Mutex::new(Vec::new()));

/// The same canonical outward reference issued by this published Application.
/// Its existing mAllApplications root admits fields before Provider startup;
/// clones are resident Arc operations, never APP callbacks under a foreign lock.
/// # Safety
/// The handle is this allocator's already-published Application. Internal raw
/// handles retain their original protocol and are not reinterpreted as sources.
pub(crate) unsafe fn application_source_reference(handle: *const c_void)
    -> native_application_abi::SharedReference {
    let application = &*handle.cast::<Application>();
    let source = application.external_source.lock().unwrap_or_else(|error| error.into_inner())
        .upgrade().expect("mAllApplications owns the published Application source");
    unsafe { native_application_abi::SharedReference::from_owned(
        native_application_abi::Reference::from_raw_parts(Arc::into_raw(source).cast(),
            retain_application_source, release_application_source),
    ) }
}

/// Borrows the original Application handle behind its canonical outward source.
/// No reference, object identity or field root is created or transferred.
/// # Safety
/// `data` is from this owner's live application_source_reference/SourceBinding
/// result. Keep that canonical Reference alive through all uses of the returned
/// borrowed handle; never release it or reinterpret another issuer's payload.
pub unsafe fn application_source_owner_handle(data: *const c_void) -> *const c_void {
    Arc::as_ptr(&(*data.cast::<ApplicationSource>()).application).cast()
}

/// The allocating owner's attached base and same-object readers.
/// These are only function pointers; owned value, fields and independent code
/// retain their separate original publication and release contracts.
#[derive(Clone, Copy)]
pub(crate) struct ApplicationReaders {
    /// Read the same Application's inherited original attached base.
    pub base_context: unsafe fn(*const c_void)
        -> Result<Arc<dyn BaseContext>, CallbackFailure>,
    /// Retain the same original allocating-owner Application object.
    pub application_object: unsafe fn(*const c_void) -> Arc<dyn Any + Send + Sync>,
}

/// Allocates the reference for an already attached Application, before setOuterContext and
/// mAllApplications.add. Allocation alone does not publish into either process field.
/// # Safety
/// value.data must own a live, thread-safe Application. Callbacks obey ApplicationRef's contract
/// and the readers interpret only that same allocator's payload. Their code remains loaded
/// until release has returned; code_source is that image's independent code lease, not an
/// Application reference. Call only at the original successful makeApplication point on the
/// process main thread, not when reusing an already-created Application.
pub(crate) unsafe fn create_application(value: ApplicationRef, readers: ApplicationReaders,
    code_source: Option<native_application_abi::SourceLease>)
    -> Arc<Application> {
    let ApplicationReaders { base_context, application_object } = readers;
    Arc::new(Application { external_source: Mutex::new(Weak::new()),
        value, base_context, application_object, code_source })
}

/// The allocating Application owner's same-object Rust projection, together with
/// the same published Application lease. This process-field owner does not read
/// another owner's payload or allocate a replacement Application.
pub struct ApplicationObjectLease {
    owner: Arc<dyn Any + Send + Sync>,
    _application: Arc<Application>,
}
impl ApplicationObjectLease {
    /// Borrow the allocator-produced value while its Application/code root is live.
    pub fn owner(&self) -> &Arc<dyn Any + Send + Sync> { &self.owner }
}

/// Reads the actual Application selected by a ContextImpl's LoadedApk field.
/// No initial-Application lookup or field lock crosses the allocator callback.
/// # Safety
/// handle is this field owner's live Application reference; its allocator code
/// stays loaded until release. Only that allocator interprets value.data.
pub unsafe fn application_object(handle: *const c_void) -> ApplicationObjectLease {
    Arc::increment_strong_count(handle.cast::<Application>());
    let application = Arc::from_raw(handle.cast::<Application>());
    let owner = (application.application_object)(application.value.data);
    ApplicationObjectLease { owner, _application: application }
}

/// Reads that same Application's inherited mBase through its original allocating owner.
/// No process-field lock spans the call, and the temporary owner lease covers its result.
/// # Safety
/// handle is a live owner-issued Application reference. Only the captured allocator may
/// interpret its own value.data; the reader code remains resident through Application drop.
pub(crate) unsafe fn application_base_context(handle: *const c_void)
    -> Result<Arc<dyn BaseContext>, CallbackFailure> {
    unsafe { CurrentApplicationLease::retain_loaded_application(handle) }.attached_base()
}

/// One same-object currentApplication lease, distinct from a copied targetSdk value. Null
/// remains null before original publication. No process-field lock spans allocator calls.
pub struct CurrentApplicationLease(Arc<Application>);
impl CurrentApplicationLease {
    /// Retains the same Application already rooted by its LoadedApk and mAllApplications.
    ///
    /// # Safety
    /// The handle was issued by this owner and stays live through this call.
    pub(crate) unsafe fn retain_loaded_application(handle: *const c_void) -> Self {
        let application = handle.cast::<Application>();
        unsafe { Arc::increment_strong_count(application) };
        Self(unsafe { Arc::from_raw(application) })
    }

    /// Only the allocating ActivityThread interprets its own payload.
    pub(crate) fn owner_data(&self) -> *const c_void {
        self.0.value.data
    }

    /// Borrows the actual attached Context through the retained Application.
    pub(crate) fn context(&self) -> native_application_abi::Context {
        unsafe { (self.0.value.context)(self.0.value.data) }
    }

    fn attached_base(&self) -> Result<Arc<dyn BaseContext>, CallbackFailure> {
        unsafe { (self.0.base_context)(self.0.value.data) }
    }

    /// Original Application.getPackageName on this same published allocation. This is
    /// distinct from getOpPackageName and the ActivityThread bound ApplicationInfo name.
    pub fn package_name(&self) -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
        Ok(self.attached_base()?.package_name()?.encode_utf16().collect())
    }

    /// Original currentOpPackageName on this same published Application, not its manifest name.
    /// The read holds the object; an escaping failure holds only the independent image code lease.
    pub fn op_package_name(&self)
        -> Result<Option<String>, native_handler_runtime::CallbackFailure> {
        // API: M:android.content.Context#getOpPackageName()
        unsafe extern "C" fn receive(output: *mut c_void, bytes: *const u8, length: usize,
            status: native_context_abi::StatusRef) {
            let result = status.copy_result().map(|()| {
                if bytes.is_null() { None } else {
                    Some(std::str::from_utf8_unchecked(
                        std::slice::from_raw_parts(bytes, length)).to_owned())
                }
            });
            *output.cast::<Option<binder::Result<Option<String>>>>() = Some(result);
        }
        let mut result: Option<binder::Result<Option<String>>> = None;
        unsafe { (self.0.value.op_package_name)(self.0.value.data, receive,
            (&mut result as *mut Option<binder::Result<Option<String>>>).cast()); }
        result.expect("synchronous published Application operation package")
            .map_err(|status| {
                let original = native_binder_failure_sdk::status_to_callback_failure(status);
                original
            })
    }
    /// Reads this actual Application's inherited ContextWrapper attribution, not a
    /// system Context or a copied process default. Its allocator remains rooted.
    pub fn attribution_source(&self)
        -> Result<framework_permission_aidl::aidl::android::content::AttributionSourceState::AttributionSourceState,
            native_handler_runtime::CallbackFailure> {
        self.attached_base()?.attribution_source()
    }
    /// Same published Application object, with the allocator reader and image
    /// retained through the consumer's callback and result release.
    pub fn application_object(&self) -> ApplicationObjectLease {
        let owner = unsafe { (self.0.application_object)(self.0.value.data) };
        ApplicationObjectLease { owner, _application: self.0.clone() }
    }
    /// Same actual Application's inherited getMainExecutor, at the caller's evaluation point.
    pub fn main_executor(&self)
        -> Result<native_handler_runtime::HandlerExecutor, native_handler_runtime::CallbackFailure> {
        self.attached_base()?.main_executor().map(|executor| (*executor).clone())
    }
    /// Original Application.getApplicationInfo nullable result's targetSdk field. Invoke at
    /// every original getter point, not once to cache the compatibility decision in this owner.
    pub fn application_info_target_sdk(&self)
        -> Result<Option<i32>, native_handler_runtime::CallbackFailure> {
        self.attached_base()?.application_info_target_sdk()
    }
}

/// Original ActivityThread.currentApplication, retaining that exact INITIAL object until the
/// synchronous constructor/readers finish. There is no additional process field or registry.
pub fn current_application_lease() -> Option<CurrentApplicationLease> {
    INITIAL_APPLICATION.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
        .map(|application| CurrentApplicationLease(application.clone()))
}

/// Original mAllApplications.add, after setOuterContext and before LoadedApk publication.
pub(crate) fn register_application(application: &Arc<Application>) {
    let source = Arc::new(ApplicationSource { application: application.clone() });
    *application.external_source.lock().unwrap_or_else(|error| error.into_inner()) = Arc::downgrade(&source);
    ALL_APPLICATIONS.lock().unwrap_or_else(|error| error.into_inner()).push(source);
}

/// Selects the same existing object as mInitialApplication.
pub(crate) fn select_initial_application(application: CurrentApplicationLease) {
    let previous = INITIAL_APPLICATION.lock().unwrap_or_else(|error| error.into_inner())
        .replace(application.0);
    // Application and code destructors can reenter after the process-field lock is released.
    drop(previous);
}

/// Returns null before publication, otherwise one owned opaque Application reference.
#[no_mangle]
pub extern "C" fn native_activity_thread_current_application() -> *const c_void {
    INITIAL_APPLICATION.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
        .map_or(std::ptr::null(), |value| Arc::into_raw(value.clone()).cast())
}

/// Snapshots mAllApplications in creation order before entering a consumer.
pub(crate) fn for_each_application(mut visit: impl FnMut(&CurrentApplicationLease)) {
    let applications = ALL_APPLICATIONS.lock().unwrap_or_else(|error| error.into_inner()).clone();
    for source in applications {
        visit(&CurrentApplicationLease(source.application.clone()));
    }
}

/// # Safety
/// handle is null or one unreleased reference returned by add_application/current_application.
#[no_mangle]
pub unsafe extern "C" fn native_activity_thread_release_application(handle: *const c_void) {
    if !handle.is_null() { drop(Arc::from_raw(handle.cast::<Application>())); }
}

/// # Safety
/// The rooted Application is live; returns an owned reference to its actual base Context.
pub(crate) unsafe fn native_activity_thread_application_context(handle: *const c_void)
    -> native_application_abi::Context {
    let application = &(*handle.cast::<Application>()).value;
    (application.context)(application.data)
}

/// Application.getApplicationContext().getPackageManager on that exact retained Application.
/// No lookup is performed while holding the process-field lock; Binder identity is unchanged.
/// # Safety
/// handle must be a live non-null acquired Application; callback follows PackageManagerResult.
#[no_mangle]
pub unsafe extern "C" fn native_activity_thread_application_package_manager(
    handle: *const c_void, callback: PackageManagerResult, context: *mut c_void,
) {
    let application = &*handle.cast::<Application>();
    (application.value.package_manager)(application.value.data, callback, context);
}

/// Dispatches through the actual Application/base Context, not the unrelated system Context.
/// # Safety
/// handle is a live rooted Application; callback/context follow UserManagerResult's exactly-once
/// synchronous contract. No Application process-field lock is held during the Context lookup.
pub(crate) unsafe fn native_activity_thread_application_user_manager(
    handle: *const c_void, callback: UserManagerResult, context: *mut c_void,
) {
    let application = &*handle.cast::<Application>();
    (application.value.user_manager)(application.value.data, callback, context);
}

/// # Safety
/// handle is the original rooted Application; callbacks are synchronous borrowed results.
pub(crate) unsafe fn native_activity_thread_application_telephony_registry_manager(
    handle: *const c_void, callback: native_context_abi::ContextReferenceResult, output: *mut c_void,
) {
    let application = &*handle.cast::<Application>();
    (application.value.telephony_registry_manager)(application.value.data, callback, output);
}
/// # Safety
/// Same rooted Application and synchronous borrowed result contract.
#[no_mangle]
pub unsafe extern "C" fn native_activity_thread_application_op_package_name(
    handle: *const c_void, callback: native_context_abi::ContextStringResult, output: *mut c_void,
) {
    let application = &*handle.cast::<Application>();
    (application.value.op_package_name)(application.value.data, callback, output);
}
