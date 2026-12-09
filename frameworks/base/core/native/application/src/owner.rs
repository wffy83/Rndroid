// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Application.java
// Copyright (C) 2006 The Android Open Source Project

//! android.app.Application's default constructor/attach and basic lifecycle owner.
//! The original ComponentCallbacksController owns the memory callback list. Application itself
//! owns activity callback registration/snapshot dispatch. Activity event sources, configuration
//! and assist dispatch remain outside this delivered subset, not a verified full Application.
//! Context delegates with an owned-failure output require writable, null-initialized storage.
//! A nonzero status transfers one CallbackFailure there; the caller adopts/releases it once.
#![allow(missing_docs)]
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::{ActivityEvent, Context, Reference};
use native_application_client::{ActivityLifecycleCallbacks, Application as ApplicationHandle, MemoryCallbacks};
use crate::{native_component_callbacks_controller::Controller,
    native_context_impl::{ApplicationContext, NativeApplicationContext}};
use crate::native_context_theme_wrapper::BaseContext;
use std::{
    ffi::c_void,
    sync::{atomic::AtomicI32, Arc, Mutex},
};
use native_handler_runtime::CallbackFailure;

// Re-export the one original projection/capture type. Existing Application and
// Activity producers keep exactly the same trait and capture as the narrow readers.
pub use crate::native_application_activity_facet::{ActivityApplication,
    capture_activity_application, activity_application_from_owner};

// Both views describe precisely the same original mBase. No per-Application options
// fields, cache or inferred bind defaults are introduced by the typed internal view.
struct AttachedContext {
    context: Context,
    original: Arc<NativeApplicationContext>,
}
impl std::ops::Deref for AttachedContext {
    type Target = Context;
    fn deref(&self) -> &Context { &self.context }
}

struct Application {
    // ContextWrapper.mBase and Application.mLoadedApk remain distinct references.
    base: Mutex<Option<Arc<AttachedContext>>>,
    loaded_apk: Mutex<Option<Reference>>,
    callbacks: Controller,
    activity_callbacks: Mutex<Vec<LifecycleRegistration>>,
    // LayoutInflater and ViewConfiguration can report this actual receiver.
    identity_hash: AtomicI32,
}

fn owner(application: &ApplicationHandle) -> &Application {
    owner_from_reference(application.owner_reference())
}

fn owner_from_reference(application: &native_application_context_sdk::ApplicationReference) -> &Application {
    // The SDK lease was issued by this owner and lives through the returned borrow.
    unsafe { &*application.as_ptr().cast::<Application>() }
}

// Cloning the snapshot under the list monitor retains only resident Arc counts.
#[derive(Clone)]
enum LifecycleRegistration {
    Platform(Arc<dyn ActivityLifecycleCallback>),
    Sdk(Arc<ActivityLifecycleCallbacks>),
}

/// Observer of the actual Activity and its optional saved state during the original dispatch.
pub trait ActivityLifecycleCallback: Send + Sync {
    /// # Safety
    /// Activity and saved state are the original issued objects, live on their owner for the call.
    unsafe fn dispatch(&self, event: ActivityEvent, activity: &Reference, state: Option<&mut Reference>)
        -> Result<(), CallbackFailure>;
}

/// Constructs the original Application with its declaration fields.
/// # Safety
/// Both output slots are writable and uninitialized.
// API: C:android.app.Application#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_application_new(
    issue: *mut native_application_abi::fields::LocalValueIssue,
    application: *mut native_application_context_sdk::ApplicationReference,
) {
    let fields = crate::native_view::local_field_value::main_value_issue();
    let base = Arc::new(Application {
        base: Mutex::new(None), loaded_apk: Mutex::new(None),
        callbacks: Controller::default(), activity_callbacks: Mutex::new(Vec::new()),
        identity_hash: AtomicI32::new(0),
    });
    let reference = unsafe {
        Reference::from_class_parts(Arc::into_raw(base).cast(), retain_application_base,
            release_application_base, native_application_abi::ReferenceClass::APPLICATION_BASE)
    };
    let reference = native_application_context_sdk::ApplicationReference::from_owner_reference(reference)
        .expect("original Application base lease");
    unsafe {
        issue.write(fields);
        application.write(reference);
    }
}

