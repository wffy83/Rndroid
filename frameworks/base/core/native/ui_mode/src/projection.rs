// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Context-cached Framework UiModeManager's projection listener and contrast callback.
//! Listener state is a Framework client object; projection holders stay in UiModeManagerService.

#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
use crate::native_ui_mode_manager_interface::UiModeManagerBinder;
use binder::binder_impl::{Binder, BorrowedParcel, TransactionCode, FIRST_CALL_TRANSACTION,
    FLAG_ONEWAY};
use binder::{declare_binder_interface, BinderFeatures, ExceptionCode, FromIBinder, Interface,
    SpIBinder, Status, StatusCode, Strong};
use native_binder_death::proxy;
use native_framework_service_manager::{get_service_or_throw, GetServiceError};
use native_handler_runtime::{CallbackFailure, HandlerExecutor};
use native_monitor_client::Monitor;
use std::{collections::BTreeMap, sync::{Arc, Mutex, MutexGuard, Weak}};

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The Framework callback delivered by one registered projection listener.
pub trait ProjectionStateListener: Send + Sync {
    /// Receives active projection types and the original insertion-ordered package set.
    fn on_projection_state_changed(&self, active_types: i32, packages: Vec<String>)
        -> Result<(), CallbackFailure>;
}

/// Stable identity of one `UiModeManager.OnProjectionStateChangedListener`.
#[derive(Clone)]
pub struct ProjectionListenerObject(Arc<dyn ProjectionStateListener>);
impl ProjectionListenerObject {
    /// Creates the outer listener without registering or invoking it.
    pub fn new(listener: Arc<dyn ProjectionStateListener>) -> Self { Self(listener) }
    fn identity(&self) -> usize { Arc::as_ptr(&self.0) as *const () as usize }
}

/// Framework construction or registration failure, preserving lookup versus Binder failure.
#[derive(Debug)]
pub enum UiModeManagerError {
    /// The original `ServiceManager.getServiceOrThrow("uimode")` failed.
    Lookup(GetServiceError),
    /// An original `IUiModeManager` transaction failed.
    Binder(Status),
}
impl std::fmt::Display for UiModeManagerError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Lookup(error) => write!(output, "uimode lookup: {error}"),
            Self::Binder(error) => write!(output, "uimode Binder: {error}") }
    }
}
impl std::error::Error for UiModeManagerError {}
impl UiModeManagerError {
    /// Original UiModeManager catch(RemoteException)/rethrowFromSystemServer. Local
    /// unchecked failures keep their same Status/Throwable and are not recategorized.
    pub fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::Binder(status) => {
                let status = if native_binder_death::is_remote_aidl_exception_status(&status) {
                    native_binder_death::remote_exception::rethrow_from_system_server(status)
                } else { status };
                native_binder_death::failure::status_to_callback_failure(status)
            }
            other => CallbackFailure::new(other),
        }
    }
}

/// Native form of the same cached Framework `UiModeManager` object for one Context.
#[repr(transparent)]
pub struct NativeUiModeManager {
    storage: std::mem::ManuallyDrop<NativeUiModeManagerData>,
}

// Keep the original fields in one owner-local destructor. Arc consumers only
// retire this transparent holder; no extra allocation or lifetime edge is added.
#[doc(hidden)]
pub struct NativeUiModeManagerData {
    service: Strong<dyn UiModeManagerBinder>,
    contrast: Arc<Mutex<f32>>,
    _contrast_callback: Strong<dyn ContrastCallback>,
    monitor: Monitor,
    resources: Arc<ProjectionResources>,
    registered: Mutex<BTreeMap<usize, Strong<dyn ProjectionCallback>>>,
}

impl std::ops::Deref for NativeUiModeManager {
    type Target = NativeUiModeManagerData;
    #[inline(always)]
    fn deref(&self) -> &NativeUiModeManagerData { &self.storage }
}
impl std::ops::DerefMut for NativeUiModeManager {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut NativeUiModeManagerData { &mut self.storage }
}
impl Drop for NativeUiModeManager {
    #[inline(never)]
    fn drop(&mut self) {
        // Initialized once at construction and retired exactly once here.
        unsafe { std::mem::ManuallyDrop::drop(&mut self.storage) }
    }
}

#[derive(Default)]
#[repr(transparent)]
struct ProjectionResources {
    storage: std::mem::ManuallyDrop<ProjectionResourcesData>,
}

// Keep the original fields in one owner-local destructor. Arc consumers only
// retire this transparent holder; no extra allocation or lifetime edge is added.
#[doc(hidden)]
#[derive(Default)]
struct ProjectionResourcesData {
    entries: Mutex<BTreeMap<usize, ProjectionEntry>>,
}

