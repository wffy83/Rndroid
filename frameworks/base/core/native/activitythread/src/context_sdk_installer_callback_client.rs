// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SessionCallback/Executor API loans. No APP delegate list or Binder.
use super::{LauncherApps, PackageInstaller};
use native_application_abi::{Reference, SourceBinding};
use native_handler_runtime::{CallbackFailure,runnable_abi};
use std::{ffi::c_void, sync::Arc};

/// Same five callback arguments, borrowed only through the virtual invocation.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct InstallerSessionEvent {
    /// Created=1, badging=2, active=3, progress=4, finished=5.
    pub kind: i32,
    /// Original session ID.
    pub session_id: i32,
    /// Original active/success argument for those two methods.
    pub value: bool,
    /// Original progress argument, without additional session queries.
    pub progress: f32,
}
/// Same original callback virtual methods implemented by the APP.
pub trait InstallerSessionCallbackMethods: Send + Sync {
    /// Dispatches the selected original virtual method on its Executor.
    fn on_session_event(&self, event: InstallerSessionEvent) -> Result<(), CallbackFailure>;
}
/// Synchronous callback API fragment, not a cross-APP Rust trait.
#[repr(C)]
#[derive(Clone)]
pub struct InstallerSessionCallbackLoan {
    /// Same actual callback object identity, including duplicate registrations.
    pub object: native_application_abi::SharedReference,
    /// Publishes its enclosing original source at a real Binder escape.
    pub root: unsafe extern "C" fn(*const c_void, *mut Reference) -> *mut c_void,
    /// Invokes the original callback; its actual owner remains resident.
    pub event: unsafe extern "C" fn(*const c_void, InstallerSessionEvent) -> *mut c_void,
}
type Root = dyn Fn() -> Result<Reference, CallbackFailure> + Send + Sync;
struct CallbackFields { callback: Arc<dyn InstallerSessionCallbackMethods>, root: Arc<Root> }
/// Same SessionCallback allocation across register/unregister API calls.
#[derive(Clone)]
pub struct InstallerSessionCallback(InstallerSessionCallbackLoan);
impl InstallerSessionCallback {
    /// Root factory is inward until the real delegate is published to Binder.
    pub fn new(callback: Arc<dyn InstallerSessionCallbackMethods>, root_factory: Arc<Root>) -> Self {
        // API: M:android.content.pm.LauncherApps#registerPackageInstallerSessionCallback(java.util.concurrent.Executor,android.content.pm.PackageInstaller.SessionCallback)
        unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<CallbackFields>()); }
        // API: M:android.content.pm.LauncherApps#registerPackageInstallerSessionCallback(java.util.concurrent.Executor,android.content.pm.PackageInstaller.SessionCallback)
        unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<CallbackFields>())); }
        // API: M:android.content.pm.LauncherApps#registerPackageInstallerSessionCallback(java.util.concurrent.Executor,android.content.pm.PackageInstaller.SessionCallback)
        unsafe extern "C" fn root(data: *const c_void, output: *mut Reference) -> *mut c_void {
            match ((*data.cast::<CallbackFields>()).root)() {
                Ok(root) => { output.write(root); std::ptr::null_mut() },
                Err(original) => original.into_owned_handle(),
            }
        }
        // API: M:android.content.pm.PackageInstaller.SessionCallback#onCreated(int)
        unsafe extern "C" fn event(data: *const c_void, event: InstallerSessionEvent) -> *mut c_void {
            ((*data.cast::<CallbackFields>()).callback).on_session_event(event)
                .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
        }
        let callback = Arc::new(CallbackFields { callback, root: root_factory });
        Self(InstallerSessionCallbackLoan { object: unsafe { native_application_abi::SharedReference::from_owned(
            Reference::from_raw_parts(Arc::into_raw(callback).cast(), retain, release)) }, root, event })
    }
}
/// Same pooled original Runnable made for one callback, not an APP session DTO.
pub struct InstallerSessionRunnable {
    original:runnable_abi::Runnable,
    source:Reference,
}
impl Clone for InstallerSessionRunnable{
    fn clone(&self)->Self{Self{original:clone_runnable(&self.original),source:self.source.clone()}}
}
fn clone_runnable(original:&runnable_abi::Runnable)->runnable_abi::Runnable{
    runnable_abi::Runnable{instance:original.instance.clone(),callback_token:original.callback_token,
        run:original.run,class_name:original.class_name,
        class_name_length:original.class_name_length,owner_local:original.owner_local}
}
impl InstallerSessionRunnable {
    /// Original Runnable.run with its callback captures kept through return.
    pub fn run(&self) -> Result<(), CallbackFailure> {
        complete(unsafe{(self.original.run)(self.original.instance.as_ptr())})
    }
    /// Runs inline on the same Handler thread or posts this pooled Runnable to it.
    pub fn execute_on(&self, handler: &native_handler_runtime::Handler) -> Result<(), CallbackFailure> {
        if handler.is_current_thread() {
            return self.run();
        }
        // LauncherApps supplies the resident PooledLambda allocation and its
        // full source. The class name is the PooledLambda class's static text.
        let original = &self.original;
        let name = if original.class_name_length == 0 { &[] } else {
            unsafe { std::slice::from_raw_parts(original.class_name, original.class_name_length) }
        };
        let instance = unsafe { native_application_abi::SharedReference::from_owned(original.instance.clone()) };
        let runnable = unsafe { runnable_abi::SharedRunnable::from_owned(instance,
            native_handler_runtime::CallbackToken::from_raw(original.callback_token), original.run, name) };
        let source = unsafe { native_application_abi::SharedReference::from_owned(self.source.clone()) };
        handler.post_shared(&runnable, &source).map(|_| ())
    }
}
/// Actual caller-supplied original Executor implementation.
pub trait InstallerSessionExecutorMethods: Send + Sync {
    /// Execute preserves this Executor's inline/queue/rejection behavior. The
    /// complete source must survive all queued capture-release returns.
    fn execute(&self, runnable: InstallerSessionRunnable) -> Result<(), CallbackFailure>;
}
/// Executor API callback fragment; only C-layout references cross the APP edge.
#[repr(C)]
#[derive(Clone)]
pub struct InstallerSessionExecutorLoan {
    /// Same original Executor allocation.
    pub object: native_application_abi::SharedReference,
    /// Acquires its enclosing source at native publication.
    pub root: unsafe extern "C" fn(*const c_void, *mut Reference) -> *mut c_void,
    /// Executes the original Runnable on the original Executor.
    pub execute: unsafe extern "C" fn(*const c_void,*const runnable_abi::Runnable,*const Reference)->*mut c_void,
}
struct ExecutorFields { executor: Arc<dyn InstallerSessionExecutorMethods>, root: Arc<Root> }
/// Actual Executor API object passed to LauncherApps; not another executor.
#[derive(Clone)]
pub struct InstallerSessionExecutor(InstallerSessionExecutorLoan);
impl InstallerSessionExecutor {
    /// The root factory does not run before the real Binder publication.
    pub fn new(executor: Arc<dyn InstallerSessionExecutorMethods>, root_factory: Arc<Root>) -> Self {
        // API: M:android.content.pm.LauncherApps#registerPackageInstallerSessionCallback(java.util.concurrent.Executor,android.content.pm.PackageInstaller.SessionCallback)
        unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<ExecutorFields>()); }
        // API: M:android.content.pm.LauncherApps#registerPackageInstallerSessionCallback(java.util.concurrent.Executor,android.content.pm.PackageInstaller.SessionCallback)
        unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<ExecutorFields>())); }
        // API: M:android.content.pm.LauncherApps#registerPackageInstallerSessionCallback(java.util.concurrent.Executor,android.content.pm.PackageInstaller.SessionCallback)
        unsafe extern "C" fn root(data: *const c_void, output: *mut Reference) -> *mut c_void {
            match ((*data.cast::<ExecutorFields>()).root)() {
                Ok(root) => { output.write(root); std::ptr::null_mut() },
                Err(original) => original.into_owned_handle(),
            }
        }
        // API: M:android.content.pm.LauncherApps#registerPackageInstallerSessionCallback(java.util.concurrent.Executor,android.content.pm.PackageInstaller.SessionCallback)
        unsafe extern "C" fn execute(data: *const c_void,original:*const runnable_abi::Runnable,
            source:*const Reference)->*mut c_void {
            ((*data.cast::<ExecutorFields>()).executor).execute(InstallerSessionRunnable {
                original:clone_runnable(&*original),source:(*source).clone() })
                .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
        }
        Self(InstallerSessionExecutorLoan { object: unsafe {
            native_application_abi::SharedReference::from_owned(Reference::from_raw_parts(
                Arc::into_raw(Arc::new(ExecutorFields { executor, root: root_factory })).cast(),
                retain, release,
            ))
        }, root, execute })
    }
}
impl LauncherApps {
    /// Original executor-null check, synchronized delegate construction, IPC,
    /// and only then add to THIS LauncherApps mDelegates.
    pub fn register_package_installer_session_callback(&self, executor: Option<&InstallerSessionExecutor>,
        callback: Option<&InstallerSessionCallback>, code: &SourceBinding) -> Result<(), CallbackFailure> {
        complete(unsafe { native_context_sdk_launcher_apps_register_installer_callback(self.as_reference(),
            executor.map_or(std::ptr::null(), |value| &value.0),
            callback.map_or(std::ptr::null(), |value| &value.0), code) })
    }
    /// Original LA-list traversal calls PackageInstaller's independent method.
    /// It does not invent a direct unregisterCallback IPC on an empty PI list.
    pub fn unregister_package_installer_session_callback(&self, callback: Option<&InstallerSessionCallback>)
        -> Result<(), CallbackFailure> {
        complete(unsafe { native_context_sdk_launcher_apps_unregister_installer_callback(self.as_reference(),
            callback.map_or(std::ptr::null(), |value| &value.0)) })
    }
}
impl PackageInstaller {
    /// Original PackageInstaller list, not LauncherApps' separate mDelegates.
    pub fn unregister_session_callback(&self, callback: Option<&InstallerSessionCallback>)
        -> Result<(), CallbackFailure> {
        complete(unsafe { native_context_sdk_installer_unregister_session_callback(self.as_reference(),
            callback.map_or(std::ptr::null(), |value| &value.0)) })
    }
}
fn complete(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
extern "C" {
    fn native_context_sdk_launcher_apps_register_installer_callback(manager: *const Reference,
        executor: *const InstallerSessionExecutorLoan, callback: *const InstallerSessionCallbackLoan,
        code: *const SourceBinding) -> *mut c_void;
    fn native_context_sdk_launcher_apps_unregister_installer_callback(manager: *const Reference,
        callback: *const InstallerSessionCallbackLoan) -> *mut c_void;
    fn native_context_sdk_installer_unregister_session_callback(manager: *const Reference,
        callback: *const InstallerSessionCallbackLoan) -> *mut c_void;
}
