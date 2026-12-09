// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/WallpaperManager.java
// Copyright (C) 2009 The Android Open Source Project

//! Narrow per-Context WallpaperManager view over the one process-shared Globals owner.

#[path = "abi.rs"]
mod abi;
#[path = "zoom_client.rs"]
mod zoom;
pub use abi::{ColorListenerReference, WallpaperManagerSdkView};

/// `WallpaperColors.HINT_SUPPORTS_DARK_TEXT`, used by FallbackHome's decor flags.
pub const HINT_SUPPORTS_DARK_TEXT: i32 = 1;

/// The selected APP's SDK view of its actual Context-cached WallpaperManager. Its owner
/// still performs user/display selection and calls the one original shared Globals.
#[derive(Clone)]
pub struct ContextWallpaperManager {
    receiver: WallpaperManagerBinding,
    // Drop the receiver's APP/provider operations before its actual component/code root.
    activity: native_application_abi::SharedReference,
}

/// Inward member binding to the same cached manager and receiver. It has no strong edge
/// to its owning Activity; escaped calls are rooted separately in that same component.
#[derive(Clone)]
pub struct WallpaperManagerBinding {
    object: native_application_abi::SharedReference,
    context: native_application_abi::SharedReference,
    retain_outer_context: unsafe extern "C" fn(*const c_void, *mut native_application_abi::SharedReference) -> *mut c_void,
    color_hints: unsafe extern "C" fn(*const c_void, i32, *mut bool, *mut i32) -> *mut c_void,
    add_listener: unsafe extern "C" fn(*const c_void, ColorListenerReference, *const c_void) -> *mut c_void,
    remove_listener: unsafe extern "C" fn(*const c_void, ColorListenerReference) -> *mut c_void,
    lockscreen_live: unsafe extern "C" fn(*const c_void, *mut bool) -> *mut c_void,
    bitmap: unsafe extern "C" fn(*const c_void, i32, bool, i32, bool,
        *mut bool, *mut native_application_abi::Reference) -> *mut c_void,
    bitmap_legacy: unsafe extern "C" fn(*const c_void, i32, bool,
        *mut bool, *mut native_application_abi::Reference) -> *mut c_void,
    dimensions: unsafe extern "C" fn(*const c_void, i32, bool,
        *mut bool, *mut i32, *mut i32) -> *mut c_void,
    supports_wcg: unsafe extern "C" fn(*const c_void, i32, *mut bool) -> *mut c_void,
    forget: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    clear: unsafe extern "C" fn(*const c_void, i32, i32) -> *mut c_void,
    desired_width: unsafe extern "C" fn(*const c_void, *mut i32) -> *mut c_void,
    desired_height: unsafe extern "C" fn(*const c_void, *mut i32) -> *mut c_void,
    suggest_dimensions: unsafe extern "C" fn(*const c_void, i32, i32) -> *mut c_void,
    offset_steps: unsafe extern "C" fn(*const c_void, f32, f32) -> *mut c_void,
    offsets: unsafe extern "C" fn(*const c_void, *mut AIBinder, f32, f32) -> *mut c_void,
    has_info: unsafe extern "C" fn(*const c_void, *mut bool) -> *mut c_void,
    send_command: unsafe extern "C" fn(*const c_void, *mut binder::unstable_api::AIBinder, *const u16, usize, i32, i32, i32, *const native_application_abi::Reference) -> *mut c_void,
}

impl WallpaperManagerBinding {
    /// Retains the outward lease selected by this manager's original Context.
    pub fn rooted(&self) -> Result<ContextWallpaperManager, CallbackFailure> {
        let mut root = std::mem::MaybeUninit::uninit();
        call_result(unsafe { (self.retain_outer_context)(self.context.as_ptr(), root.as_mut_ptr()) })?;
        Ok(ContextWallpaperManager { receiver: self.clone(), activity: unsafe { root.assume_init() } })
    }
}

