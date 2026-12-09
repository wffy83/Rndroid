// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DisplayManagerGlobal's shared instance and ResourcesManager display-info query path.

#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
#[cfg(native_framework_libcore)]
use crate::native_property_invalidated_cache as property_cache;
#[cfg(native_framework_libcore)]
use crate::native_display_metrics_value;
#[cfg(not(native_framework_libcore))]
use native_property_invalidated_cache_client as property_cache;
#[cfg(not(native_framework_libcore))]
extern crate self as native_display_manager_global;
#[cfg(not(native_framework_libcore))]
extern crate native_default_compatibility_info_client;
#[cfg(not(native_framework_libcore))]
extern crate native_display;
#[cfg(not(native_framework_libcore))]
extern crate native_display_adjustments;
#[cfg(not(native_framework_libcore))]
extern crate native_display_info;
#[cfg(not(native_framework_libcore))]
extern crate native_display_manager_client;
#[cfg(not(native_framework_libcore))]
extern crate native_display_manager_interface;
#[cfg(not(native_framework_libcore))]
extern crate native_display_mode;
#[cfg(not(native_framework_libcore))]
extern crate native_overlay_properties;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::Parcel;
use binder::{BinderFeatures, FromIBinder, Interface, Status, StatusCode, Strong};
use native_color_space_client::NamedColorSpace;
#[cfg(native_framework_libcore)]
use crate::native_system_resources::DisplayResources;
#[cfg(not(native_framework_libcore))]
use native_display_client::Resources as DisplayResources;
use crate::native_display_info::DisplayInfo;
use crate::native_display_manager_interface::{
    BnNativeDisplayManagerCallback, NativeDisplayManager, NativeDisplayManagerCallback,
};
use crate::native_overlay_properties::OverlayProperties;
use property_cache::{PropertyInvalidatedCache, QueryError};
use std::ffi::c_void;
use std::sync::{Arc, Mutex, Weak};
use native_monitor_client::Monitor;
use native_display_client::QueryError as DisplayQueryError;
use crate::native_display_manager_client::DisplayListenerDelegate;
mod manager;
pub use manager::DisplayManager;
/// Original DisplayManager's existing nullable mGlobal, from its allocating owner.
pub fn global_for_manager(client: &DisplayManager) -> Option<GlobalReference> {
    client.retained_global()
}

/// Original static invalidation entry, with no private generation counter in DMS or its clients.
pub fn invalidate_display_info_cache() -> Result<(), property_cache::PropertyWriteError> {
    property_cache::invalidate(c"cache_key.display_info")
}

struct QueryState {
    callback: Option<Strong<dyn NativeDisplayManagerCallback>>,
    listeners: Vec<ListenerRecord>,
    registered_mask: i64,
}
#[derive(Clone)]
struct ListenerRecord {
    delegate: Arc<DisplayListenerDelegate>,
    mask: i64,
}

struct DisplayManagerGlobal {
    manager: Strong<dyn NativeDisplayManager>,
    lock: Monitor,
    cache: PropertyInvalidatedCache,
    state: Mutex<QueryState>,
    _wide_color_space: NamedColorSpace,
    _overlay_properties: Option<Arc<OverlayProperties>>,
}
static INSTANCE: once_cell::sync::Lazy<(Monitor, Mutex<Option<Arc<DisplayManagerGlobal>>>)> =
    once_cell::sync::Lazy::new(|| (Monitor::new(), Mutex::new(None)));

/// Strong reference to the original process-wide DisplayManagerGlobal. It owns
/// no display cache, callback table or constructor state of its own.
#[derive(Clone)]
pub struct GlobalReference(Arc<DisplayManagerGlobal>);

/// Typed same-platform getInstance, including the original nullable service result.
pub fn global_instance() -> Result<Option<GlobalReference>, native_handler_runtime::CallbackFailure> {
    instance().map(|global| global.map(GlobalReference)).map_err(creation_failure)
}

/// Same DisplayManager constructor failure, transferred once to its original
/// same-platform consumer. No second getInstance/query or Throwable reconstruction.
pub fn creation_failure(error: crate::native_display_manager_client::CreationError)
    -> native_handler_runtime::CallbackFailure {
    match error {
        crate::native_display_manager_client::CreationError::Query(error) => {
            let status = match error { DisplayQueryError::Framework(status)
                | DisplayQueryError::DeadSystem(status)
                | DisplayQueryError::RemoteFromSystemServer(status) => status };
            native_binder_failure_sdk::status_to_callback_failure(status)
        }
        crate::native_display_manager_client::CreationError::ColorSpace(error) => {
            // Transfer the same shared Throwable leaf and its actual readout. No
            // diagnostic string is parsed to infer its class or reconstruct it.
            let operations = *error.readout();
            let wire = error.into_wire();
            unsafe { native_handler_runtime::CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
                error: native_thread_abi::Failure { payload: wire.exception,
                    destroy: Some(native_throwable_print_abi::leaf::native_throwable_leaf_release),
                    describe: operations.describe },
                thread_death: operations.thread_death, print_stack: operations.print_stack,
                readout: native_throwable_print_abi::BorrowedException {
                    context: wire.exception, operations },
            }) }
        }
    }
}

