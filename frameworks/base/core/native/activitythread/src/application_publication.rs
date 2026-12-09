// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityThread.java
// Copyright (C) 2006 The Android Open Source Project

//! Publishes ActivityThread's real Application, not an independent Context readiness registry.
use super::{ActivityThreadStartupError, NativeApplication, NativeApplicationContext};
use crate::native_activity_thread_package_manager::{
    create_application, current_application_lease, for_each_application, register_application,
    select_initial_application, ApplicationReaders, CurrentApplicationLease,
};
use native_context_abi::{ApplicationRef, PackageManagerRef, PackageManagerResult, StatusRef,
    UserManagerRef, UserManagerResult};
use native_utf16::EncodeUtf16 as _;
use std::ffi::c_void;
use std::sync::Arc;

struct PublishedApplication {
    // Retains the actual Application and therefore its package image/callback code.
    application: Arc<dyn NativeApplication>,
    context: NativeApplicationContext,
}

/// The allocating owner reads its own PublishedApplication while the original
/// mInitialApplication lease is live. No new process field or package lookup exists.
pub(super) fn initial() -> Option<(Arc<dyn NativeApplication>, NativeApplicationContext)> {
    let lease = current_application_lease()?;
    let application = unsafe { &*lease.owner_data().cast::<PublishedApplication>() };
    Some((application.application.clone(), application.context.clone()))
}

/// LoadedApk.mApplication cache hit, without reading or replacing mInitialApplication.
pub(super) fn for_package(context: &NativeApplicationContext, package: &str)
    -> Option<Arc<dyn NativeApplication>> {
    context.cached_application(package).map(for_context)
}

/// Reads the Application that owns this published Context handle.
fn for_context(context: crate::native_context_impl::ApplicationContext) -> Arc<dyn NativeApplication> {
    let lease = unsafe { CurrentApplicationLease::retain_loaded_application(context.as_owner_handle()) };
    let payload = unsafe { &*lease.owner_data().cast::<PublishedApplication>() };
    payload.application.clone()
}

/// Concrete immutable class supplied when this Application was published.
pub(crate) fn declared_class_name(context: crate::native_context_impl::ApplicationContext) -> Vec<u16> {
    for_context(context).application_class_name().to_utf16_vec()
}

/// Reads the class and identity of the same published Application used as Context.
pub(crate) fn object_to_string(
    context: crate::native_context_impl::ApplicationContext,
) -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
    let application = for_context(context);
    let base = application.clone().activity_application().application_reference();
    crate::native_application::application_object_to_string(&base, application.application_class_name())
}

/// The real process mAllApplications in publication order.
pub(super) fn all() -> Vec<Arc<dyn NativeApplication>> {
    let mut applications = Vec::new();
    for_each_application(|lease| {
        let payload = unsafe { &*lease.owner_data().cast::<PublishedApplication>() };
        applications.push(payload.application.clone());
    });
    applications
}

pub(super) fn make_initial(context: NativeApplicationContext, package: &str,
    create: impl FnOnce() -> Result<(Arc<dyn NativeApplication>, NativeApplicationContext), ActivityThreadStartupError>,
    before_initial: impl FnOnce(&Arc<dyn NativeApplication>) -> Result<(), ActivityThreadStartupError>)
    -> Result<Arc<dyn NativeApplication>, ActivityThreadStartupError> {
    let application = make(&context, package, false, create)?;
    before_initial(&application)?;
    // ActivityThread.attach/handleBindApplication select mInitialApplication, not LoadedApk.
    // The package cache already owns this exact object and failed creation never reaches here.
    let cached = context.cached_application(package).expect("make publishes the Application");
    let initial = unsafe { CurrentApplicationLease::retain_loaded_application(cached.as_owner_handle()) };
    select_initial_application(initial);
    Ok(application)
}

/// Internal LoadedApk.makeApplicationInner: reuse the existing Application or construct/attach
/// and publish it. A non-null default Instrumentation calls onCreate after publication, only
/// on a cache miss. Initial bind/system attach pass false and retain their outer onCreate point.
/// Does not change process defaults or mInitialApplication. Called only on ActivityThread.H.
pub(super) fn make(context: &NativeApplicationContext, package: &str,
    call_on_create: bool,
    create: impl FnOnce() -> Result<(Arc<dyn NativeApplication>, NativeApplicationContext), ActivityThreadStartupError>)
    -> Result<Arc<dyn NativeApplication>, ActivityThreadStartupError> {
    if let Some(cached) = for_package(context, package) { return Ok(cached); }
    // Cache hits do not construct a Context. On a miss, the allocating owner returns the
    // exact createAppContext object already passed to Application.attach.
    let (application, app_context) = create()?;
    publish(application.clone(), app_context, package);
    if call_on_create { application.on_create().map_err(|failure|
        super::startup_error::wrap_exception(format!("Unable to create application {}: ",
            application.application_class_name()), failure))?; }
    Ok(application)
}

