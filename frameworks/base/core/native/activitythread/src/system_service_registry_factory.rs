// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original selected SystemServiceRegistry module registrations and Context-aware factories.
//! This is class registration metadata, not a manager instance cache or service authority.
use super::super::NativeApplicationContext;
use crate::native_app_search_manager::AppSearchManager;
use binder::unstable_api::AsNative;
use native_context_sdk_abi::{Complete, Reference, ServiceFactory, ServiceFactoryArgs, StatusRef, Text};
use native_handler_runtime::CallbackFailure;
use once_cell::sync::Lazy;
use std::{collections::HashMap, ffi::c_void, sync::{Mutex, atomic::{AtomicBool, Ordering}}};

#[derive(Clone, Copy)]
enum Entry {
    AppSearch,
    Module { factory: ServiceFactory, with_binder: bool },
}
static INITIALIZING: AtomicBool = AtomicBool::new(false);
// Original class-initialization entry serializes other threads. This is metadata for that
// same class, not a Context cache, Binder authority or a second initialization service.
static INITIALIZING_THREAD: Mutex<Option<std::thread::ThreadId>> = Mutex::new(None);
static FACTORIES: Lazy<Mutex<HashMap<String, Entry>>> = Lazy::new(|| Mutex::new(HashMap::new()));
static INITIALIZED: Lazy<Result<(), CallbackFailure>> = Lazy::new(|| {
    struct Finally;
    impl Drop for Finally { fn drop(&mut self) {
        INITIALIZING.store(false, Ordering::Release);
        *INITIALIZING_THREAD.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    } }
    *INITIALIZING_THREAD.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
        Some(std::thread::current().id());
    INITIALIZING.store(true, Ordering::Release);
    let _finally = Finally;
    // Original selected order: lines1585 -> 1591 -> 1604. Other original
    // module wrappers retain their existing owners; no deferred class is registered as empty.
    invoke(native_connectivity_framework_register_service_wrappers)?;
    // Original SystemServiceRegistry.java:1591, before the line1604 initializer.
    // Registering the module's producer performs no lookup or manager construction.
    check_registration()?;
    insert("app_search", Entry::AppSearch);
    invoke(native_connectivity_framework_tiramisu_register_service_wrappers)
});
extern "C" {
    fn native_connectivity_framework_register_service_wrappers(result: Complete, out: *mut c_void);
    fn native_connectivity_framework_tiramisu_register_service_wrappers(result: Complete, out: *mut c_void);
}
fn invoke(operation: unsafe extern "C" fn(Complete, *mut c_void)) -> Result<(), CallbackFailure> {
    // API: M:android.net.ConnectivityFrameworkInitializer#registerServiceWrappers()
    unsafe extern "C" fn receive(out: *mut c_void, status: StatusRef, failure: *mut c_void) {
        *out.cast::<Option<Result<(), CallbackFailure>>>() = Some(if !failure.is_null() {
            Err(CallbackFailure::from_owned_handle(failure))
        } else { status.copy_result().map_err(native_binder_failure_sdk::status_to_callback_failure) });
    }
    let mut result: Option<Result<(), CallbackFailure>> = None;
    unsafe { operation(receive, (&mut result as *mut Option<Result<(), CallbackFailure>>).cast()); }
    result.expect("original module registration synchronous completion")
}

/// ContextImpl.createServiceCache's selected registration phase, before Context construction
/// proceeds to its ContentResolver and Resources. This does not invoke a service factory.
pub(super) fn initialize_for_context() -> Result<(), CallbackFailure> {
    (*INITIALIZED).clone()
}