impl ContextWallpaperManager {
    /// # Safety
    /// view comes from the real Context.getSystemService producer, with paired leases and
    /// resident operation pointers. This does not adopt an arbitrary foreign Rust object.
    pub unsafe fn from_sdk_view(view: WallpaperManagerSdkView) -> Self {
        // The allocating owner issues both fields as Arc leases to the
        // same manager and its inward Context. Only the separate outer
        // component handle stays local to this outward SDK facade.
        Self { receiver: WallpaperManagerBinding {
            object: native_application_abi::SharedReference::from_owned(view.object),
            context: native_application_abi::SharedReference::from_owned(view.context),
            retain_outer_context: view.retain_outer_context,
            color_hints: view.color_hints, add_listener: view.add_listener,
            remove_listener: view.remove_listener, lockscreen_live: view.lockscreen_live,
            bitmap: view.bitmap, bitmap_legacy: view.bitmap_legacy,
            dimensions: view.dimensions, supports_wcg: view.supports_wcg,
            forget: view.forget, clear: view.clear, desired_width: view.desired_width,
            desired_height: view.desired_height, suggest_dimensions: view.suggest_dimensions,
            offset_steps: view.offset_steps, offsets: view.offsets, has_info: view.has_info, send_command: view.send_command }, activity: view.activity_lifetime }
    }

    /// Transfer the same SDK view without reconstructing its cached manager identity.
    pub fn into_sdk_view(self) -> WallpaperManagerSdkView {
        WallpaperManagerSdkView { object: self.receiver.object.into_reference(), context: self.receiver.context.into_reference(),
            activity_lifetime: self.activity, retain_outer_context: self.receiver.retain_outer_context,
            color_hints: self.receiver.color_hints,
            add_listener: self.receiver.add_listener, remove_listener: self.receiver.remove_listener,
            lockscreen_live: self.receiver.lockscreen_live, bitmap: self.receiver.bitmap,
            bitmap_legacy: self.receiver.bitmap_legacy, dimensions: self.receiver.dimensions,
            supports_wcg: self.receiver.supports_wcg, forget: self.receiver.forget,
            clear: self.receiver.clear, desired_width: self.receiver.desired_width,
            desired_height: self.receiver.desired_height, suggest_dimensions: self.receiver.suggest_dimensions,
            offset_steps: self.receiver.offset_steps, offsets: self.receiver.offsets, has_info: self.receiver.has_info, send_command: self.receiver.send_command }
    }

    /// Store the same original manager as this Activity's member without a collectible
    /// Java cycle becoming a permanent strong Native cycle. Explicit unregister/removal
    /// remains independent; dropping this outward temporary never removes a listener.
    pub fn into_inward_binding(self) -> WallpaperManagerBinding { self.receiver }

    /// Same original manager identity, not a new Context-local manager allocation.
    pub fn as_reference(&self) -> native_application_abi::Reference { self.receiver.object.as_reference().clone() }