fn publish(application: Arc<dyn NativeApplication>, context: NativeApplicationContext, package: &str) {
    unsafe extern "C" fn telephony_registry_manager(data: *const c_void,
        callback: native_context_abi::ContextReferenceResult, output: *mut c_void) {
        let application = &*data.cast::<PublishedApplication>();
        match application.context.telephony_registry_manager_reference() {
            Ok(reference) => callback(output, reference.as_ref().map_or(std::ptr::null(), |value| value), StatusRef::OK),
            Err(error) => callback(output, std::ptr::null(), StatusRef::borrow(&error)),
        }
    }
    unsafe extern "C" fn op_package_name(data: *const c_void,
        callback: native_context_abi::ContextStringResult, output: *mut c_void) {
        let application = &*data.cast::<PublishedApplication>();
        match application.context.op_package_name() {
            Ok(value) => callback(output, value.as_ptr(), value.len(), StatusRef::OK),
            Err(error) => callback(output, std::ptr::null(), 0, StatusRef::borrow(&error)),
        }
    }
    unsafe extern "C" fn user_manager(data: *const c_void, callback: UserManagerResult,
        output: *mut c_void) {
        let application = &*data.cast::<PublishedApplication>();
        match application.context.user_manager() {
            Ok(value) => callback(output, value.map_or(UserManagerRef::NULL,
                |value| value.into_native_ref()), StatusRef::OK),
            Err(status) => callback(output, UserManagerRef::NULL, StatusRef::borrow(&status)),
        }
    }
    unsafe extern "C" fn base_context(data: *const c_void) -> native_application_abi::Context {
        (*data.cast::<PublishedApplication>()).context.for_application_attach()
    }
    // Same-platform owner reader, bound atomically at this Application's allocation.
    // The shared field owner keeps its Application lease through this synchronous call.
    unsafe fn inherited_base(data: *const c_void)
        -> Result<Arc<dyn crate::native_context_theme_wrapper::BaseContext>, native_handler_runtime::CallbackFailure> {
        let application = (*data.cast::<PublishedApplication>()).application.clone();
        application.application_base_context()
    }
    unsafe fn application_object(data: *const c_void)
        -> Arc<dyn std::any::Any + Send + Sync> {
        let application = (*data.cast::<PublishedApplication>()).application.clone();
        crate::native_application::capture_activity_application(application.activity_application())
    }
    unsafe extern "C" fn release(data: *const c_void) {
        drop(Box::from_raw(data.cast_mut().cast::<PublishedApplication>()));
    }
    unsafe extern "C" fn package_manager(data: *const c_void, callback: PackageManagerResult,
        context: *mut c_void) {
        let application = &*data.cast::<PublishedApplication>();
        match application.context.package_manager() {
            Ok(value) => callback(context, value.map_or(PackageManagerRef::NULL,
                |value| value.into_native_ref()), StatusRef::OK),
            Err(status) => callback(context, PackageManagerRef::NULL, StatusRef::borrow(&status)),
        }
    }
    let code_source = application.application_code_source();
    let data = Box::into_raw(Box::new(PublishedApplication { application, context: context.clone() }));
    unsafe {
        let application = create_application(ApplicationRef {
            data: data.cast(), release, package_manager, context: base_context, user_manager,
            telephony_registry_manager, op_package_name,
        }, ApplicationReaders {
            base_context: inherited_base, application_object,
        }, code_source);
        let handle = Arc::as_ptr(&application).cast();
        context.set_outer_application(handle);
        register_application(&application);
        context.publish_loaded_application(package, handle);
    }
}

/// The allocating ActivityThread owner reads its own payload behind the same process field.
/// No Rust layout is interpreted by another image, and no second initial-Application slot exists.
pub(super) fn current() -> Option<Arc<dyn NativeApplication>> {
    let lease = current_application_lease()?;
    let payload = unsafe { &*lease.owner_data().cast::<PublishedApplication>() };
    Some(payload.application.clone())
}