impl GlobalReference {
    /// Original uncached getBrightnessInfo and RemoteException system-server
    /// rethrow, using this same manager rather than a second service lookup.
    pub fn brightness_info(&self, id: i32)
        -> Result<Option<crate::native_display_manager_interface::BrightnessInfo>, native_handler_runtime::CallbackFailure> {
        self.0.manager.get_brightness_info(id)
            .map_err(|cause| display_query_failure(query_error(cause)))
    }
    /// Original uncached getBrightness with Remote rethrowFromSystemServer.
    pub fn get_brightness(&self,id:i32)->Result<f32,native_handler_runtime::CallbackFailure>{
        self.0.manager.get_brightness(id)
            .map_err(|cause|display_query_failure(query_error(cause)))
    }
    /// Original setBrightness on the same service, without a local value/cache.
    pub fn set_brightness(&self,id:i32,value:f32)->Result<(),native_handler_runtime::CallbackFailure>{
        self.0.manager.set_brightness(id,value)
            .map_err(|cause|display_query_failure(query_error(cause)))
    }
    /// Original no-argument getDisplayIds excludes disabled displays and uses
    /// this same Global's service, monitor and existing callback allocation.
    pub fn display_ids(&self) -> Result<Vec<i32>, native_handler_runtime::CallbackFailure> {
        self.0.display_ids(false).map_err(|cause| display_query_failure(query_error(cause)))
    }

    /// Query the same Global cache and display-service receiver.
    pub fn get_display_info(&self, id: i32)
        -> Result<Option<DisplayInfo>, native_handler_runtime::CallbackFailure> {
        self.0.display_info(id).map_err(native_binder_failure_sdk::status_to_callback_failure)
    }

    /// Register through the same Delegate generation/mask and Global listener table.
    pub fn register_display_listener(&self,
        listener: Arc<dyn crate::native_display_manager_client::DisplayListener>,
        handler: Option<&native_handler_runtime::Handler>, events_mask: i64)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let prepared = crate::native_display_manager_client::prepare_display_listener(listener, handler, events_mask)?;
        self.0.register_listener(prepared, events_mask)
            .map_err(display_query_failure)
    }

    /// Remove the same listener/delegate from the original Global table. No new
    /// springboard is constructed and an absent identity has no side effects.
    pub fn unregister_display_listener(&self,
        listener: &Arc<dyn crate::native_display_manager_client::DisplayListener>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let identity = listener.identity();
        self.0.unregister_listener(identity)
            .map_err(display_query_failure)
    }
}

fn query_error(cause: Status) -> DisplayQueryError {
    if native_binder_death::is_remote_aidl_exception_status(&cause) {
        let dead = cause.is_dead_object();
        let exception = native_binder_death::remote_exception::rethrow_from_system_server(cause);
        if dead { DisplayQueryError::DeadSystem(exception) }
        else { DisplayQueryError::RemoteFromSystemServer(exception) }
    } else { DisplayQueryError::Framework(cause) }
}

/// Original query failure after its existing Remote-only rethrow boundary.
pub fn display_query_failure(error: DisplayQueryError) -> native_handler_runtime::CallbackFailure {
    let status = match error { DisplayQueryError::Framework(status)
        | DisplayQueryError::DeadSystem(status) | DisplayQueryError::RemoteFromSystemServer(status) => status };
    native_binder_failure_sdk::status_to_callback_failure(status)
}

struct DisplayManagerCallback(Weak<DisplayManagerGlobal>);
impl Interface for DisplayManagerCallback {}
impl NativeDisplayManagerCallback for DisplayManagerCallback {
    fn on_display_event(&self, display_id: i32, event: i32) -> binder::Result<()> {
        let global = self.0.upgrade().ok_or(StatusCode::DEAD_OBJECT)?;
        let (info, listeners) = {
            let _lock = global.lock.enter();
            // USE_CACHE=false. Query under mLock even for removed displays, then leave mLock
            // before invoking any listener executor (which can synchronously re-enter Global).
            let info = global.display_info(display_id)?;
            let listeners = global.state.lock().unwrap().listeners.clone();
            (info, listeners)
        };
        for record in listeners {
            record.delegate.send(display_id, event, info.clone())
                .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
        }
        Ok(())
    }
}

/// Original DisplayManagerGlobal.isUidPresentOnDisplay; no cache, monitor or identity clear
/// is added around this query. DMS performs its own original clear/restore at the Binder entry.
/// # Safety
/// complete/context are live for this synchronous call; StatusRef borrows the live error.
#[no_mangle]
pub unsafe extern "C" fn native_display_manager_global_is_uid_present(uid: i32, display_id: i32,
    complete: unsafe extern "C" fn(*mut c_void, bool, i32, native_context_abi::StatusRef,
        *const native_color_space_client::ErrorWire), context: *mut c_void) {
    let result = instance().and_then(|global| {
        let global = global.ok_or_else(|| crate::native_display_manager_client::CreationError::Query(
            DisplayQueryError::Framework(Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                Some("DisplayManagerGlobal.getInstance()")))))?;
        global.manager.is_uid_present_on_display(uid, display_id).map_err(query_error)
            .map_err(crate::native_display_manager_client::CreationError::Query)
    });
    match result {
        Ok(present) => complete(context, present, 0, native_context_abi::StatusRef::OK, std::ptr::null()),
        Err(crate::native_display_manager_client::CreationError::ColorSpace(error)) =>
            complete(context, false, 3, native_context_abi::StatusRef::OK, &error.borrow_wire()),
        Err(crate::native_display_manager_client::CreationError::Query(error)) => {
            let (kind, cause) = match &error { DisplayQueryError::Framework(cause) => (0, cause),
                DisplayQueryError::DeadSystem(cause) => (1, cause),
                DisplayQueryError::RemoteFromSystemServer(cause) => (2, cause) };
            complete(context, false, kind, native_context_abi::StatusRef::borrow(cause), std::ptr::null());
        }
    }
}