    /// Original getDesiredMinimumWidth on this same cached manager.
    pub fn desired_minimum_width(&self) -> Result<i32, CallbackFailure> {
        let mut value = std::mem::MaybeUninit::uninit();
        call_result(unsafe { (self.receiver.desired_width)(self.receiver.context.as_ptr(), value.as_mut_ptr()) })?;
        Ok(unsafe { value.assume_init() })
    }
    /// Original getDesiredMinimumHeight on this same cached manager.
    pub fn desired_minimum_height(&self) -> Result<i32, CallbackFailure> {
        let mut value = std::mem::MaybeUninit::uninit();
        call_result(unsafe { (self.receiver.desired_height)(self.receiver.context.as_ptr(), value.as_mut_ptr()) })?;
        Ok(unsafe { value.assume_init() })
    }
    /// Original suggestDesiredDimensions, preserving owner validation and errors.
    pub fn suggest_desired_dimensions(&self, width: i32, height: i32) -> Result<(), CallbackFailure> {
        call_result(unsafe { (self.receiver.suggest_dimensions)(self.receiver.context.as_ptr(), width, height) })
    }
    /// Sets the original manager's horizontal and vertical wallpaper offset steps.
    pub fn set_wallpaper_offset_steps(&self, x: f32, y: f32) -> Result<(), CallbackFailure> {
        call_result(unsafe { (self.receiver.offset_steps)(self.receiver.context.as_ptr(), x, y) })
    }
    /// Original wallpaper offsets request with the same nullable window token.
    pub fn set_wallpaper_offsets(&self, token: Option<&SpIBinder>, x: f32, y: f32) -> Result<(), CallbackFailure> {
        let mut token = token.cloned();
        let token = token.as_mut().map_or(std::ptr::null_mut(), AsNative::as_native_mut);
        call_result(unsafe { (self.receiver.offsets)(self.receiver.context.as_ptr(), token, x, y) })
    }
    /// Tests the actual nullable getWallpaperInfo result without replacing its owner.
    pub fn send_wallpaper_command(&self,token:Option<&SpIBinder>,action:Option<&[u16]>,x:i32,y:i32,z:i32,
        extras:Option<&native_application_abi::Reference>)->Result<(),CallbackFailure>{
        let mut token=token.cloned();let token=token.as_mut().map_or(std::ptr::null_mut(),AsNative::as_native_mut);
        call_result(unsafe{(self.receiver.send_command)(self.receiver.context.as_ptr(),token,
            action.map_or(std::ptr::null(),<[u16]>::as_ptr),action.map_or(0,<[u16]>::len),x,y,z,
            extras.map_or(std::ptr::null(),|value|value))})
    }
    /// Tests the same actual nullable WallpaperInfo result.
    pub fn has_wallpaper_info(&self) -> Result<bool, CallbackFailure> {
        let mut value = false;
        call_result(unsafe { (self.receiver.has_info)(self.receiver.context.as_ptr(), &mut value) })?;
        Ok(value)
    }

    /// Original getWallpaperColors(FLAG_SYSTEM) call. None is true nullable colors, not
    /// hints zero or a missing producer. Original owner errors are transferred once.
    pub fn color_hints(&self, which: i32) -> Result<Option<i32>, CallbackFailure> {
        let mut present = false;
        let mut hints = 0;
        let failure = unsafe { (self.receiver.color_hints)(self.receiver.context.as_ptr(), which,
            &mut present, &mut hints) };
        if failure.is_null() { Ok(present.then_some(hints)) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Same original static process helper; no property or fallback in the APP.
    pub fn is_lockscreen_live_wallpaper_enabled(&self) -> Result<bool, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        call_result(unsafe { (self.receiver.lockscreen_live)(self.receiver.context.as_ptr(),
            output.as_mut_ptr()) })?;
        Ok(unsafe { output.assume_init() })
    }

    /// Four-argument original overload, whose body is inherited by Disabled.
    pub fn get_bitmap_as_user(&self, user: i32, hardware: bool, which: i32,
        return_default: bool) -> Result<Option<native_bitmap_client::Bitmap>, CallbackFailure> {
        let mut present = false;
        let mut output = std::mem::MaybeUninit::uninit();
        call_result(unsafe { (self.receiver.bitmap)(self.receiver.context.as_ptr(), user, hardware,
            which, return_default, &mut present, output.as_mut_ptr()) })?;
        Ok(if present { Some(unsafe { native_bitmap_client::Bitmap::from_owned_reference(
            output.assume_init()) }) } else { None })
    }

    /// The original legacy overload, not its four-argument sibling. Keeping
    /// this separate preserves Disabled's actual two-argument override.
    pub fn get_bitmap_legacy(&self, user: i32, hardware: bool)
        -> Result<Option<native_bitmap_client::Bitmap>, CallbackFailure> {
        let mut present = false;
        let mut output = std::mem::MaybeUninit::uninit();
        call_result(unsafe { (self.receiver.bitmap_legacy)(self.receiver.context.as_ptr(), user,
            hardware, &mut present, output.as_mut_ptr()) })?;
        Ok(if present { Some(unsafe { native_bitmap_client::Bitmap::from_owned_reference(
            output.assume_init()) }) } else { None })
    }

    /// Dimensions of the freshly returned Rect as observed by ImageWallpaper.
    pub fn peek_bitmap_dimensions(&self, which: i32, return_default: bool)
        -> Result<Option<BitmapDimensions>, CallbackFailure> {
        let mut present = false;
        let mut width = std::mem::MaybeUninit::uninit();
        let mut height = std::mem::MaybeUninit::uninit();
        call_result(unsafe { (self.receiver.dimensions)(self.receiver.context.as_ptr(), which,
            return_default, &mut present, width.as_mut_ptr(), height.as_mut_ptr()) })?;
        Ok(if present { Some(BitmapDimensions {
            width: unsafe { width.assume_init() }, height: unsafe { height.assume_init() } })
            } else { None })
    }

    /// Same manager's original palette check after loading the current Bitmap.
    pub fn wallpaper_supports_wcg(&self, which: i32) -> Result<bool, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        call_result(unsafe { (self.receiver.supports_wcg)(self.receiver.context.as_ptr(),
            which, output.as_mut_ptr()) })?;
        Ok(unsafe { output.assume_init() })
    }