// API: C:android.app.Application#<init>()
unsafe extern "C" fn retain_application_base(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<Application>()) };
}

// API: C:android.app.Application#<init>()
unsafe extern "C" fn release_application_base(data: *const c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<Application>()) });
}

/// Registers the actual process-resident platform observer. Duplicate registrations are preserved.
pub fn register_activity_lifecycle_callbacks(
    application: &ApplicationHandle, callback: Arc<dyn ActivityLifecycleCallback>,
) {
    let application = owner(application);
    application.activity_callbacks.lock().unwrap_or_else(|e| e.into_inner())
        .push(LifecycleRegistration::Platform(callback));
}

/// Removes the first occurrence of the original observer. Dispatch snapshots stay live.
pub fn unregister_activity_lifecycle_callbacks(
    application: &ApplicationHandle, observer: &Arc<dyn ActivityLifecycleCallback>,
) {
    let application = owner(application);
    application.remove_lifecycle_observer(|callback| matches!(callback,
        LifecycleRegistration::Platform(original) if Arc::ptr_eq(original, observer)));
}

/// # Safety
/// Application is live and the observer comes from its installed SDK consumer.
// API: M:android.app.Application#registerActivityLifecycleCallbacks(android.app.Application.ActivityLifecycleCallbacks)
#[no_mangle]
pub unsafe extern "C" fn native_application_register_activity_lifecycle_callbacks(
    application: *mut c_void, callback: ActivityLifecycleCallbacks,
) {
    let application = &*application.cast::<Application>();
    application.activity_callbacks.lock().unwrap_or_else(|e| e.into_inner())
        .push(LifecycleRegistration::Sdk(Arc::new(callback)));
}

/// # Safety
/// Both arguments are live original SDK values for this synchronous removal.
// API: M:android.app.Application#unregisterActivityLifecycleCallbacks(android.app.Application.ActivityLifecycleCallbacks)
#[no_mangle]
pub unsafe extern "C" fn native_application_unregister_activity_lifecycle_callbacks(
    application: *mut c_void, observer: *const ActivityLifecycleCallbacks,
) {
    let application = &*application.cast::<Application>();
    let identity = (*observer).identity();
    application.remove_lifecycle_observer(|callback| matches!(callback,
        LifecycleRegistration::Sdk(original) if original.identity() == identity));
}

impl Application {
    fn remove_lifecycle_observer(&self, same: impl FnMut(&LifecycleRegistration) -> bool) {
        let removed = {
            let mut callbacks = self.activity_callbacks.lock().unwrap_or_else(|e| e.into_inner());
            callbacks.iter().position(same).map(|index| callbacks.remove(index))
        };
        drop(removed);
    }
}

/// Collects the original snapshot before invoking observers in insertion order.
pub(crate) unsafe fn dispatch_activity_lifecycle_callbacks(
    application: &ApplicationHandle, event: ActivityEvent, activity: &Reference,
    mut state: Option<&mut Reference>,
) -> Result<(), CallbackFailure> {
    let application = owner(application);
    let callbacks = application.activity_callbacks.lock().unwrap_or_else(|e| e.into_inner()).clone();
    for callback in &callbacks {
        match callback {
            LifecycleRegistration::Platform(callback) => callback.dispatch(event, activity, state.as_deref_mut())?,
            LifecycleRegistration::Sdk(callback) => callback.invoke(event, activity, state.as_deref_mut())?,
        }
    }
    Ok(())
}

