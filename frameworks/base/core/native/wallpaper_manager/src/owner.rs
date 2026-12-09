// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Globals listener registration, dispatch, and process-static lifetime.

#[allow(unused_imports)] // Some consumers are feature/test gated.
#[cfg(native_framework_libcore)]
use crate::native_system_properties;
use native_utf16::EncodeUtf16 as _;
use binder::unstable_api::{new_spibinder, AIBinder};
use binder::{ExceptionCode, Interface, SpIBinder, Status};
use native_context_abi::StatusRef;
use native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor, Looper};
use native_throwable_print_abi::{BorrowedException, LocalExceptionReadout};
use parking_lot::ReentrantMutex;
use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::{Arc, Mutex, Weak};

use crate::native_wallpaper_manager::abi::ColorListenerReference;
use crate::native_wallpaper_manager::callback::{new_callback_binder, WallpaperCallback};
use crate::native_wallpaper_manager::wire::{self, WallpaperColors};

#[path = "bitmap_loading.rs"]
mod bitmap_loading;
pub use bitmap_loading::{BitmapContext, peek_bitmap, peek_dimensions, forget_loaded_wallpaper, clear_wallpaper};

extern "C" {
    fn AIBinder_incStrong(binder: *mut AIBinder);
    fn AIBinder_decStrong(binder: *mut AIBinder);
}

const TAG: &str = "WallpaperManager";

fn log_caught_remote(message: &str, error: Status) -> binder::Result<()> {
    let Some(original) = error.local_exception() else { return Err(error); };
    let Some(readout) = (unsafe {
        original.readout().cast::<LocalExceptionReadout>().as_ref()
    }) else { return Err(error); };
    if readout.print_stack.is_none() {
        return Err(error);
    }
    let cause = BorrowedException {
        context: original.object(),
        operations: *readout,
    };
    unsafe {
        crate::native_log_output::write_exception_utf16(
            crate::native_log_output::MAIN,
            5,
            &TAG.to_utf16_vec(),
            &message.to_utf16_vec(),
            cause,
        )
    }
    .map(|_| ())
    .map_err(|failure| {
        native_binder_death::failure::callback_failure_to_status(CallbackFailure::new(
            crate::native_log_wtf::LogPrintFailure::from(failure),
        ))
    })
}

// The listener identity and Activity root are separate: the owner holds the root only
// while the original registration or queued snapshot exists, never in an inward APP edge.
struct ForeignListener {
    reference: ColorListenerReference,
    // Remains alive during the actual foreign release, including after queue retirement.
    activity: Option<native_application_abi::SharedReference>,
}
impl Drop for ForeignListener {
    fn drop(&mut self) {
        unsafe { (self.reference.release)(self.reference.data) }
    }
}
struct Listener {
    // Opaque identity only. Reading/copying it never dereferences a local APP object.
    identity: ColorListenerReference,
    ownership: Arc<ForeignListener>,
    handler:Option<Handler>,
}

impl Listener {
    fn retain(mut reference: ColorListenerReference,handler:Option<Handler>) -> Self {
        // This pointer is borrowed for the API call, not stored for a future callback.
        // Retain before publishing the registration and before the caller can release it.
        // The SDK borrows the complete resident component/code lease for
        // this registration. Only the Handler invokes the retained listener.
        let activity = unsafe { reference.activity_lifetime.as_ref() }.map(|source| unsafe {
            native_application_abi::SharedReference::from_owned(source.clone())
        });
        reference.activity_lifetime = std::ptr::null();
        unsafe { (reference.retain)(reference.data) };
        Self { identity: reference, ownership: Arc::new(ForeignListener { reference, activity }),handler }
    }

    fn retained_snapshot(&self) -> Self {
        Self { identity: self.identity, ownership: self.ownership.clone(),handler:self.handler.clone() }
    }

    fn same_callback(&self, other: &Self) -> bool {
        self.identity.data == other.identity.data
    }