    /// Explicit original cache invalidation; dropping this SDK view does not
    /// clear shared caches or recycle an externally retained Bitmap.
    pub fn forget_loaded_wallpaper(&self) -> Result<(), CallbackFailure> {
        call_result(unsafe { (self.receiver.forget)(self.receiver.context.as_ptr()) })
    }

    /// Original authority clear, including its security/Remote failure path.
    pub fn clear_wallpaper(&self, which: i32, user: i32) -> Result<(), CallbackFailure> {
        call_result(unsafe { (self.receiver.clear)(self.receiver.context.as_ptr(), which, user) })
    }

    /// Original null-Handler registration, retaining the Activity only at the original
    /// outward registration/queue edge. The listener's own closure remains inward/weak.
    pub fn add_color_listener(&self, listener: &RootedLocalColorListener)
        -> Result<(), CallbackFailure> {
        self.add_color_listener_on_handler(listener,None)
    }
    /// Same registration with the caller's actual Handler; a null argument uses Globals' main.
    pub fn add_color_listener_on_handler(&self,listener:&RootedLocalColorListener,
        handler:Option<&native_handler_runtime::Handler>)->Result<(),CallbackFailure>{
        let handler=handler.map_or(std::ptr::null(),|handler|handler.clone().into_owned_native_handle());
        let failure = unsafe { (self.receiver.add_listener)(self.receiver.context.as_ptr(), listener.reference(),handler) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Registers a Send-capable APP listener on its actual Handler.
    /// The registration retains the supplied outward Application lease.
    pub fn add_application_color_listener(&self, listener: &ColorListener,
        application: &native_application_abi::Reference, handler: &native_handler_runtime::Handler,
    ) -> Result<(), CallbackFailure> {
        let handler = handler.clone().into_owned_native_handle();
        let listener = listener.reference_with_activity(application);
        call_result(unsafe { (self.receiver.add_listener)(self.receiver.context.as_ptr(), listener, handler) })
    }

    /// Removes the same APP listener from the original Globals list.
    pub fn remove_application_color_listener(&self, listener: &ColorListener) -> Result<(), CallbackFailure> {
        call_result(unsafe { (self.receiver.remove_listener)(self.receiver.context.as_ptr(), listener.reference()) })
    }

    /// Explicitly remove the original listener. A queued snapshot still holds its old
    /// Activity/image lease and is not rolled back or treated as already destroyed.
    pub fn remove_color_listener(&self, listener: &RootedLocalColorListener)
        -> Result<(), CallbackFailure> {
        let failure = unsafe { (self.receiver.remove_listener)(self.receiver.context.as_ptr(), listener.reference()) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
}

fn call_result(original: *mut c_void) -> Result<(), CallbackFailure> {
    if original.is_null() { Ok(()) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(original) }) }
}

/// Only the selected Image consumer's two reads from its newly returned Rect.
/// This is not a general mutable Rect object/aliasing SDK.
pub struct BitmapDimensions { width: i32, height: i32 }
impl BitmapDimensions {
    /// Original Rect.width arithmetic.
    pub fn width(&self) -> i32 { self.width }
    /// Original Rect.height arithmetic.
    pub fn height(&self) -> i32 { self.height }
}

use binder::unstable_api::{AIBinder, AsNative};
use binder::SpIBinder;
use native_context_abi::StatusRef;
use native_handler_runtime::CallbackFailure;
use std::collections::HashSet;
use std::ffi::c_void;
use std::sync::Arc;
use std::rc::Rc;

type ListenerFn = dyn Fn(Option<i32>, i32, i32) -> Result<(), CallbackFailure> + Send + Sync;

struct ListenerObject(Box<ListenerFn>);

/// One original `OnColorsChangedListener` object identity, retained by Globals registration
/// and by each queued Runnable. This is not a new callback table or per-process authority.
pub struct ColorListener(Arc<ListenerObject>);

impl ColorListener {
    /// Construct the FallbackHome listener without allocating any Handler or worker.
    pub fn new(
        callback: impl Fn(Option<i32>, i32, i32) -> Result<(), CallbackFailure> + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(ListenerObject(Box::new(callback))))
    }

    /// Borrow this same object for one synchronous registration/removal call. Globals retains
    /// the object before returning from registration and releases it after removal/queue drain.
    pub fn reference(&self) -> ColorListenerReference {
        // API: M:android.app.WallpaperManager#addOnColorsChangedListener(android.app.WallpaperManager.OnColorsChangedListener,android.os.Handler)
        unsafe extern "C" fn retain(raw: *const c_void) {
            Arc::increment_strong_count(raw.cast::<ListenerObject>());
        }
        // API: M:android.app.WallpaperManager#addOnColorsChangedListener(android.app.WallpaperManager.OnColorsChangedListener,android.os.Handler)
        unsafe extern "C" fn release(raw: *const c_void) {
            drop(Arc::from_raw(raw.cast::<ListenerObject>()));
        }
        // API: M:android.app.WallpaperManager.OnColorsChangedListener#onColorsChanged(android.app.WallpaperColors,int)
        unsafe extern "C" fn invoke(
            raw: *const c_void,
            present: bool,
            hints: i32,
            which: i32,
            user: i32,
            _activity: *const native_application_abi::Reference,
        ) -> *mut c_void {
            let listener = &*raw.cast::<ListenerObject>();
            match (listener.0)(present.then_some(hints), which, user) {
                Ok(()) => std::ptr::null_mut(),
                Err(error) => error.into_owned_handle(),
            }
        }
        ColorListenerReference {
            data: Arc::as_ptr(&self.0).cast(),
            retain,
            release,
            on_colors_changed: invoke,
            activity_lifetime: std::ptr::null(),
        }
    }

    /// The same listener identity, paired with this original Activity object's lease.
    /// The caller keeps both objects live for the synchronous API invocation. Registration
    /// and in-flight snapshots retain this actual lease; neither this listener object nor
    /// its inward closure stores the Activity strongly and creates a self-owning cycle.
    pub fn reference_with_activity(&self, activity: &native_application_abi::Reference)
        -> ColorListenerReference {
        let mut reference = self.reference();
        reference.activity_lifetime = activity;
        reference
    }
}

type LocalListenerFn = dyn Fn(Option<i32>, i32, i32, &native_application_abi::Reference)
    -> Result<(), CallbackFailure>;
struct LocalListenerObject(Box<LocalListenerFn>);
struct LocalListenerTransport {
    // Opaque transport only: dereference occurs solely in Globals' original main callback.
    // The paired actual Activity root keeps its final listener field alive throughout it.
    callback: usize,
    owner: std::thread::ThreadId,
}

/// The selected APP's original main-owned listener, including ordinary Rc/Weak captures.
/// Globals transports it through the existing main queue's opaque retirement capability;
/// no callback is posted a second time and no Rc is cloned/released on a Binder thread.
pub struct LocalColorListener {
    listener: Rc<LocalListenerObject>,
    transport: Arc<LocalListenerTransport>,
}
impl LocalColorListener {
    /// Constructs the original main-owned colors callback and its opaque transport.
    pub fn new(callback: impl Fn(Option<i32>, i32, i32, &native_application_abi::Reference)
        -> Result<(), CallbackFailure> + 'static)
        -> Self {
        let listener = Rc::new(LocalListenerObject(Box::new(callback)));
        let transport = Arc::new(LocalListenerTransport {
            callback: Rc::as_ptr(&listener) as usize,
            owner: std::thread::current().id(),
        });
        Self { listener, transport }
    }

    /// # Safety
    /// Called on the listener's main owner. activity is the actual component that owns
    /// this final listener field, which it never replaces before final destruction. Only
    /// this outward root, not the inward listener, retains that component. The result may
    /// perform the original registration on AsyncTask's worker without touching any Rc.
    pub unsafe fn rooted(&self, activity: &native_application_abi::Reference)
        -> RootedLocalColorListener {
        // This member stays live through the component lifetime promised by activity.
        let _same_listener = &self.listener;
        let activity = unsafe { native_application_abi::SharedReference::from_owned(activity.clone()) };
        RootedLocalColorListener { transport: self.transport.clone(), activity }
    }
}

/// Safe opaque transport for the original background registration and main notification.
/// No Rc/Weak is marked Send/Sync, and no extra Handler or callback hop is introduced.
#[derive(Clone)]
pub struct RootedLocalColorListener {
    // Release the APP-side transport before its actual object/code lease.
    transport: Arc<LocalListenerTransport>,
    activity: native_application_abi::SharedReference,
}
impl RootedLocalColorListener {
    /// Borrows the same callback identity and actual Activity lease for registration.
    pub fn reference(&self) -> ColorListenerReference {
        // API: M:android.app.WallpaperManager#addOnColorsChangedListener(android.app.WallpaperManager.OnColorsChangedListener,android.os.Handler)
        unsafe extern "C" fn retain(raw: *const c_void) {
            Arc::increment_strong_count(raw.cast::<LocalListenerTransport>());
        }
        // API: M:android.app.WallpaperManager#addOnColorsChangedListener(android.app.WallpaperManager.OnColorsChangedListener,android.os.Handler)
        unsafe extern "C" fn release(raw: *const c_void) {
            drop(Arc::from_raw(raw.cast::<LocalListenerTransport>()));
        }
        // API: M:android.app.WallpaperManager.OnColorsChangedListener#onColorsChanged(android.app.WallpaperColors,int)
        unsafe extern "C" fn invoke(raw: *const c_void, present: bool,
            hints: i32, which: i32, user: i32,
            activity: *const native_application_abi::Reference) -> *mut c_void {
            let transport = &*raw.cast::<LocalListenerTransport>();
            let activity = match activity.as_ref() {
                Some(activity) => activity,
                None => return CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "local Wallpaper listener snapshot lost its original Activity lease"))
                    .into_owned_handle(),
            };
            if std::thread::current().id() != transport.owner {
                return CallbackFailure::new(native_handler_runtime::LooperError::WrongThread)
                    .into_owned_handle();
            }
            let listener = &*(transport.callback as *const LocalListenerObject);
            match (listener.0)(present.then_some(hints), which, user, activity) {
                Ok(()) => std::ptr::null_mut(),
                Err(error) => error.into_owned_handle(),
            }
        }
        ColorListenerReference { data: Arc::as_ptr(&self.transport).cast(), retain, release,
            on_colors_changed: invoke, activity_lifetime: self.activity.as_reference() }
    }
}