fn instance() -> Result<Option<Arc<DisplayManagerGlobal>>, crate::native_display_manager_client::CreationError> {
    let _class_lock = INSTANCE.0.enter();
    if let Some(global) = INSTANCE.1.lock().unwrap().clone() { return Ok(Some(global)); }
    let binder = native_framework_service_manager::get_service("display").ok().flatten();
    let binder = match binder {
        Some(binder) => binder,
        None => return Ok(None),
    };
    let manager = <dyn NativeDisplayManager>::try_from(binder).map_err(|e| query_error(e.into()))?;
    // Original field initialization precedes the constructor's two remote operations.
    let cache =
        PropertyInvalidatedCache::new("cache_key.display_info", "cache_key.display_info", 8)
            .expect("constant display cache name has no NUL");
    let wide_color_space = NamedColorSpace::from_ordinal(
        manager
            .get_preferred_wide_gamut_color_space_id()
            .map_err(query_error)?,
    )
    .map_err(crate::native_display_manager_client::CreationError::ColorSpace)?;
    let overlay_properties = manager.get_overlay_support().map_err(query_error)?;
    let global = Arc::new(DisplayManagerGlobal {
        manager,
        lock: Monitor::new(),
        cache,
        state: Mutex::new(QueryState {
            callback: None,
            listeners: Vec::new(),
            registered_mask: 0,
        }),
        _wide_color_space: wide_color_space,
        _overlay_properties: overlay_properties,
    });
    *INSTANCE.1.lock().unwrap() = Some(global.clone());
    Ok(Some(global))
}

impl DisplayManagerGlobal {
    fn update_callback_locked(&self) -> Result<(), DisplayQueryError> {
        // The original Global monitor is held by the caller. Release the extra Rust data lock
        // before Binder can re-enter this Global or release a callback's final reference.
        let change = {
            let state = self.state.lock().unwrap();
            let mask = state.listeners.iter().fold(0, |mask, listener| mask | listener.mask);
            (mask != state.registered_mask).then(||
                (state.callback.as_ref().expect("callback created before mask update").as_binder(), mask))
        };
        if let Some((callback, mask)) = change {
            // Original catch/rethrow is inside mLock at this invocation, not
            // deferred to one particular C client. Its cause/capture stay owned.
            self.manager.register_callback_with_event_mask(Some(callback), mask)
                .map_err(query_error)?;
            self.state.lock().unwrap().registered_mask = mask;
        }
        Ok(())
    }
    fn register_listener(self: &Arc<Self>, delegate: Arc<DisplayListenerDelegate>, mask: i64)
        -> Result<(), DisplayQueryError> {
        let global_lock = self.lock.enter();
        let identity = delegate.identity();
        let mut unused = Some(delegate);
        let (existing, created_callback) = {
            let mut state = self.state.lock().unwrap();
            if let Some(record) = state.listeners.iter_mut().find(|record| record.delegate.identity() == identity) {
                record.mask = mask;
                (Some(record.delegate.clone()), false)
            } else {
                state.listeners.push(ListenerRecord {
                    delegate: unused.take().expect("new listener keeps its delegate"), mask,
                });
                let created = state.callback.is_none();
                if created {
                    state.callback = Some(BnNativeDisplayManagerCallback::new_binder(
                        DisplayManagerCallback(Arc::downgrade(self)), BinderFeatures::default()));
                }
                (None, created)
            }
        };
        if let Some(delegate) = &existing {
            delegate.set_mask(mask);
        }
        // A new callback registers once in registerCallbackIfNeededLocked, then the outer
        // registerDisplayListener calls updateCallbackIfNeededLocked again in the same monitor.
        let result = (|| {
            if created_callback { self.update_callback_locked()?; }
            self.update_callback_locked()
        })();
        drop(global_lock);
        drop(existing);
        drop(unused); // duplicate springboard may release its last Arc only after both locks.
        result
    }
    fn unregister_listener(&self, identity: usize) -> Result<(), DisplayQueryError> {
        let global_lock = self.lock.enter();
        let removed = {
            let mut state = self.state.lock().unwrap();
            state.listeners.iter().position(|record| record.delegate.identity() == identity)
                .map(|index| state.listeners.remove(index))
        };
        let result = if let Some(record) = &removed {
            record.delegate.clear_events();
            self.update_callback_locked()
        } else { Ok(()) };
        drop(global_lock);
        drop(removed); // Do not destroy retained listener state inside either monitor.
        result
    }
    fn display_ids(self: &Arc<Self>, include_disabled: bool) -> binder::Result<Vec<i32>> {
        let _lock = self.lock.enter();
        // USE_CACHE=false: no DisplayIdCache read/write, even when called repeatedly.
        let ids = self.manager.get_display_ids(include_disabled)?;
        let mut state = self.state.lock().unwrap();
        if state.callback.is_none() {
            state.callback = Some(BnNativeDisplayManagerCallback::new_binder(
                DisplayManagerCallback(Arc::downgrade(self)), BinderFeatures::default()));
        }
        Ok(ids)
    }
    fn display_info(self: &Arc<Self>, display_id: i32) -> binder::Result<Option<DisplayInfo>> {
        let _lock = self.lock.enter();
        let bytes = self
            .cache
            .query(&display_id.to_le_bytes(), false, || {
                // Original PropertyInvalidatedCache.recompute catches here, while both the
                // Global monitor and cache call are still active, not at a later C-ABI consumer.
                let info = self.manager.get_display_info(display_id).map_err(|cause| {
                    if native_binder_death::is_remote_aidl_exception_status(&cause) {
                        native_binder_death::remote_exception::rethrow_from_system_server(cause)
                    } else { cause }
                })?;
                info.map(|info| {
                    let mut parcel = Parcel::new();
                    info.write_to_parcel(&mut parcel.borrowed())?;
                    parcel.marshal().map_err(Status::from)
                })
                .transpose()
            })
            .map_err(|e| match e {
                QueryError::Recompute(cause) => cause,
                QueryError::Protocol(status) => Status::from(status),
            })?;
        let bytes = match bytes {
            Some(bytes) => bytes,
            None => return Ok(None),
        };
        let parcel = Parcel::unmarshal(&bytes)?;
        let info = DisplayInfo::read_from_parcel(parcel.borrowed_ref())?;
        let mut state = self.state.lock().unwrap();
        if state.callback.is_none() {
            state.callback = Some(BnNativeDisplayManagerCallback::new_binder(
                DisplayManagerCallback(Arc::downgrade(self)),
                BinderFeatures::default(),
            ));
            // calculateEventsMaskLocked() == mRegisteredEventsMask == 0: no remote registration.
        }
        Ok(Some(info))
    }
}