/// The selected original module factory; lookup happens before its invocation.
pub(super) fn create(name: &str, context: &NativeApplicationContext,
    connectivity: *const native_connectivity_manager_client::ConstructorContext)
    -> Result<Option<Reference>, CallbackFailure> {
    initialize_for_context()?;
    let entry = FACTORIES.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(name).copied().expect("selected original wrapper registration");
    let Entry::Module { factory, with_binder } = entry else {
        unreachable!("AppSearchManager has a typed factory")
    };
    let mut binder = if with_binder {
        let Some(service) = super::context_aware_service_binder(name)? else { return Ok(None); };
        Some(service)
    } else { None };
    let binder = binder.as_mut().map_or(std::ptr::null_mut(), |service| service.as_native_mut());
    let args = ServiceFactoryArgs { outer: context.manager_outer_reference(), connectivity };
    // API: M:android.content.Context#getSystemService(Class<T>)
    unsafe extern "C" fn receive(out: *mut c_void, value: *const Reference,
        status: StatusRef, failure: *mut c_void) {
        *out.cast::<Option<Result<Option<Reference>, CallbackFailure>>>() = Some(if !failure.is_null() {
            Err(CallbackFailure::from_owned_handle(failure))
        } else { status.copy_result().map_err(native_binder_failure_sdk::status_to_callback_failure)
            .map(|_| value.as_ref().cloned()) });
    }
    let mut result: Option<Result<Option<Reference>, CallbackFailure>> = None;
    unsafe { (factory.create.expect("original non-null producer"))(&args, binder, receive,
        (&mut result as *mut Option<Result<Option<Reference>, CallbackFailure>>).cast()); }
    result.expect("original Context-aware createService synchronous result")
}

pub(super) fn create_app_search(context: &NativeApplicationContext)
    -> Result<Option<AppSearchManager>, CallbackFailure> {
    initialize_for_context()?;
    let entry = FACTORIES.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        .get("app_search").copied();
    assert!(matches!(entry, Some(Entry::AppSearch)), "original AppSearchManager registration");
    let Some(binder) = super::context_aware_service_binder("app_search")? else { return Ok(None); };
    AppSearchManager::new(context.cached_manager_context(), binder).map(Some)
}

fn check_registration() -> Result<(), CallbackFailure> {
    let initializing_here = INITIALIZING_THREAD.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref().is_some_and(|thread| *thread == std::thread::current().id());
    if !initializing_here {
        // Wait for the thread doing the original class initialization.
        (*INITIALIZED).clone()?;
    }
    if !INITIALIZING.load(Ordering::Acquire) {
        return Err(super::super::context_failure::illegal_state(
            "Internal error: registerContextAwareService can only be called during class initialization."));
    }
    Ok(())
}

fn insert(name: &str, entry: Entry) {
    // Original registerService replaces the fetcher for this name.
    FACTORIES.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(name.to_owned(), entry);
}

/// Original registration overloads with the VM-only class token removed.
/// # Safety
/// Name and producer are borrowed for registration; original initialization is required.
/// No manager object, Context or Binder lookup is performed here.
// API: M:android.app.SystemServiceRegistry#registerContextAwareService(String,Class<TServiceClass>,android.app.SystemServiceRegistry.ContextAwareServiceProducerWithBinder<TServiceClass>), M:android.app.SystemServiceRegistry#registerContextAwareService(String,Class<TServiceClass>,android.app.SystemServiceRegistry.ContextAwareServiceProducerWithoutBinder<TServiceClass>)
#[no_mangle]
pub unsafe extern "C" fn native_system_service_registry_register_context_aware_service(
    name: Text, with_binder: bool, factory: ServiceFactory, result: Complete, out: *mut c_void) {
    let value = (|| {
        check_registration()?;
        if !name.present { return Err(super::super::context_failure::null_pointer()); }
        let name = std::str::from_utf8(std::slice::from_raw_parts(name.bytes, name.len))
            .expect("SDK service name UTF-8");
        if name.is_empty() { return Err(super::super::context_failure::argument("String is empty or null")); }
        if factory.create.is_none() { return Err(super::super::context_failure::null_pointer()); }
        insert(name, Entry::Module { factory, with_binder });
        Ok(())
    })();
    match value { Ok(()) => result(out, StatusRef::OK, std::ptr::null_mut()),
        Err(failure) => result(out, StatusRef::OK, failure.into_owned_handle()) }
}