extern "C" {
    fn native_wallpaper_manager_init_globals(
        service: *mut AIBinder,
        output: *mut c_void,
        complete: unsafe extern "C" fn(*mut c_void, StatusRef),
    );
    fn native_wallpaper_manager_get_colors(
        which: i32,
        user: i32,
        display: i32,
        output: *mut c_void,
        complete: unsafe extern "C" fn(*mut c_void, bool, i32, StatusRef),
    );
    fn native_wallpaper_manager_add_color_listener(
        reference: ColorListenerReference,
        user: i32,
        display: i32,
        handler:*const c_void,
        output: *mut c_void,
        complete: unsafe extern "C" fn(*mut c_void, StatusRef),
    );
    fn native_wallpaper_manager_remove_color_listener(
        reference: ColorListenerReference,
        user: i32,
        display: i32,
        output: *mut c_void,
        complete: unsafe extern "C" fn(*mut c_void, StatusRef),
    );
}

unsafe extern "C" fn finish_unit(output: *mut c_void, status: StatusRef) {
    *output.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
}

/// One original Context CachedServiceFetcher result. It does not hold or copy the process
/// listener list, callback Binder, or wallpaper service authority.
pub enum WallpaperManager {
    /// `DisabledWallpaperManager.getInstance()` from the config-disabled/null-service branch.
    Disabled,
    /// Normal manager; a null service still constructs this object if the config is enabled.
    Active(ColorManagement),
}