    /// # Safety
    /// The original Globals Runnable executes on its original main Handler. Shared
    /// listeners keep the same direct call; local listeners are borrowed only here.
    unsafe fn invoke(&self, colors: Option<i32>, which: i32, user: i32)
        -> Result<(), CallbackFailure> {
        let value = self.ownership.as_ref();
        let error = (value.reference.on_colors_changed)(value.reference.data,
            colors.is_some(), colors.unwrap_or(0), which, user,
            value.activity.as_ref().map_or(std::ptr::null(), |activity| activity.as_reference()));
        if error.is_null() { return Ok(()); }
        let error = CallbackFailure::from_owned_handle(error);
        Err(error)
    }
}

#[derive(Default)]
struct State {
    registered: bool,
    // Each original Pair retains its nullable supplied Handler; only null uses mMainLooper.
    listeners: Vec<Listener>,
    cached_wallpaper: Option<bitmap_loading::CachedWallpaper>,
}

struct Globals {
    service: SpIBinder,
    callback: SpIBinder,
    main_handler: Handler,
    // Java synchronizes registration, removal, and callback posting on the same Globals.
    // RefCell borrows end before Binder calls so same-thread monitor reentry stays possible.
    state: ReentrantMutex<RefCell<State>>,
    // Representation guard only. The original initial getDefaultWallpaper read
    // is outside synchronized(Globals); do not add that monitor to its snapshot.
    default_wallpaper: Mutex<Option<Arc<crate::native_bitmap::Bitmap>>>,
}

struct Callback(Weak<Globals>);
impl Interface for Callback {}
impl WallpaperCallback for Callback {
    fn on_wallpaper_changed(&self) -> binder::Result<()> {
        if let Some(globals) = self.0.upgrade() { globals.forget_bitmaps(); }
        Ok(())
    }

    fn on_colors_changed(
        &self,
        colors: Option<WallpaperColors>,
        which: i32,
        user: i32,
    ) -> binder::Result<()> {
        if let Some(globals) = self.0.upgrade() {
            globals.on_colors_changed(colors, which, user)
                .map_err(native_binder_death::failure::callback_failure_to_status)?;
        }
        Ok(())
    }
}

impl Globals {
    fn new(service: SpIBinder) -> binder::Result<Arc<Self>> {
        let handler = Looper::main_handler().ok_or_else(|| {
            Status::new_exception_str(
                ExceptionCode::NULL_POINTER,
                Some("main looper must not be null"),
            )
        })?;
        Ok(Arc::new_cyclic(|weak| Self {
            service,
            callback: new_callback_binder(Callback(weak.clone())),
            main_handler: handler,
            state: ReentrantMutex::new(RefCell::new(State::default())),
            default_wallpaper: Mutex::new(None),
        }))
    }