/// # Safety
/// application is live; callback transfers ownership and retains its original code lifetime.
#[no_mangle]
pub unsafe extern "C" fn native_application_register_memory_callbacks(application: *mut c_void,
    callback: MemoryCallbacks<'_>)->*mut c_void {
    (*application.cast::<Application>()).callbacks.register(callback).err()
        .map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Application and callback identity remain live synchronously.
#[no_mangle]
pub unsafe extern "C" fn native_application_unregister_memory_callbacks(application: *mut c_void, identity: u64)->*mut c_void {
    (*application.cast::<Application>()).callbacks.unregister(identity).err()
        .map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Application and registered callback code remain live through synchronous dispatch.
#[no_mangle]
pub unsafe extern "C" fn native_application_on_low_memory(application: *mut c_void) -> *mut c_void {
    (*application.cast::<Application>()).callbacks.dispatch_low_memory().err()
        .map_or(std::ptr::null_mut(), |error| error.into_owned_handle())
}
/// # Safety
/// Same contract as on_low_memory; the original signed level is not normalized.
#[no_mangle]
pub unsafe extern "C" fn native_application_on_trim_memory(application: *mut c_void, level: i32) -> *mut c_void {
    (*application.cast::<Application>()).callbacks.dispatch_trim_memory(level).err()
        .map_or(std::ptr::null_mut(), |error| error.into_owned_handle())
}

/// Final Application.attach on the selected ContextImpl, before the subclass onCreate.
pub(crate) fn attach_with_context(application: &ApplicationHandle, context: &NativeApplicationContext)
    -> Result<(), CallbackFailure> {
    let application = owner(application);
    let context = Arc::new(AttachedContext {
        context: context.for_application_attach(),
        original: Arc::new(context.clone()),
    });
    {
        let mut base = application.base.lock().unwrap();
        if base.is_some() {
            drop(base);
            drop(context);
            return Err(native_throwable_sdk::illegal_state_message(
                Some(&"Base context already set".to_utf16_vec())));
        }
        *base = Some(context.clone());
    }
    // Application.attach reads ContextImpl.mPackageInfo after publishing mBase.
    let loaded = unsafe { (context.loaded_apk)(context.object.as_ptr()) };
    *application.loaded_apk.lock().unwrap() = Some(loaded);
    Ok(())
}

fn original_context(application: &Application) -> Option<Arc<NativeApplicationContext>> {
    application.base.lock().unwrap_or_else(|error| error.into_inner())
        .as_ref().map(|base| base.original.clone())
}

fn require_context(application: &Application) -> Result<Arc<NativeApplicationContext>, CallbackFailure> {
    original_context(application).ok_or_else(native_throwable_sdk::null_pointer_failure)
}

/// Reads ApplicationInfo from this Application's original attached Context.
pub(crate) fn application_debuggable(application: &ApplicationHandle) -> Result<bool, CallbackFailure> {
    require_context(owner(application))?.application_debuggable()
}

/// The original default Object.toString for this published Application instance.
pub(crate) fn application_object_to_string(
    application: &native_application_context_sdk::ApplicationReference,
    class_name: &str,
) -> Result<Vec<u16>, CallbackFailure> {
    let identity = native_object_sdk::hash_code(&owner_from_reference(application).identity_hash);
    native_object_sdk::default_to_string(class_name, identity)
}

/// The original ContextWrapper base, retained at this evaluation point.
pub fn attached_base_context(application: &ApplicationHandle) -> Result<Arc<dyn BaseContext>, CallbackFailure> {
    Ok(require_context(owner(application))?)
}

fn resources(application: &Application) -> Result<Option<native_system_resources_client::Resources>, CallbackFailure> {
    BaseContext::resources(require_context(application)?.as_ref())
}

/// Evaluates inherited ContextWrapper.getResources on the same attached base.
pub(crate) fn application_resources(application: &ApplicationHandle)
    -> Result<Option<native_system_resources_client::Resources>, CallbackFailure> {
    resources(owner(application))
}

/// Borrows the SDK projection of this Application's original ContextWrapper.mBase.
pub fn application_context_reference(application: &ApplicationHandle) -> Result<Context, CallbackFailure> {
    let base = owner(application).base.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    Ok(base.context.clone())
}

/// Original ContextWrapper.getBaseContext returns mBase, including null before
/// attach. This is not getApplicationContext or another Context construction.
/// # Safety
/// application borrows this owner's live Application. output is writable
/// uninitialized Context storage, initialized exactly once if true is returned.
// API: M:android.content.ContextWrapper#getBaseContext()
#[no_mangle]
pub unsafe extern "C" fn native_application_sdk_get_base_context(application: *const c_void,
    output: *mut Context) -> bool {
    let base = (*application.cast::<Application>()).base.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    match base {
        Some(base) => { output.write(base.context.clone()); true },
        None => false,
    }
}

/// Evaluates ContextWrapper.getApplicationContext through its attached ContextImpl.
pub fn application_context(application: &ApplicationHandle)
    -> Result<Option<Arc<dyn ActivityApplication>>, CallbackFailure> {
    require_context(owner(application))?.application_context()
        .map(ApplicationContext::actual_application).transpose()
}

/// Public inherited getter's owned object and borrowed API handle. Null stays a null
/// Resources result, distinct from the non-null System object with a null read handle.
/// # Safety
/// application is retained; outputs are writable uninitialized result storage. Failure
/// transfers one CF and leaves result outputs unread. Success writes one owned view.
// API: M:android.content.ContextWrapper#getResources()
#[no_mangle]
pub unsafe extern "C" fn native_application_get_resources(application: *mut c_void,
    output: *mut native_system_resources_client::ResourcesSdkView, present: *mut bool)
    -> *mut c_void {
    let result = resources(&*application.cast::<Application>()).and_then(|resources| resources.map(|resources|
        resources.sdk_view(crate::native_system_resources::system_sdk_view)
            .map_err(application_resource_failure)).transpose());
    match result {
        Ok(view) => {
            present.write(view.is_some());
            if let Some(view) = view { output.write(view); }
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}

fn application_resource_failure(mut error: native_resources_read_abi::ResourceReadError)
    -> CallbackFailure {
    match error.original.take() {
        Some(original) => native_binder_failure_sdk::status_to_callback_failure(
            binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
        None => CallbackFailure::new(error),
    }
}

/// ContextWrapper's real nullable-base getter. No field is stored in Application.
pub(crate) fn autofill_options(application: &ApplicationHandle)
    -> Result<Option<Arc<crate::native_autofill_options::AutofillOptions>>, CallbackFailure> {
    Ok(original_context(owner(application)).and_then(|base| base.autofill_options()))
}

/// Replaces precisely the attached Context's original field, or does nothing for null base.
pub(crate) fn set_autofill_options(application: &ApplicationHandle,
    options: Option<Arc<crate::native_autofill_options::AutofillOptions>>) -> Result<(), CallbackFailure> {
    if let Some(base) = original_context(owner(application)) { base.set_autofill_options(options); }
    Ok(())
}

/// Same-object ContentCaptureOptions getter through the original ContextWrapper base.
pub(crate) fn content_capture_options(application: &ApplicationHandle)
    -> Result<Option<Arc<crate::native_content_capture_options::ContentCaptureOptions>>, CallbackFailure> {
    Ok(original_context(owner(application)).and_then(|base| base.content_capture_options()))
}

/// Original nullable replacement; no service lookup or default options construction occurs.
pub(crate) fn set_content_capture_options(application: &ApplicationHandle,
    options: Option<Arc<crate::native_content_capture_options::ContentCaptureOptions>>)
    -> Result<(), CallbackFailure> {
    if let Some(base) = original_context(owner(application)) { base.set_content_capture_options(options); }
    Ok(())
}