/// The two ColorSpace singleton values that `Display.getSupportedWideColorGamut()` can return
/// on API 34. The per-Context ColorManagementProxy retains their set, not a new Display cache.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum WideColorSpace {
    /// `ColorSpace.get(ColorSpace.Named.DCI_P3)`.
    DciP3,
    /// `ColorSpace.get(ColorSpace.Named.DISPLAY_P3)`.
    DisplayP3,
}

/// Original per-manager WCG selection and ColorManagementProxy's supported-color set.
pub struct ColorManagement {
    wcg_enabled: bool,
    supported: HashSet<WideColorSpace>,
}

impl ColorManagement {
    /// `mWcgEnabled`, selected before ColorManagementProxy construction.
    pub fn wcg_enabled(&self) -> bool {
        self.wcg_enabled
    }
    /// Exact reached ColorSpace singleton membership after the proxy's HashSet insertion.
    pub fn supports(&self, space: WideColorSpace) -> bool {
        self.supported.contains(&space)
    }
}

/// Constructor state after `initGlobals` but before Resources/Display reads. It cannot enter
/// the Context service cache until `finish` retains its color-management result.
pub struct PendingWallpaperManager;

impl PendingWallpaperManager {
    /// Complete `mWcgEnabled`, then `new ColorManagementProxy(context)` after Home has performed
    /// the original Context Resources and Display reads in that order.
    pub fn finish(
        self,
        wcg_enabled: bool,
        spaces: impl IntoIterator<Item = WideColorSpace>,
    ) -> WallpaperManager {
        WallpaperManager::Active(ColorManagement {
            wcg_enabled,
            supported: spaces.into_iter().collect(),
        })
    }
}