/// Original Global lookup for callers that still publish a diagnostic string.
pub fn display_info_diagnostic(display_id: i32) -> Result<Option<DisplayInfo>, String> {
    let Some(global) = instance().map_err(|error| error.to_string())? else { return Ok(None) };
    global.display_info(display_id).map_err(|error| error.to_string())
}

// The original Display keeps the same cached Global Arc. This same-owner
// receiver only provides its typed query; it has no fields/cache authority.
struct RetainedGlobal(Arc<DisplayManagerGlobal>);
impl std::ops::Deref for RetainedGlobal {
    type Target = Arc<DisplayManagerGlobal>;
    fn deref(&self) -> &Self::Target { &self.0 }
}
type ResourceDisplay = crate::native_display::Display<RetainedGlobal>;

impl crate::native_display::GlobalQuery for RetainedGlobal {
    fn display_info(&self, id: i32) -> Result<Option<DisplayInfo>, native_handler_runtime::CallbackFailure> {
        DisplayManagerGlobal::display_info(&self.0, id)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }

    fn display_reference(display: Arc<ResourceDisplay>) -> native_display_client::Display {
        into_display_reference(display)
    }
}

fn display_owner(display: &native_display_client::Display) -> &ResourceDisplay {
    // The sealed Display has checked this owner's class before accepting the lease.
    unsafe { &*display.as_reference().as_ptr().cast::<ResourceDisplay>() }
}

fn retained_display(display: &native_display_client::Display) -> Arc<ResourceDisplay> {
    let pointer = display.as_reference().as_ptr().cast::<ResourceDisplay>();
    unsafe {
        Arc::increment_strong_count(pointer);
        Arc::from_raw(pointer)
    }
}

/// Original Display.getHdrSdrRatio on its same retained allocation and Global.
pub fn display_hdr_sdr_ratio(display: &native_display_client::Display)
    -> Result<f32, native_handler_runtime::CallbackFailure> { retained_display(display).hdr_sdr_ratio() }

/// Actual NaN availability field, refreshed under the original Display monitor.
pub fn display_is_hdr_sdr_ratio_available(display: &native_display_client::Display)
    -> Result<bool, native_handler_runtime::CallbackFailure> {
    retained_display(display).is_hdr_sdr_ratio_available()
}

/// Updates the caller's metrics from the retained Display and its original Resources.
#[cfg(native_framework_libcore)]
pub fn display_metrics(display: &native_display_client::Display,
    output: &mut native_display_metrics_value::DisplayMetrics)
    -> Result<(), crate::native_display::MetricsError<DisplayQueryError>> {
    use crate::native_display::MetricsError;
    let mut metrics = retained_display(display).metrics(|global, id| global.display_info(id))
        .map_err(|error| match error {
            MetricsError::Query(cause) => MetricsError::Query(match display_status_kind(&cause) {
                1 => DisplayQueryError::DeadSystem(cause),
                2 => DisplayQueryError::RemoteFromSystemServer(cause),
                _ => DisplayQueryError::Framework(cause),
            }),
            MetricsError::Resources(message) => MetricsError::Resources(message),
            MetricsError::UnsupportedAdjustments(message) => MetricsError::UnsupportedAdjustments(message),
        })?;
    metrics.font_scale_converter = output.font_scale_converter.take();
    *output = metrics;
    Ok(())
}