    fn get_colors(&self, which: i32, user: i32, display: i32) -> binder::Result<Option<i32>> {
        if which != 1 && which != 2 {
            return Err(native_binder_death::failure::callback_failure_to_status(
                native_throwable_sdk::illegal_argument_message(Some(
                    &"Must specify exactly one kind of wallpaper".to_utf16_vec(),
                )),
            ));
        }
        match wire::get_wallpaper_colors(&self.service, which, user, display) {
            Ok(colors) => Ok(colors.map(|colors| colors.hints())),
            Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => {
                // Globals.getWallpaperColors catches only RemoteException and returns null.
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    fn add(
        &self,
        reference: ColorListenerReference,
        user: i32,
        display: i32,
        handler:Option<Handler>,
    ) -> binder::Result<()> {
        let guard = self.state.lock();
        if !guard.borrow().registered {
            match wire::register_colors_callback(&self.service, &self.callback, user, display) {
                Ok(()) => guard.borrow_mut().registered = true,
                Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => {
                    // The failed registration leaves the flag false but still adds the listener.
                    log_caught_remote("Can't register for color updates", error)?;
                }
                Err(error) => return Err(error),
            }
        }
        let listener = Listener::retain(reference,handler);
        guard.borrow_mut().listeners.push(listener);
        Ok(())
    }

    fn remove(
        &self,
        reference: ColorListenerReference,
        user: i32,
        display: i32,
    ) -> binder::Result<()> {
        let guard = self.state.lock();
        // Release removed listener objects after ending the RefCell borrow. Their Rust
        // destructors may reenter this Java-reentrant monitor, like a local callback path.
        let previous = std::mem::take(&mut guard.borrow_mut().listeners);
        let (kept, removed): (Vec<_>, Vec<_>) = previous
            .into_iter()
            .partition(|entry| entry.identity.data != reference.data);
        guard.borrow_mut().listeners = kept;
        drop(removed);
        if guard.borrow().listeners.is_empty() && guard.borrow().registered {
            guard.borrow_mut().registered = false;
            match wire::unregister_colors_callback(&self.service, &self.callback, user, display) {
                Ok(()) => {}
                Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => {
                    log_caught_remote("Can't unregister color updates", error)?;
                }
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    fn on_colors_changed(self: &Arc<Self>, colors: Option<WallpaperColors>, which: i32, user: i32)
        -> Result<(), CallbackFailure> {
        let guard = self.state.lock();
        let listeners: Vec<_> = guard
            .borrow()
            .listeners
            .iter()
            .map(Listener::retained_snapshot)
            .collect();
        let colors = Arc::new(colors);
        let listeners=Arc::new(listeners);
        // Keep the same monitor during every post. The Runnable rechecks under this monitor
        // after removal, and captures its original nullable colors rather than hints zero.
        for entry in listeners.iter() {
            let entry=entry.retained_snapshot();
            let globals = Arc::clone(self);
            let colors = Arc::clone(&colors);
            let handler = HandlerExecutor::new(entry.handler.as_ref().unwrap_or(&self.main_handler));
            let posted = handler.execute_fallible(move || {
                let guard = globals.state.lock();
                let still_exists = guard
                    .borrow()
                    .listeners
                    .iter()
                    .any(|current| current.same_callback(&entry));
                drop(guard);
                if !still_exists {
                    return Ok(());
                }
                unsafe { entry.invoke(colors.as_ref().as_ref().map(|value| value.hints()),
                    which, user) }
            });
            match posted {
                // Only the original Handler.post(false) is ignored. Earlier
                // messages stay queued if a later post throws; no rollback.
                Ok(()) | Err(native_handler_runtime::HandlerError::QueueClosed) => {},
                Err(native_handler_runtime::HandlerError::CallbackFailed(original)) => return Err(original),
                Err(error) => return Err(CallbackFailure::new(error)),
            }
        }
        Ok(())
    }
}

static GLOBALS: Mutex<Option<Arc<Globals>>> = Mutex::new(None);
// Original nullable class-static Boolean. Relaxed atomics provide Rust memory
// safety, not a new Java synchronized block, single-flight lookup or readiness.
static LOCKSCREEN_LIVE_ENABLED: std::sync::atomic::AtomicI8 = std::sync::atomic::AtomicI8::new(-1);

fn rethrow_remote(error: Status) -> Status {
    if native_binder_death::is_remote_aidl_exception_status(&error) {
        native_binder_death::remote_exception::rethrow_from_system_server(error)
    } else { error }
}

fn lockscreen_live_enabled() -> binder::Result<bool> {
    use std::sync::atomic::Ordering;
    let globals = GLOBALS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    if globals.is_none() {
        // Original helper overwrites the cached Boolean EVERY time sGlobals is
        // null, even if an earlier no-service call already populated it.
        let value = native_system_properties::get_boolean(
            "persist.wm.debug.lockscreen_live_wallpaper", false)
            .map_err(|error| native_binder_failure_sdk::callback_failure_to_status(
                CallbackFailure::new(error)))?;
        LOCKSCREEN_LIVE_ENABLED.store(i8::from(value), Ordering::Relaxed);
    }
    let cached = LOCKSCREEN_LIVE_ENABLED.load(Ordering::Relaxed);
    if cached >= 0 { return Ok(cached != 0); }
    let globals = globals.ok_or_else(|| native_binder_failure_sdk::callback_failure_to_status(
        native_throwable_sdk::null_pointer_failure()))?;
    let value = wire::is_lockscreen_live_wallpaper_enabled(&globals.service).map_err(rethrow_remote)?;
    LOCKSCREEN_LIVE_ENABLED.store(i8::from(value), Ordering::Relaxed);
    Ok(value)
}

/// Original inherited isLockscreenLiveWallpaperEnabled, including the
/// service-null property branch and nullable static cache.
/// # Safety
/// Completion synchronously reads the borrowed status and returned boolean.
// API: M:android.app.WallpaperManager#isLockscreenLiveWallpaperEnabled()
#[no_mangle]
pub unsafe extern "C" fn native_wallpaper_manager_lockscreen_live_enabled(output: *mut c_void,
    complete: unsafe extern "C" fn(*mut c_void, bool, StatusRef)) {
    let (value, status) = match lockscreen_live_enabled() {
        Ok(value) => (value, Status::ok()), Err(original) => (false, original),
    };
    complete(output, value, StatusRef::borrow(&status));
}

/// Actual getWallpaperInfo(which,user) query. The nullable object is projected
/// only to the selected String.valueOf consumer; nonnull unsupported objects
/// fail explicitly rather than supplying synthetic WallpaperInfo contents.
/// # Safety
/// Completion borrows the UTF-16 and exact Status only during this call.
// API: M:android.app.WallpaperManager#getWallpaperInfo()
#[no_mangle]
pub unsafe extern "C" fn native_wallpaper_manager_info_text(which: i32, user: i32,
    output: *mut c_void,
    complete: unsafe extern "C" fn(*mut c_void, bool, *const u16, usize, StatusRef)) {
    let result = if which != 1 && which != 2 {
        Err(native_binder_failure_sdk::callback_failure_to_status(
            native_throwable_sdk::illegal_argument_message(Some(
                &"Must specify exactly one kind of wallpaper".to_utf16_vec()))))
    } else {
        globals().and_then(|globals| wire::wallpaper_info_text(&globals.service, which, user))
            .map_err(rethrow_remote)
    };
    match result {
        Ok(value) => complete(output, value.is_some(),
            value.as_ref().map_or(std::ptr::null(), |value| value.as_ptr()),
            value.as_ref().map_or(0, Vec::len), StatusRef::OK),
        Err(original) => complete(output, false, std::ptr::null(), 0, StatusRef::borrow(&original)),
    }
}

fn globals() -> binder::Result<Arc<Globals>> {
    let globals = GLOBALS
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    // A normal manager with a null service leaves sGlobals null in AOSP. Its actual
    // dereference throws here; retain that Throwable, not only a Status diagnostic.
    globals.ok_or_else(|| native_binder_death::failure::callback_failure_to_status(
        native_throwable_sdk::null_pointer_failure(),
    ))
}

/// Original sGlobals/service read precedes the real Context display getter.
/// Globals stores only a non-null service: when initGlobals saw null it left
/// sGlobals null, whose actual dereference is retained by globals() above.
pub fn desired_minimum_width(display: impl FnOnce() -> Result<i32, CallbackFailure>)
    -> Result<i32, CallbackFailure> {
    let globals = globals().map_err(native_binder_failure_sdk::status_to_callback_failure)?;
    wire::width_hint(&globals.service, display()?).map_err(rethrow_remote)
        .map_err(native_binder_failure_sdk::status_to_callback_failure)
}
/// Same original service/display order for getDesiredMinimumHeight.
pub fn desired_minimum_height(display: impl FnOnce() -> Result<i32, CallbackFailure>)
    -> Result<i32, CallbackFailure> {
    let globals = globals().map_err(native_binder_failure_sdk::status_to_callback_failure)?;
    wire::height_hint(&globals.service, display()?).map_err(rethrow_remote)
        .map_err(native_binder_failure_sdk::status_to_callback_failure)
}
/// Original suggestion scaling and service/package/display argument order.
/// Context virtual reads stay at the real receiver, outside shared storage locks.
pub fn suggest_desired_dimensions(mut width: i32, mut height: i32,
    package: impl FnOnce() -> Result<String, CallbackFailure>,
    display: impl FnOnce() -> Result<i32, CallbackFailure>) -> Result<(), CallbackFailure> {
    let maximum = match native_system_properties::get_int("sys.max_texture_size", 0)
        .map_err(CallbackFailure::new) {
        Ok(value) => value,
        Err(original) if native_throwable_sdk::is_exception(&original) => 0,
        Err(original) => return Err(original),
    };
    if maximum > 0 && (width > maximum || height > maximum) {
        let aspect = height as f32 / width as f32;
        if width > height { width = maximum; height = (f64::from(width as f32 * aspect) + 0.5) as i32; }
        else { height = maximum; width = (f64::from(height as f32 / aspect) + 0.5) as i32; }
    }
    let globals = globals().map_err(native_binder_failure_sdk::status_to_callback_failure)?;
    let package = package()?;
    let display = display()?;
    wire::set_dimension_hints(&globals.service, width, height, Some(&package), display)
        .map_err(rethrow_remote).map_err(native_binder_failure_sdk::status_to_callback_failure)
}

fn complete_status(
    result: binder::Result<()>,
    output: *mut c_void,
    complete: unsafe extern "C" fn(*mut c_void, StatusRef),
) {
    let status = result.err().unwrap_or_else(Status::ok);
    unsafe { complete(output, StatusRef::borrow(&status)) };
}

/// Initialize `sGlobals` once, only after Context found a nonnull wallpaper service.
/// # Safety
/// `service` is a live borrowed AIBinder; `complete` synchronously consumes its StatusRef.
#[no_mangle]
pub unsafe extern "C" fn native_wallpaper_manager_init_globals(
    service: *mut AIBinder,
    output: *mut c_void,
    complete: unsafe extern "C" fn(*mut c_void, StatusRef),
) {
    let result = (|| {
        // WallpaperManager's original class-static property snapshot precedes
        // its constructor/initGlobals, including the real service-null branch.
        crate::native_wallpaper_manager::default_image::initialize().map_err(
            native_binder_death::failure::callback_failure_to_status)?;
        let mut slot = GLOBALS.lock().unwrap_or_else(|error| error.into_inner());
        if slot.is_some() {
            return Ok(());
        }
        if service.is_null() {
            return Ok(());
        }
        AIBinder_incStrong(service);
        let binder = match new_spibinder(service) {
            Some(value) => value,
            None => {
                AIBinder_decStrong(service);
                return Err(Status::new_exception_str(
                    ExceptionCode::NULL_POINTER,
                    Some("wallpaper service Binder is null"),
                ));
            }
        };
        *slot = Some(Globals::new(binder)?);
        Ok(())
    })();
    complete_status(result, output, complete);
}

/// Read the nullable WallpaperColors and emit only its observed hints to FallbackHome.
/// # Safety
/// `complete` synchronously consumes its borrowed status and scalar value.
#[no_mangle]
pub unsafe extern "C" fn native_wallpaper_manager_get_colors(
    which: i32,
    user: i32,
    display: i32,
    output: *mut c_void,
    complete: unsafe extern "C" fn(*mut c_void, bool, i32, StatusRef),
) {
    let result = globals().and_then(|globals| globals.get_colors(which, user, display));
    let (present, hints, status) = match result {
        Ok(Some(hints)) => (true, hints, Status::ok()),
        Ok(None) => (false, 0, Status::ok()),
        Err(error) => (false, 0, error),
    };
    complete(output, present, hints, StatusRef::borrow(&status));
}

/// Register the same listener object on the one process callback Binder.
/// # Safety
/// `reference.data` and its operations are live for this call; retain owns later callbacks.
#[no_mangle]
pub unsafe extern "C" fn native_wallpaper_manager_add_color_listener(
    reference: ColorListenerReference,
    user: i32,
    display: i32,
    handler:*const c_void,
    output: *mut c_void,
    complete: unsafe extern "C" fn(*mut c_void, StatusRef),
) {
    let handler=(!handler.is_null()).then(||Handler::from_owned_native_handle(handler));
    complete_status(
        globals().and_then(|globals| globals.add(reference, user, display,handler)),
        output,
        complete,
    );
}

/// Remove every pair carrying this original listener identity before remote unregister.
/// # Safety
/// `reference.data` is the same live listener pointer previously passed to add.
#[no_mangle]
pub unsafe extern "C" fn native_wallpaper_manager_remove_color_listener(
    reference: ColorListenerReference,
    user: i32,
    display: i32,
    output: *mut c_void,
    complete: unsafe extern "C" fn(*mut c_void, StatusRef),
) {
    complete_status(
        globals().and_then(|globals| globals.remove(reference, user, display)),
        output,
        complete,
    );
}