impl WallpaperManager {
    /// Inherited original static helper; Disabled does not override this API.
    pub fn is_lockscreen_live_wallpaper_enabled(&self) -> binder::Result<bool> {
        // API: M:android.app.WallpaperManager#isLockscreenLiveWallpaperEnabled()
        unsafe extern "C" fn receive(output: *mut c_void, value: bool, status: StatusRef) {
            *output.cast::<Option<binder::Result<bool>>>() = Some(status.copy_result().map(|()| value));
        }
        let mut result = None;
        unsafe { native_wallpaper_manager_lockscreen_live_enabled(
            (&mut result as *mut Option<binder::Result<bool>>).cast(), receive); }
        result.expect("synchronous WallpaperManager lockscreen-live query")
    }

    /// The actual nullable WallpaperInfo result projected to the selected
    /// subsequent Object.toString consumer, not a fabricated info instance.
    pub fn wallpaper_info_text(&self, which: i32, user: i32)
        -> binder::Result<Option<Vec<u16>>> {
        // Original Disabled override's unsupported() returns null with DEBUG
        // false. It does not execute flag checks or a service lookup.
        if matches!(self, Self::Disabled) { return Ok(None); }
        // API: M:android.app.WallpaperManager#getWallpaperInfo()
        unsafe extern "C" fn receive(output: *mut c_void, present: bool,
            data: *const u16, len: usize, status: StatusRef) {
            *output.cast::<Option<binder::Result<Option<Vec<u16>>>>>() = Some(status.copy_result()
                .map(|()| if !present { None } else if len == 0 { Some(Vec::new()) }
                    else { Some(std::slice::from_raw_parts(data, len).to_vec()) }));
        }
        let mut result = None;
        unsafe { native_wallpaper_manager_info_text(which, user,
            (&mut result as *mut Option<binder::Result<Option<Vec<u16>>>>).cast(), receive); }
        result.expect("synchronous WallpaperManager info query")
    }
    /// The no-op constructor used only by DisabledWallpaperManager; it reads no Resources or
    /// Display and does not initialize `sGlobals`.
    pub fn disabled() -> Self {
        Self::Disabled
    }