/// Original availability -> local list commit -> Global Executor registration.
/// A failure at the latter point leaves that exact local wrapper registered.
pub fn display_register_hdr_sdr_ratio_listener(display: &native_display_client::Display,
    executor: &crate::native_display_manager_client::DisplayListenerExecutor,
    listener: Option<Arc<dyn native_display_client::HdrSdrRatioListener>>)
    -> Result<(), native_handler_runtime::CallbackFailure> {
    let original = retained_display(display);
    if !original.is_hdr_sdr_ratio_available()? {
        return Err(native_throwable_sdk::illegal_state_message(Some(
            &"HDR/SDR ratio changed not available".to_utf16_vec())));
    }
    if let Some(wrapper) = original.add_hdr_sdr_ratio_listener(listener) {
        // Original combines FLAG_HDR_SDR_RATIO_CHANGED(16) with
        // Global.EVENT_DISPLAY_CHANGED(2), not FLAG_DISPLAY_CHANGED(4).
        let prepared = crate::native_display_manager_client::prepare_display_listener_executor(
            wrapper, executor, 18, Some(original.clone()))?;
        original.retained_global().register_listener(prepared, 18)
            .map_err(display_query_failure)?;
    }
    Ok(())
}

/// Original same nullable consumer identity; absence does not query availability.
pub fn display_unregister_hdr_sdr_ratio_listener(display: &native_display_client::Display,
    listener: Option<&Arc<dyn native_display_client::HdrSdrRatioListener>>)
    -> Result<(), native_handler_runtime::CallbackFailure> {
    let original = retained_display(display);
    if let Some(wrapper) = original.remove_hdr_sdr_ratio_listener(listener) {
        original.retained_global().unregister_listener(Arc::as_ptr(&wrapper) as *const () as usize)
            .map_err(display_query_failure)?;
    }
    Ok(())
}

/// The following same-platform getters borrow the original Display allocation,
/// not a DisplayInfo snapshot or a new Global. Every call refreshes under that
/// Display's own monitor, retaining its last info if the display is removed.
#[cfg(all(native_framework_libcore, target_os = "android"))]
pub(crate) fn display_mode(display: &native_display_client::Display)
    -> Result<Arc<crate::native_display_mode::Mode>, DisplayQueryError> {
    display_owner(display).with_current_info(
        |global, id| global.display_info(id).map_err(query_error), |_, info| info.mode().map_err(DisplayQueryError::Framework))
}

#[cfg(all(native_framework_libcore, target_os = "android"))]
pub(crate) fn display_supported_modes(display: &native_display_client::Display)
    -> Result<Vec<Arc<crate::native_display_mode::Mode>>, DisplayQueryError> {
    display_owner(display).with_current_info(
        |global, id| global.display_info(id).map_err(query_error), |_, info| Ok(info.supported_modes.clone()))
}

pub(crate) fn display_refresh_rate(display: &native_display_client::Display) -> Result<f32, DisplayQueryError> {
    display_owner(display).with_current_info(
        |global, id| global.display_info(id).map_err(query_error), |_, info| info.refresh_rate().map_err(DisplayQueryError::Framework))
}
/// # Safety
/// Same original Display handle retained by its API owner throughout this call.
// API: M:android.view.Display#getRefreshRate()
#[no_mangle]
pub unsafe extern "C" fn native_display_sdk_refresh_rate(display: &native_display_client::Display,output:*mut f32)->*mut c_void{
    display_refresh_rate(display).map(|value|output.write(value)).map_err(display_query_failure)
        .err().map_or(std::ptr::null_mut(),native_handler_runtime::CallbackFailure::into_owned_handle)
}
/// Original getRotation through the same Display's mature local-rotation path.
/// # Safety
/// Display is the same live retained issuer and output is writable through RETURN.
// API: M:android.view.Display#getRotation()
#[no_mangle]
pub unsafe extern "C" fn native_display_sdk_rotation(display: &native_display_client::Display,output:*mut i32)->*mut c_void{
    let original=display_owner(display);
    let result=original.rotation(|global,id|global.display_info(id)).map_err(|error|match error{
        crate::native_display::MetricsError::Query(status)=>native_binder_failure_sdk::status_to_callback_failure(status),
        crate::native_display::MetricsError::Resources(message)=>native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,message)),
        crate::native_display::MetricsError::UnsupportedAdjustments(message)=>native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported,message)),
    });
    match result{Ok(value)=>{output.write(value);std::ptr::null_mut()},Err(error)=>error.into_owned_handle()}
}
/// Original nullable getCutout at its actual refresh/read point.
/// # Safety
/// Display is retained; present/output are paired writable result slots. Output
/// is uninitialized and read only on success with present=true.
// API: M:android.view.Display#getCutout()
#[no_mangle]
pub unsafe extern "C" fn native_display_sdk_cutout(display: &native_display_client::Display,present:*mut bool,
    output:*mut native_display_info_sdk::CutoutReference)->*mut c_void{
    match display_owner(display).cutout() {
        Ok(cutout) => {
            present.write(cutout.is_some());
            if let Some(cutout) = cutout {
                output.write(crate::native_display_info::cutout_reference(cutout));
            }
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}

#[cfg(all(native_framework_libcore, target_os = "android"))]
pub(crate) fn display_preferred_wide_color_space(display: &native_display_client::Display)
    -> Result<Option<NamedColorSpace>, DisplayQueryError> {
    display_owner(display).with_current_info(
        |global, id| global.display_info(id).map_err(query_error), |global, info|
            Ok(info.is_wide_color_gamut().then_some(global._wide_color_space)))
}

#[cfg(all(native_framework_libcore, target_os = "android"))]
pub(crate) fn display_overlay_support(display: &native_display_client::Display)
    -> Result<Option<Arc<OverlayProperties>>, DisplayQueryError> {
    display_owner(display).with_current_info(
        |global, id| global.display_info(id).map_err(query_error), |global, info|
            Ok(if info.kind != 5 { global._overlay_properties.clone() } else { None }))
}

#[cfg(all(native_framework_libcore, target_os = "android"))]
pub(crate) fn display_app_vsync_offset_nanos(display: &native_display_client::Display) -> Result<i64, DisplayQueryError> {
    display_owner(display).with_current_info(
        |global, id| global.display_info(id).map_err(query_error), |_, info| Ok(info.app_vsync_offset))
}

#[cfg(all(native_framework_libcore, target_os = "android"))]
pub(crate) fn display_presentation_deadline_nanos(display: &native_display_client::Display) -> Result<i64, DisplayQueryError> {
    display_owner(display).with_current_info(
        |global, id| global.display_info(id).map_err(query_error), |_, info| Ok(info.presentation_deadline))
}

/// Same-platform access to the Display instance allocated by this original producer.
/// The SDK reference retains that exact ResourceDisplay and its Resources parent
/// through every Global callback; no updated DisplayInfo or DMS cache substitutes
/// for the Display constructor's mFlags/mOwnerUid.
pub fn display_has_access(display: &native_display_client::Display, uid: i32)
    -> Result<bool, native_display_client::AccessError> {
    let original = display_owner(display);
    original.has_access(uid)
}

/// Display.getRealMetrics on the exact Display object retained in AttachInfo.
/// The existing original Resources callback has a String-only legacy failure
/// boundary; its sole current producer reads the same locked configuration and
/// returns success. It is not upgraded here into a guessed Android exception.
pub fn display_real_metrics(display: &native_display_client::Display,
    output: &mut native_display_metrics_value::DisplayMetrics)
    -> Result<(), native_handler_runtime::CallbackFailure> {
    let original = display_owner(display);
    original.real_metrics(|global, id| global.display_info(id), output).map_err(|error| match error {
        crate::native_display::MetricsError::Query(status) => native_binder_failure_sdk::status_to_callback_failure(status),
        crate::native_display::MetricsError::Resources(message) => native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, message)),
        crate::native_display::MetricsError::UnsupportedAdjustments(message) => native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported, message)),
    })
}