impl std::ops::Deref for ProjectionResources {
    type Target = ProjectionResourcesData;
    #[inline(always)]
    fn deref(&self) -> &ProjectionResourcesData { &self.storage }
}
impl std::ops::DerefMut for ProjectionResources {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut ProjectionResourcesData { &mut self.storage }
}
impl Drop for ProjectionResources {
    #[inline(never)]
    fn drop(&mut self) {
        // Initialized once at construction and retired exactly once here.
        unsafe { std::mem::ManuallyDrop::drop(&mut self.storage) }
    }
}
struct ProjectionEntry {
    outer: Arc<dyn ProjectionStateListener>,
    executor: HandlerExecutor,
}

impl NativeUiModeManager {
    /// Performs `UiModeManager(Context)`'s service lookup, callback registration and contrast read.
    /// The Context owner caches this returned object; this module does not create a second cache.
    pub fn new() -> Result<Self, UiModeManagerError> {
        let binder = get_service_or_throw("uimode").map_err(UiModeManagerError::Lookup)?;
        let service = <dyn UiModeManagerBinder>::try_from(binder)
            .map_err(|error| UiModeManagerError::Binder(Status::from(error)))?;
        let contrast = Arc::new(Mutex::new(0.0));
        let callback = BnContrastCallback::new_binder(
            ContrastReceiver(Arc::clone(&contrast)), BinderFeatures::default());
        if let Err(error) = service.add_callback(callback.as_binder()) {
            if !native_binder_death::is_remote_aidl_exception_status(&error) {
                return Err(UiModeManagerError::Binder(error));
            }
            crate::native_log_output::error(crate::native_log_output::MAIN, "UiModeManager",
                &format!("Setup failed: UiModeManagerService is dead: {error}"));
        } else {
            match service.get_contrast() {
                Ok(value) => *lock(&contrast) = value,
                Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => {
                    crate::native_log_output::error(crate::native_log_output::MAIN, "UiModeManager",
                        &format!("Setup failed: UiModeManagerService is dead: {error}"));
                }
                Err(error) => return Err(UiModeManagerError::Binder(error)),
            }
        }
        Ok(Self { storage: std::mem::ManuallyDrop::new(NativeUiModeManagerData { service, contrast, _contrast_callback: callback,
            monitor: Monitor::new(), resources: Arc::new(ProjectionResources::default()),
            registered: Mutex::new(BTreeMap::new()) }), })
    }

    /// Returns the constructor/callback-maintained contrast for this cached manager.
    pub fn contrast(&self) -> f32 { *lock(&self.contrast) }

    /// The same manager's original live IUiModeManager query; no projection state cache.
    pub fn get_active_projection_types(&self) -> Result<i32, UiModeManagerError> {
        self.service.get_active_projection_types().map_err(UiModeManagerError::Binder)
    }

    /// Registers the original listener identity, retaining the exact AppScheduling executor.
    pub fn add_on_projection_state_changed_listener(&self, projection_type: i32,
        executor: HandlerExecutor, listener: &ProjectionListenerObject)
        -> Result<(), UiModeManagerError> {
        let _monitor = self.monitor.enter();
        let identity = listener.identity();
        if lock(&self.registered).contains_key(&identity) { return Ok(()); }
        let inner = BnProjectionCallback::new_binder(ProjectionReceiver {
            resources: Arc::downgrade(&self.resources), identity,
        }, BinderFeatures::default());
        lock(&self.resources.entries).insert(identity, ProjectionEntry {
            outer: Arc::clone(&listener.0), executor,
        });
        match self.service.add_projection_listener(inner.as_binder(), projection_type) {
            Ok(()) => { lock(&self.registered).insert(identity, inner); Ok(()) }
            Err(error) => {
                if native_binder_death::is_remote_aidl_exception_status(&error) {
                    lock(&self.resources.entries).remove(&identity);
                }
                Err(UiModeManagerError::Binder(error))
            }
        }
    }

    /// Unregisters the same original listener Binder, then releases its resource mapping.
    pub fn remove_on_projection_state_changed_listener(&self,
        listener: &ProjectionListenerObject) -> Result<(), UiModeManagerError> {
        let _monitor = self.monitor.enter();
        let identity = listener.identity();
        let Some(inner) = lock(&self.registered).get(&identity).cloned() else { return Ok(()); };
        self.service.remove_projection_listener(inner.as_binder())
            .map_err(UiModeManagerError::Binder)?;
        lock(&self.registered).remove(&identity);
        lock(&self.resources.entries).remove(&identity);
        Ok(())
    }
}