    /// Construct after Context's service/instant-app/disabled branch but before the original
    /// WallpaperManager constructor's WCG Resources/Display reads. A nonnull service initializes
    /// Globals once on the process main Looper at this point.
    pub fn begin(service: Option<&SpIBinder>) -> binder::Result<PendingWallpaperManager> {
        let mut service = service.cloned();
        let service = service
            .as_mut()
            .map_or(std::ptr::null_mut(), AsNative::as_native_mut);
        let mut result = None;
        unsafe {
            native_wallpaper_manager_init_globals(
                service,
                (&mut result as *mut Option<binder::Result<()>>).cast(),
                finish_unit,
            )
        };
        result.expect("synchronous WallpaperManager Globals initialization")?;
        Ok(PendingWallpaperManager)
    }

    /// Original getWallpaperColors(FLAG_SYSTEM,user) nullability projected to its reached
    /// consumer's color hints. The shared owner still reads the complete Parcelable first.
    pub fn color_hints(&self, which: i32, user: i32, display: i32) -> binder::Result<Option<i32>> {
        if matches!(self, Self::Disabled) {
            return Ok(None);
        }
        unsafe extern "C" fn finish(
            output: *mut c_void,
            present: bool,
            hints: i32,
            status: StatusRef,
        ) {
            *output.cast::<Option<binder::Result<Option<i32>>>>() =
                Some(status.copy_result().map(|()| present.then_some(hints)));
        }
        let mut result = None;
        unsafe {
            native_wallpaper_manager_get_colors(
                which,
                user,
                display,
                (&mut result as *mut Option<binder::Result<Option<i32>>>).cast(),
                finish,
            )
        };
        result.expect("synchronous WallpaperManager color query")
    }

    /// Original addOnColorsChangedListener with a null Handler, as used by FallbackHome.
    /// The owner retains `reference.data` for the registration and queued callbacks.
    /// # Safety
    /// `reference` borrows the same listener and optional Activity lease throughout this
    /// synchronous call. The registered object and its image/code remain live through the
    /// owner-retained Activity lease, including when registration or later posting fails.
    pub unsafe fn add_color_listener(
        &self,
        reference: ColorListenerReference,
        user: i32,
        display: i32,
    ) -> binder::Result<()> {
        self.add_color_listener_with_handler(reference,user,display,None)
    }
    /// Same Globals registration with the original nullable per-listener Handler.
    /// # Safety
    /// Descriptor/Activity and Handler are live through this synchronous transfer.
    pub unsafe fn add_color_listener_with_handler(&self,reference:ColorListenerReference,
        user:i32,display:i32,handler:Option<&native_handler_runtime::Handler>)->binder::Result<()>{
        if matches!(self, Self::Disabled) {
            return Ok(());
        }
        let mut result = None;
        unsafe {
            native_wallpaper_manager_add_color_listener(
                reference,
                user,
                display,
                handler.map_or(std::ptr::null(),|handler|handler.clone().into_owned_native_handle()),
                (&mut result as *mut Option<binder::Result<()>>).cast(),
                finish_unit,
            )
        };
        result.expect("synchronous WallpaperManager color registration")
    }

    /// Removes all registrations of the same listener object before any Binder call.
    /// # Safety
    /// `reference.data` must identify a previously registered live listener object.
    pub unsafe fn remove_color_listener(
        &self,
        reference: ColorListenerReference,
        user: i32,
        display: i32,
    ) -> binder::Result<()> {
        if matches!(self, Self::Disabled) {
            return Ok(());
        }
        let mut result = None;
        unsafe {
            native_wallpaper_manager_remove_color_listener(
                reference,
                user,
                display,
                (&mut result as *mut Option<binder::Result<()>>).cast(),
                finish_unit,
            )
        };
        result.expect("synchronous WallpaperManager color removal")
    }
}

extern "C" {
    fn native_wallpaper_manager_lockscreen_live_enabled(output: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, bool, StatusRef));
    fn native_wallpaper_manager_info_text(which: i32, user: i32, output: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, bool, *const u16, usize, StatusRef));
}