/// Original Display.getRealSize on this same Resources-backed Display. The
/// width/height assignments and later rotation/configuration failure stay in
/// the Display owner, not a copied DisplayInfo or a new DMS lookup policy.
pub fn display_real_size(display: &native_display_client::Display, output: &mut (i32, i32))
    -> Result<(), native_handler_runtime::CallbackFailure> {
    let original = display_owner(display);
    original_display_real_size(original, output)
}

fn original_display_real_size(original: &ResourceDisplay, output: &mut (i32, i32))
    -> Result<(), native_handler_runtime::CallbackFailure> {
    original.real_size(|global, id| global.display_info(id), output).map_err(|error| match error {
        crate::native_display::MetricsError::Query(status) => native_binder_failure_sdk::status_to_callback_failure(status),
        crate::native_display::MetricsError::Resources(message) => native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, message)),
        crate::native_display::MetricsError::UnsupportedAdjustments(message) => native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported, message)),
    })
}

/// # Safety
/// Actual live Display issuer. Point carries the caller's original x/y fields.
// API: M:android.view.Display#getRealSize(android.graphics.Point)
#[no_mangle]
pub unsafe extern "C" fn native_display_sdk_get_real_size(display: &native_display_client::Display,
    point: *mut [i32; 2]) -> *mut c_void {
    let [x, y] = *point;
    let mut coordinates = (x, y);
    let result = original_display_real_size(display_owner(display), &mut coordinates);
    point.write([coordinates.0, coordinates.1]);
    result.err().map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}

/// Display.getState on the same retained Display, with the original query
/// exception rather than the SDK's diagnostic-string projection.
pub fn display_state(display: &native_display_client::Display)
    -> Result<i32, native_handler_runtime::CallbackFailure> {
    let original = display_owner(display);
    original.state(|global, id| global.display_info(id))
        .map_err(native_binder_failure_sdk::status_to_callback_failure)
}

/// Same original Display.getCommittedState for Framework Engine's visibility
/// calculation, preserving the owner's refresh, validity and monitor order.
pub fn display_committed_state(display: &native_display_client::Display)
    -> Result<i32, native_handler_runtime::CallbackFailure> {
    let original = display_owner(display);
    original.committed_state(|global, id| global.display_info(id))
        .map_err(native_binder_failure_sdk::status_to_callback_failure)
}

/// Original getDisplayAdjustments().getCompatibilityInfo; no extra DMS refresh.
pub fn display_compatibility_info(display: &native_display_client::Display)
    -> Result<crate::native_default_compatibility_info_client::CompatibilityInfo, native_handler_runtime::CallbackFailure> {
    let original = display_owner(display);
    original.compatibility_info().map_err(|message| native_handler_runtime::CallbackFailure::new(
        std::io::Error::new(std::io::ErrorKind::Other, message)))
}

/// ContextImpl's original Display.getDisplayAdjustments, on the producer-issued
/// retained ResourceDisplay. No SDK layout or copied configuration cache.
pub fn display_adjustments(display: &native_display_client::Display)
    -> std::sync::Arc<crate::native_display_adjustments::DisplayAdjustments> {
    let original = display_owner(display);
    original.display_adjustments()
}

