// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure LauncherApps API facade and exact selected Callback argument loans.
#[path = "context_sdk_launcher_apps_dump_client.rs"] mod dump;
use super::Context;
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_handler_runtime::{CallbackFailure, Handler};
use std::{ffi::c_void, mem::MaybeUninit, sync::Arc};

#[path = "context_sdk_launcher_apps_read_client.rs"]
mod read;
pub use read::{ApplicationInfo, ActivityInfo, LauncherActivityInfo, SessionInfo, PackageInstaller, ShortcutInfo};
#[path = "context_sdk_installer_callback_client.rs"]
mod installer_callback;
pub use installer_callback::{InstallerSessionCallback, InstallerSessionCallbackLoan,
    InstallerSessionCallbackMethods, InstallerSessionEvent, InstallerSessionExecutor,
    InstallerSessionExecutorLoan, InstallerSessionExecutorMethods, InstallerSessionRunnable};

/// Original nullable immutable String argument, with Java UTF-16 contents.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LauncherText {
    /// Original UTF-16 units, borrowed until callback return.
    pub units: *const u16,
    /// Unit count, distinct from nullable presence.
    pub length: usize,
    /// Whether the original String argument is nonnull.
    pub present: bool,
}
impl LauncherText {
    /// Borrows the current synchronous Callback String argument only.
    /// # Safety
    /// Issuer's event loan remains live for this callback; this borrow cannot escape.
    pub unsafe fn borrowed(&self) -> Option<&[u16]> {
        self.present.then(|| if self.length == 0 { &[] }
            else { std::slice::from_raw_parts(self.units, self.length) })
    }
}
/// Original selected callback payload; no owner state/manager crosses this loan.
#[repr(C)]
pub struct LauncherPackageEventLoan {
    /// Original CallbackMessageHandler message IDs 1 through 9.
    pub kind: i32,
    /// Original callback UserHandle identifier.
    pub user_id: i32,
    /// Single-package callback argument, retaining nullable semantics.
    pub package_name: LauncherText,
    /// Original multiple-package callback elements.
    pub package_names: *const LauncherText,
    /// Number of package elements borrowed through return.
    pub package_names_length: usize,
    /// Original available/unavailable replacing argument.
    pub replacing: bool,
    /// Canonical references to the complete SAME received ShortcutInfo objects.
    /// The array is borrowed through callback return, not a minimum-field DTO.
    pub shortcuts: *const Reference,
    /// Same original callback list's element count.
    pub shortcuts_length: usize,
    /// Original package-loading progress float.
    pub loading_progress: f32,
}
impl LauncherPackageEventLoan {
    /// Retains the exact callback list elements for the original Model task.
    /// Labels, activities, flags, intents and icon-resource fields remain in
    /// each original Framework object; this does not create new ShortcutInfos.
    /// # Safety
    /// This event is the current synchronous callback argument loan. Its paired
    /// Frame issuer keeps the reference array live until the callback returns.
    pub unsafe fn shortcut_infos(&self) -> Vec<ShortcutInfo> {
        if self.shortcuts_length == 0 { return Vec::new(); }
        std::slice::from_raw_parts(self.shortcuts, self.shortcuts_length).iter()
            .map(|value| ShortcutInfo::from_owned_reference(value.clone())).collect()
    }
}
/// Original Callback implementation with its inward root issuer. Runtime state
/// stays in Frame's original LauncherApps and CallbackMessageHandler objects.
#[repr(C)]
#[derive(Clone)]
pub struct LauncherCallbackLoan {
    /// Same actual Callback allocation.
    pub object: native_application_abi::SharedReference,
    /// Acquires its enclosing owner at actual native Binder/Handler publication.
    pub root: unsafe extern "C" fn(*const c_void, *mut Reference) -> *mut c_void,
    /// Dispatches one synchronous borrowed original callback argument set.
    pub event: unsafe extern "C" fn(*const c_void, *const LauncherPackageEventLoan) -> *mut c_void,
}
/// Original locally implemented API Callback virtual methods. Only the current
/// event is borrowed; an implementation must preserve its normal/default bodies.
pub trait LauncherAppsCallback: Send + Sync {
    /// Original selected callback virtual method, on its registered Looper.
    fn on_package_event(&self, event: &LauncherPackageEventLoan) -> Result<(), CallbackFailure>;
}
type RootFactory = dyn Fn() -> Result<Reference, CallbackFailure> + Send + Sync;
struct CallbackFields { callback: Arc<dyn LauncherAppsCallback>, root: Arc<RootFactory> }
/// Same callback identity across registrations; no fake registration handle/Drop.
#[derive(Clone)]
pub struct LauncherCallback(LauncherCallbackLoan);
impl LauncherCallback {
    /// Original callback object with an inward enclosing-owner factory. Frame
    /// acquires its complete strong root when an actual Binder/Handler escapes.
    pub fn new(callback: Arc<dyn LauncherAppsCallback>, root_factory: Arc<RootFactory>) -> Self {
        // API: M:android.content.pm.LauncherApps#registerCallback(android.content.pm.LauncherApps.Callback,android.os.Handler)
        unsafe extern "C" fn retain(data: *const c_void) {
            Arc::increment_strong_count(data.cast::<CallbackFields>());
        }
        // API: M:android.content.pm.LauncherApps#registerCallback(android.content.pm.LauncherApps.Callback,android.os.Handler)
        unsafe extern "C" fn release(data: *const c_void) {
            drop(Arc::from_raw(data.cast::<CallbackFields>()));
        }
        // API: M:android.content.pm.LauncherApps#registerCallback(android.content.pm.LauncherApps.Callback,android.os.Handler)
        unsafe extern "C" fn root(data: *const c_void, output: *mut Reference) -> *mut c_void {
            match ((*data.cast::<CallbackFields>()).root)() {
                Ok(value) => { output.write(value); std::ptr::null_mut() },
                Err(original) => original.into_owned_handle(),
            }
        }
        // API: M:android.content.pm.LauncherApps.Callback#onPackageRemoved(String,android.os.UserHandle)
        unsafe extern "C" fn event(data: *const c_void, event: *const LauncherPackageEventLoan) -> *mut c_void {
            ((*data.cast::<CallbackFields>()).callback).on_package_event(&*event)
                .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
        }
        Self(LauncherCallbackLoan { object: unsafe { native_application_abi::SharedReference::from_owned(
            Reference::from_raw_parts(Arc::into_raw(Arc::new(CallbackFields {
                callback, root: root_factory,
            })).cast(), retain, release)) }, root, event })
    }
}
/// Same original Context-cached LauncherApps allocation/fields; no APP manager.
#[repr(transparent)]
#[derive(Clone)]
pub struct LauncherApps(SharedReference);
impl Context {
    /// Original typed Context.getSystemService(LauncherApps.class). Constructor
    /// and original cache/failure state remain in the same Framework Context.
    pub fn launcher_apps(&self) -> Result<LauncherApps, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let failure = unsafe { native_context_sdk_launcher_apps(self.base.object.as_ptr(), output.as_mut_ptr()) };
        if failure.is_null() { Ok(unsafe { output.assume_init() }) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
}
impl LauncherApps {
    /// Admits a lease issued by the original LauncherApps provider.
    #[doc(hidden)]
    pub fn from_owner_reference(reference: Reference) -> Option<Self> {
        super::shared_manager(reference, native_application_abi::ReferenceClass::CONTEXT_LAUNCHER_APPS).map(Self)
    }
    /// Same original API object for repository/controller constructor fields.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
    /// Original synchronized register, distinct async Handler on supplied same
    /// Looper, and first-listener IPC. Partial failures keep original mutations.
    pub fn register_callback(&self, callback: Option<&LauncherCallback>, handler: Option<&Handler>,
        source: &SourceBinding) -> Result<(), CallbackFailure> {
        let queue = handler.map(Handler::queue);
        let failure = unsafe { native_context_sdk_launcher_apps_register_callback(self.as_reference(),
            callback.map_or(std::ptr::null(), |value| &value.0),
            queue.map_or(std::ptr::null(), |queue| queue.into_owned_native_handle()), source) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original explicit unregister; there is no automatic last-Reference IPC.
    pub fn unregister_callback(&self, callback: Option<&LauncherCallback>) -> Result<(), CallbackFailure> {
        let failure = unsafe { native_context_sdk_launcher_apps_unregister_callback(self.as_reference(),
            callback.map_or(std::ptr::null(), |value| &value.0)) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
}
extern "C" {
    fn native_context_sdk_launcher_apps(context: *const c_void, output: *mut LauncherApps) -> *mut c_void;
    fn native_context_sdk_launcher_apps_register_callback(manager: *const Reference,
        callback: *const LauncherCallbackLoan, owned_queue: *const c_void,
        source: *const SourceBinding) -> *mut c_void;
    fn native_context_sdk_launcher_apps_unregister_callback(manager: *const Reference,
        callback: *const LauncherCallbackLoan) -> *mut c_void;
}