/// Original oneway `IUiModeManagerCallback` Binder contract.
pub trait ContrastCallback: Interface {
    /// Delivers the current user's contrast to the cached Framework manager.
    fn notify_contrast_changed(&self, contrast: f32) -> binder::Result<()>;
}
declare_binder_interface! {
    ContrastCallback["android.app.IUiModeManagerCallback"] {
        native: BnContrastCallback(on_contrast_transact),
        proxy: BpContrastCallback {},
        stability: binder::binder_impl::Stability::default(),
    }
}
struct ContrastReceiver(Arc<Mutex<f32>>);
impl Interface for ContrastReceiver {}
impl ContrastCallback for ContrastReceiver {
    fn notify_contrast_changed(&self, contrast: f32) -> binder::Result<()> {
        *lock(&self.0) = contrast;
        Ok(())
    }
}
impl ContrastCallback for Binder<BnContrastCallback> {
    fn notify_contrast_changed(&self, contrast: f32) -> binder::Result<()> {
        self.0.notify_contrast_changed(contrast)
    }
}
impl ContrastCallback for BpContrastCallback {
    fn notify_contrast_changed(&self, contrast: f32) -> binder::Result<()> {
        proxy::transact(&self.binder, FIRST_CALL_TRANSACTION, FLAG_ONEWAY, false,
            |mut data| data.write(&contrast))?;
        Ok(())
    }
}
fn on_contrast_transact(service: &dyn ContrastCallback, code: TransactionCode,
    data: &BorrowedParcel<'_>, _reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    if code != FIRST_CALL_TRANSACTION { return Err(StatusCode::UNKNOWN_TRANSACTION); }
    let contrast: f32 = data.read()?;
    no_trailing(data)?;
    service.notify_contrast_changed(contrast).map_err(|error| error.transaction_error())
}

/// Original oneway `IOnProjectionStateChangedListener` Binder contract.
pub trait ProjectionCallback: Interface {
    /// Delivers the active types and projecting package list.
    fn on_projection_state_changed(&self, active_types: i32, packages: Vec<String>)
        -> binder::Result<()>;
}
declare_binder_interface! {
    ProjectionCallback["android.app.IOnProjectionStateChangedListener"] {
        native: BnProjectionCallback(on_projection_transact),
        proxy: BpProjectionCallback {},
        stability: binder::binder_impl::Stability::default(),
    }
}
struct ProjectionReceiver { resources: Weak<ProjectionResources>, identity: usize }
impl Interface for ProjectionReceiver {}
impl ProjectionCallback for ProjectionReceiver {
    fn on_projection_state_changed(&self, active_types: i32, packages: Vec<String>)
        -> binder::Result<()> {
        let Some(resources) = self.resources.upgrade() else { return Ok(()); };
        let Some((outer, executor)) = lock(&resources.entries).get(&self.identity)
            .map(|entry| (Arc::clone(&entry.outer), entry.executor.clone())) else { return Ok(()); };
        // Java InnerListener copies the list into ArraySet before scheduling the outer listener.
        let mut unique = Vec::with_capacity(packages.len());
        for package in packages { if !unique.contains(&package) { unique.push(package); } }
        executor.execute_fallible_classified("android.os.Handler", move ||
            outer.on_projection_state_changed(active_types, unique))
            .map_err(|error| Status::new_exception_str(ExceptionCode::ILLEGAL_STATE,
                Some(&error.to_string())))
    }
}
impl ProjectionCallback for Binder<BnProjectionCallback> {
    fn on_projection_state_changed(&self, active_types: i32, packages: Vec<String>)
        -> binder::Result<()> { self.0.on_projection_state_changed(active_types, packages) }
}
impl ProjectionCallback for BpProjectionCallback {
    fn on_projection_state_changed(&self, active_types: i32, packages: Vec<String>)
        -> binder::Result<()> {
        proxy::transact(&self.binder, FIRST_CALL_TRANSACTION, FLAG_ONEWAY, false,
            |mut data| { data.write(&active_types)?; data.write(&packages) })?;
        Ok(())
    }
}
fn on_projection_transact(service: &dyn ProjectionCallback, code: TransactionCode,
    data: &BorrowedParcel<'_>, _reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    if code != FIRST_CALL_TRANSACTION { return Err(StatusCode::UNKNOWN_TRANSACTION); }
    let active_types: i32 = data.read()?;
    let packages: Vec<String> = data.read()?;
    no_trailing(data)?;
    service.on_projection_state_changed(active_types, packages)
        .map_err(|error| error.transaction_error())
}
fn no_trailing(data: &BorrowedParcel<'_>) -> Result<(), StatusCode> {
    if data.get_data_position() == data.get_data_size() { Ok(()) }
    else { Err(StatusCode::BAD_VALUE) }
}

/// Converts an original projection Binder into the typed callback interface for the service.
pub fn projection_callback_from_binder(binder: SpIBinder)
    -> binder::Result<Strong<dyn ProjectionCallback>> {
    <dyn ProjectionCallback>::try_from(binder).map_err(Status::from)
}

/// Converts an original contrast Binder into the typed callback interface for the service.
pub fn contrast_callback_from_binder(binder: SpIBinder)
    -> binder::Result<Strong<dyn ContrastCallback>> {
    <dyn ContrastCallback>::try_from(binder).map_err(Status::from)
}