/// Same original Display.getInstallOrientation, not a physical-display query.
pub fn display_install_orientation(display: &native_display_client::Display)
    -> Result<i32, native_handler_runtime::CallbackFailure> {
    let original = display_owner(display);
    original.install_orientation(|global, id| global.display_info(id))
        .map_err(native_binder_failure_sdk::status_to_callback_failure)
}

/// Same Display.getRotation, including its live activity Resources override.
pub fn display_rotation(display: &native_display_client::Display)
    -> Result<i32, native_handler_runtime::CallbackFailure> {
    let original = display_owner(display);
    original.rotation(|global, id| global.display_info(id)).map_err(|error| match error {
        crate::native_display::MetricsError::Query(status) => native_binder_failure_sdk::status_to_callback_failure(status),
        crate::native_display::MetricsError::Resources(message) => native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, message)),
        crate::native_display::MetricsError::UnsupportedAdjustments(message) => native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported, message)),
    })
}

/// Same-platform original getCompatibleDisplay. Instance/query failures retain
/// the owned exception; Resources remains the same retained constructor parent.
pub fn get_compatible_display(display_id: i32, resources: Option<DisplayResources>)
    -> Result<Option<native_display_client::Display>, native_handler_runtime::CallbackFailure> {
    let Some(global) = global_instance()? else { return Ok(None); };
    let Some(info) = global.0.display_info(display_id)
        .map_err(native_binder_failure_sdk::status_to_callback_failure)? else { return Ok(None); };
    let value = ResourceDisplay::new(RetainedGlobal(global.0), display_id, info, resources)
        .map_err(|detail| native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, detail)))?;
    Ok(Some(into_display_reference(Arc::new(value))))
}

fn into_display_reference(display: Arc<ResourceDisplay>) -> native_display_client::Display {
    let object = unsafe { native_application_abi::Reference::from_class_parts(
        Arc::into_raw(display).cast(), retain_display, release_display, native_application_abi::ReferenceClass::DISPLAY,
    ) };
    let reference = unsafe { native_application_abi::SharedReference::from_owned(object) };
    native_display_client::Display::from_owner(reference)
        .expect("DisplayManagerGlobal issued a Display reference")
}

#[cfg(native_framework_libcore)]
fn compatible_display_value(display_id: i32, resources: Option<DisplayResources>)
    -> Result<Option<ResourceDisplay>, String> {
    let Some(global) = instance().map_err(|cause| cause.to_string())? else { return Ok(None); };
    let Some(info) = global.display_info(display_id).map_err(|cause| cause.to_string())?
        else { return Ok(None); };
    ResourceDisplay::new(RetainedGlobal(global), display_id, info, resources).map(Some)
}

#[cfg(native_framework_libcore)]
pub(crate) fn get_compatible_display_diagnostic(display_id: i32,
    resources: Option<DisplayResources>)
    -> Result<Option<native_display_client::Display>, String> {
    Ok(compatible_display_value(display_id, resources)?.map(Arc::new).map(into_display_reference))
}

// API: M:android.view.View#getDisplay()
unsafe extern "C" fn retain_display(display: *const c_void) {
    unsafe { Arc::increment_strong_count(display.cast::<ResourceDisplay>()) };
}

// API: M:android.view.View#getDisplay()
unsafe extern "C" fn release_display(display: *const c_void) {
    drop(unsafe { Arc::from_raw(display.cast::<ResourceDisplay>()) });
}

/// # Safety
/// Display is a live reference returned by this original Global image.
#[no_mangle]
pub unsafe extern "C" fn native_display_get_id(display: &native_display_client::Display) -> i32 {
    display_owner(display).id()
}

/// Original getType reads the same Display object's constructor-captured type.
/// # Safety
/// Display is a live reference returned by this original Global image.
#[no_mangle]
pub unsafe extern "C" fn native_display_get_type(display: &native_display_client::Display) -> i32 {
    display_owner(display).kind()
}

/// Original getFlags reads the same Display object's constructor-captured flags.
/// # Safety
/// Display is a live reference returned by this original Global image.
#[no_mangle]
pub unsafe extern "C" fn native_display_get_flags(display: &native_display_client::Display) -> i32 {
    display_owner(display).flags()
}

/// Original getUniqueId is a retained mDisplayInfo read, with no Global query.
/// # Safety
/// The Display and synchronous callback remain live; returned UTF-8 bytes are borrowed.
#[no_mangle]
pub unsafe extern "C" fn native_display_get_unique_id(display: &native_display_client::Display,
    context: *mut c_void, complete: unsafe extern "C" fn(*mut c_void, *const u8, usize)) {
    let value = display_owner(display).unique_id();
    complete(context, value.as_ref().map_or(std::ptr::null(), |value| value.as_ptr()),
        value.as_ref().map_or(0, String::len));
}

/// Refreshes this Display and copies its last retained info, including when it is invalid.
pub fn get_display_info(display: &native_display_client::Display, out: &mut DisplayInfo)
    -> Result<bool, DisplayQueryError> {
    let original = display_owner(display);
    let (valid, info) = original.info(|global, id| global.display_info(id)).map_err(|cause| {
        match display_status_kind(&cause) {
            1 => DisplayQueryError::DeadSystem(cause),
            2 => DisplayQueryError::RemoteFromSystemServer(cause),
            _ => DisplayQueryError::Framework(cause),
        }
    })?;
    *out = info;
    Ok(valid)
}

/// Original Display.getDisplayInfo copies its last retained info even when invalid.
/// A query failure leaves the actual caller-allocated object unchanged.
/// # Safety
/// Handles are live allocating-owner objects; valid is writable.
// API: M:android.view.Display#getDisplayInfo(android.view.DisplayInfo)
#[no_mangle]
pub unsafe extern "C" fn native_display_sdk_get_display_info(display: &native_display_client::Display,
    out_info: *const native_application_abi::Reference, valid: *mut bool) -> *mut c_void {
    let result: Result<(), native_handler_runtime::CallbackFailure> = (|| {
        display_owner(display).info_with(
            |global, id| global.display_info(id).map_err(|cause| display_query_failure(query_error(cause))),
            |is_valid, info| {
                let out_info = out_info.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let object = crate::native_display_info::DisplayInfoObject::from_borrowed_reference(out_info)?;
                object.copy_from(info);
                valid.write(is_valid);
                Ok(())
            })
    })();
    match result { Ok(()) => std::ptr::null_mut(), Err(original) => original.into_owned_handle() }
}

/// Same Display.getRoundedCorner's immediate Radius consumer without a second display snapshot.
/// # Safety
/// display is its live Frame issuer; both outputs are aligned writable storage.
// API: M:android.view.Display#getRoundedCorner(int), M:android.view.RoundedCorner#getRadius()
#[no_mangle]
pub unsafe extern "C" fn native_display_sdk_rounded_corner_radius(display: &native_display_client::Display,
    position: i32, present: *mut bool, output: *mut i32) -> *mut c_void {
    match display_owner(display).rounded_corner_radius(
        |global, id| global.display_info(id).map_err(|cause| display_query_failure(query_error(cause))), position) {
        Ok(value) => {
            present.write(value.is_some());
            if let Some(value) = value { output.write(value); }
            std::ptr::null_mut()
        },
        Err(original) => original.into_owned_handle(),
    }
}

/// Original Display wide-gamut query; named objects remain owned by the shared palette.
/// # Safety
/// Display is live; callback/context and borrowed array/status/error remain synchronous.
/// The callback may retain named object pointers (process lifetime), but not the array.
#[no_mangle]
pub unsafe extern "C" fn native_display_get_supported_wide_color_gamut(
    display: &native_display_client::Display, context: *mut c_void,
    complete: unsafe extern "C" fn(*mut c_void, *const *const c_void, usize,
        native_context_abi::StatusRef, u8, *const native_color_space_client::ErrorWire),
) {
    use native_context_abi::StatusRef;
    enum Failure { Query(Status), Color(native_color_space_client::Error) }
    let result = display_owner(display).supported_wide_color_gamut(
        |global, id| global.display_info(id).map_err(Failure::Query),
        |id| NamedColorSpace::from_ordinal(id).map_err(Failure::Color));
    match result {
        Ok(spaces) => {
            let pointers: Vec<_> = spaces.iter().map(NamedColorSpace::as_raw).collect();
            complete(context, pointers.as_ptr(), pointers.len(), StatusRef::OK, 0,
                std::ptr::null());
        }
        Err(Failure::Query(cause)) => complete(context, std::ptr::null(), 0,
            StatusRef::borrow(&cause), display_status_kind(&cause), std::ptr::null()),
        Err(Failure::Color(cause)) => complete(context, std::ptr::null(), 0,
            StatusRef::OK, 3, &cause.borrow_wire()),
    }
}

fn display_status_kind(cause: &Status) -> u8 {
    if native_binder_death::is_remote_aidl_exception_status(cause) {
        if cause.is_dead_object() { 1 } else { 2 }
    } else { 0 }
}

/// Display.getState on the original object and its retained Global. Errors borrow their full
/// status synchronously; no Rust object layout or formatted-error fallback crosses the ABI.
/// # Safety
/// Display is a live shared-owner reference. Callback/context must remain live synchronously,
/// copy any borrowed status data, and may not unwind.
#[no_mangle]
pub unsafe extern "C" fn native_display_get_state(display: &native_display_client::Display, context: *mut c_void,
    complete: unsafe extern "C" fn(*mut c_void, i32, native_context_abi::StatusRef, u8)) {
    display_query_result(display_owner(display).state(|global, id| global.display_info(id)),
        context, complete);
}

/// Display.isValid, including fresh lookup of a previously removed display.
/// # Safety
/// Same synchronous reference/status lifetime contract as native_display_get_state.
#[no_mangle]
pub unsafe extern "C" fn native_display_is_valid(display: &native_display_client::Display, context: *mut c_void,
    complete: unsafe extern "C" fn(*mut c_void, i32, native_context_abi::StatusRef, u8)) {
    display_query_result(display_owner(display).is_valid(|global, id| global.display_info(id))
        .map(i32::from), context, complete);
}

unsafe fn display_query_result(result: binder::Result<i32>, context: *mut c_void,
    complete: unsafe extern "C" fn(*mut c_void, i32, native_context_abi::StatusRef, u8)) {
    use native_context_abi::StatusRef;
    match result {
        Ok(state) => complete(context, state, StatusRef::OK, 0),
        Err(cause) => {
            let kind = display_status_kind(&cause);
            complete(context, 0, StatusRef::borrow(&cause), kind);
        }
    }
}
