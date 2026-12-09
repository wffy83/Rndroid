// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/service/wallpaper/WallpaperService.java
// Copyright (C) 2009 The Android Open Source Project

//! WallpaperService's original Service/Engine wrapper objects and HandlerCaller.
//! The class object and its native Binder peer are separate representations of
//! the SAME allocation. mActiveEngines owns the object, never a strong peer.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_wallpaper_service::{connection::IWallpaperConnection, engine::{BnWallpaperEngine, IWallpaperEngine},
    service::{BnWallpaperService, IWallpaperService}, CallFailure, Rectangle};
use binder::{Interface, SpIBinder, Strong};
use native_application_abi::{SharedReference, SourceLease};
use crate::native_context_impl::{NativeContextDisplayManager, NativeContextWallpaperManager};
use crate::native_handler_caller::{Callback, HandlerCaller};
use native_handler_runtime::{CallbackFailure, Handler, LooperError, MessageQueue};
use crate::native_handler_thread_internal::HandlerThread;
use native_message_client::Message;
use parking_lot::ReentrantMutex;
use std::{cell::RefCell, sync::{Arc, Mutex, Weak, atomic::{AtomicBool, AtomicI32, Ordering}}};

const TRACE_TAG_APP: u64 = 1 << 12;
const DO_ATTACH: i32 = 10;
const DO_DETACH: i32 = 20;
const DO_SET_DESIRED_SIZE: i32 = 30;
const DO_SET_DISPLAY_PADDING: i32 = 40;
const DO_IN_AMBIENT_MODE: i32 = 50;
const MSG_UPDATE_SURFACE: i32 = 10000;
const MSG_VISIBILITY_CHANGED: i32 = 10010;
const MSG_WALLPAPER_OFFSETS: i32 = 10020;
const MSG_WALLPAPER_COMMAND: i32 = 10025;
const MSG_WINDOW_RESIZED: i32 = 10030;
const MSG_WINDOW_MOVED: i32 = 10035;
const MSG_TOUCH_EVENT: i32 = 10040;
const MSG_REQUEST_WALLPAPER_COLORS: i32 = 10050;
const MSG_ZOOM: i32 = 10100;
const MSG_REPORT_SHOWN: i32 = 10150;
const MSG_UPDATE_SCREEN_TURNING_ON: i32 = 10170;
const MSG_UPDATE_DIMMING: i32 = 10200;
const MSG_WALLPAPER_FLAGS_CHANGED: i32 = 10210;

/// Allocating Framework Engine's virtual/field facet. Implemented by the SAME
/// Engine owner, not by an APP copied Engine, window-session adapter or manager.
/// Every callback below runs on this wrapper's original onProvideEngineLooper.
pub trait EngineObject: Send + Sync {
    /// Original mDestroyed field.
    fn destroyed(&self) -> bool;
    /// Original mVisible field, not reported/default display visibility.
    fn visible(&self) -> bool;
    /// Original Engine.attach with the same wrapper object (inward binding).
    fn attach(&self, wrapper: &Arc<EngineWrapper>) -> Result<(), CallbackFailure>;
    /// Original holder's relayout/update message invokes Engine.updateSurface.
    fn update_surface(&self, force_relayout: bool, force_report: bool, redraw: bool)
        -> Result<(), CallbackFailure>;
    /// Original detach, including the actual Window/Surface and subclass tail.
    fn detach(&self) -> Result<(), CallbackFailure>;
    /// Original doDesiredSizeChanged.
    fn desired_size_changed(&self, width: i32, height: i32) -> Result<(), CallbackFailure>;
    /// Original doDisplayPaddingChanged, retaining legal null to its dereference.
    fn display_padding_changed(&self, padding: Option<Rectangle>) -> Result<(), CallbackFailure>;
    /// Original doVisibilityChanged, including its ordinary Image override.
    fn visibility_changed(&self, visible: bool) -> Result<(), CallbackFailure>;
    /// Original onScreenTurningOnChanged.
    fn screen_turning_on_changed(&self, turning_on: bool) -> Result<(), CallbackFailure>;
    /// Original doAmbientModeChanged.
    fn ambient_mode_changed(&self, ambient: bool, duration: i64) -> Result<(), CallbackFailure>;
    /// Original mWindow.dispatchWallpaperCommand; it queues the actual command
    /// on the same H, with sync=false, rather than invoking onCommand directly.
    fn dispatch_wallpaper_command(&self, action: Option<Vec<u16>>, x: i32, y: i32,
        z: i32, extras: Option<native_bundle_object_client::Bundle>) -> Result<(), CallbackFailure>;
    /// Original onComputeColors virtual, including actual legal null.
    fn compute_colors(&self) -> Result<Option<Arc<crate::native_wallpaper_colors::WallpaperColors>>, CallbackFailure>;
    /// Original setPrimaryWallpaperColors on the same Engine.
    fn set_primary_colors(&self, colors: Option<Arc<crate::native_wallpaper_colors::WallpaperColors>>)
        -> Result<(), CallbackFailure>;
    /// Original setZoom(float), not a new scale policy.
    fn set_zoom(&self, value: f32) -> Result<(), CallbackFailure>;
    /// Original updateWallpaperDimming(float).
    fn update_dimming(&self, value: f32) -> Result<(), CallbackFailure>;
    /// Original onWallpaperFlagsChanged.
    fn wallpaper_flags_changed(&self, which: i32) -> Result<(), CallbackFailure>;
    /// Original handleResized's update and post-update offsets/screenshot tail.
    fn resized(&self, configuration: Option<Arc<crate::native_configuration::MergedConfiguration>>,
        report_draw: bool) -> Result<(), CallbackFailure>;
    /// Original handleResized's tail after mReportDraw was cleared normally.
    fn after_resize(&self) -> Result<(), CallbackFailure>;
    /// Original MSG_WALLPAPER_OFFSETS always calls doOffsetsChanged(true).
    fn do_offsets_changed(&self, always: bool) -> Result<(), CallbackFailure>;
    /// Original onCommand and sync completion, not a direct wrapper shortcut.
    fn do_command(&self, command: &crate::native_wallpaper_service::engine_window::WallpaperCommand) -> Result<(), CallbackFailure>;
    /// Original pending-MOVE identity coalescing and explicit event recycle.
    fn dispatch_touch(&self, event: &Arc<crate::native_motion_event::MotionEvent>) -> Result<(), CallbackFailure>;
}

/// Resident AT facet of the actual subclass Service. Its stored edge is weak;
/// active_reference promotes the SAME complete ServiceRecord/component/image.
pub trait WallpaperServiceCallbacks: Send + Sync {
    /// Whole original Service root, acquired before foreign calls/queue acceptance.
    fn active_reference(&self) -> Result<SharedReference, CallbackFailure>;
    /// Original inherited Context.getSystemService(WallpaperManager.class).
    fn wallpaper_manager(&self) -> Result<Option<NativeContextWallpaperManager>, CallbackFailure>;
    /// Actual Service virtual onProvideEngineLooper, including legal null override.
    fn engine_looper(&self) -> Result<Option<MessageQueue>, CallbackFailure>;
    /// HandlerCaller's null-looper fallback evaluates this getter only then.
    fn main_queue(&self) -> Result<MessageQueue, CallbackFailure>;
    /// Original inherited Context.getSystemService(DisplayManager.class).
    fn display_manager(&self) -> Result<Option<NativeContextDisplayManager>, CallbackFailure>;
    /// Original same Service Context's PackageManager feature query; no copied
    /// product feature set or diagnostic default is substituted.
    fn has_system_feature(&self, name: &str) -> Result<bool, CallbackFailure>;
    /// Actual ImageWallpaper.onCreateEngine; null is not preflight-rejected.
    fn create_engine(&self) -> Result<Option<Arc<dyn EngineObject>>, CallbackFailure>;
    /// Original mWallpaperManager.getWallpaperInfo evaluated after engineShown,
    /// then its actual nullable value's String-concatenation representation.
    fn wallpaper_info_text(&self, manager: &NativeContextWallpaperManager)
        -> Result<Vec<u16>, CallbackFailure>;
    /// Original Service's actual attached mBase; not an APP or System context
    /// substituted by the wrapper or a new PackageManager query.
    fn context(&self) -> Result<crate::native_context_impl::NativeApplicationContext, CallbackFailure>;
    /// Original enclosing Service.getClass().getName, from the same actual
    /// constructor facts; no Binder descriptor or diagnostic label is used.
    fn class_name(&self) -> Result<Vec<u16>, CallbackFailure>;
}

/// WallpaperService.mActiveEngines; original ArrayMap's signed hash order and
/// collision insertion order. Keys retain their Binder identity throughout use.
pub struct WallpaperService {
    callbacks: Mutex<Option<Weak<dyn WallpaperServiceCallbacks>>>,
    active: ReentrantMutex<RefCell<Vec<ActiveEngine>>>,
    background_thread: Mutex<Option<Arc<HandlerThread>>>,
    background_handler: Mutex<Option<Handler>>,
    is_wear_os: AtomicBool,
}
struct ActiveEngine { token: Option<SpIBinder>, hash: i32, object: Arc<EngineWrapper> }
impl WallpaperService {
    /// Original field initializers. AT binds only the actual constructed subclass.
    pub fn new() -> Result<Arc<Self>, CallbackFailure> {
        crate::native_wallpaper_service::engine_object::initialize_class()?;
        Ok(Arc::new(Self { callbacks: Mutex::new(None), active: ReentrantMutex::new(RefCell::new(Vec::new())),
            background_thread: Mutex::new(None), background_handler: Mutex::new(None),
            is_wear_os: AtomicBool::new(false) }))
    }
    /// AT's same constructor capability; this inward edge never pins its Service.
    pub fn bind_callbacks(&self, callbacks: &Arc<dyn WallpaperServiceCallbacks>) {
        let old = std::mem::replace(&mut *self.callbacks.lock().unwrap(), Some(Arc::downgrade(callbacks)));
        drop(old);
    }
    fn callbacks(&self) -> Result<Arc<dyn WallpaperServiceCallbacks>, CallbackFailure> {
        self.callbacks.lock().unwrap().as_ref().and_then(Weak::upgrade)
            .ok_or_else(|| boundary("WallpaperService lost its actual Service callback/source"))
    }
    /// Original superclass onProvideEngineLooper delegates getMainLooper on
    /// this actual attached Context. An APP override is not invoked here.
    pub fn default_engine_looper(&self) -> Result<MessageQueue, CallbackFailure> {
        self.callbacks()?.main_queue()
    }
    pub(crate) fn active_reference(&self) -> Result<SharedReference, CallbackFailure> {
        self.callbacks()?.active_reference()
    }
    pub(crate) fn context(&self) -> Result<crate::native_context_impl::NativeApplicationContext, CallbackFailure> {
        self.callbacks()?.context()
    }
    pub(crate) fn class_name(&self) -> Result<Vec<u16>, CallbackFailure> { self.callbacks()?.class_name() }
    pub(crate) fn wear_os(&self) -> bool { self.is_wear_os.load(Ordering::Relaxed) }
    /// Original WallpaperService2753: assign constructed Thread before start,
    /// then obtain its actual Looper and publish Handler before feature lookup.
    /// No finally closes the trace after an original constructor/start/query
    /// failure, and the already committed fields are not rolled back.
    pub fn on_create(&self) -> Result<(), CallbackFailure> {
        begin("WPMS.onCreate");
        let thread = Arc::new(HandlerThread::construct("DefaultWallpaperLocalColorExtractor", 0)
            .map_err(thread_failure)?);
        let old_thread = self.background_thread.lock().unwrap().replace(thread.clone());
        drop(old_thread);
        thread.start_constructed().map_err(thread_failure)?;
        let queue = thread.looper_queue();
        let handler = Handler::new_on_queue(queue.as_ref())?;
        let old_handler = self.background_handler.lock().unwrap().replace(handler);
        drop(old_handler);
        self.is_wear_os.store(self.callbacks()?.has_system_feature("android.hardware.type.watch")?,
            Ordering::Relaxed);
        // Original Service.onCreate365 is empty. This is that superclass body,
        // not omission of an APP callback (AT invokes the actual APP first).
        end();
        Ok(())
    }
    /// Original WallpaperService2764, including manually constructed instances
    /// whose background Thread is null. Service.onDestroy536 is empty; wrappers
    /// are destroyed before quitSafely, with ordinary exception interruption.
    pub fn on_destroy(&self) -> Result<(), CallbackFailure> {
        begin("WPMS.onDestroy");
        self.destroy_active_engines()?;
        let thread = self.background_thread.lock().unwrap().clone();
        if let Some(thread) = thread { thread.quit(true).map_err(looper_failure)?; }
        end();
        Ok(())
    }
    /// WallpaperService2788: each onBind constructs a NEW Service wrapper peer.
    /// No Service.mBinder cache is introduced, and Keyguard is not changed.
    pub fn on_bind(self: &Arc<Self>) -> Result<SpIBinder, CallbackFailure> {
        let source = self.callbacks()?.active_reference()?;
        Ok(BnWallpaperService::new_binder(ServicePeer { service: self.clone(), _source: source },
            binder::BinderFeatures::default()).as_binder())
    }
    fn insert(&self, token: Option<SpIBinder>, object: Arc<EngineWrapper>) {
        let hash = token.as_ref().map_or(0, native_binder_death::object_identity_hash_code);
        let guard = self.active.lock();
        let previous = {
            let mut active = guard.borrow_mut();
            match active.iter().position(|entry| entry.token == token) {
                Some(index) => Some(std::mem::replace(&mut active[index].object, object)),
                None => {
                    let index = active.partition_point(|entry| entry.hash <= hash);
                    active.insert(index, ActiveEngine { token, hash, object });
                    None
                }
            }
        };
        // No RefCell borrow or Rust-only field lock surrounds final destruction.
        drop(previous);
    }
    fn remove(&self, token: &Option<SpIBinder>) -> Option<Arc<EngineWrapper>> {
        let guard = self.active.lock();
        let entry = {
            let mut active = guard.borrow_mut();
            active.iter().position(|entry| &entry.token == token).map(|index| active.remove(index))
        };
        entry.map(|entry| entry.object)
    }
    fn toggle_visible_engines(&self) -> Result<(), CallbackFailure> {
        let guard = self.active.lock();
        // Java iterates the live ArrayMap while holding its reentrant monitor.
        // Each exact wrapper is retained before invoking anything reentrant.
        let mut index = 0;
        loop {
            let object = guard.borrow().get(index).map(|entry| entry.object.clone());
            let Some(object) = object else { break; };
            if let Some(engine) = object.engine() {
                if engine.visible() {
                    engine.visibility_changed(false)?;
                    engine.visibility_changed(true)?;
                }
            }
            index += 1;
        }
        Ok(())
    }
    /// Original onDestroy's active-map portion. It is called AFTER super and
    /// BEFORE the original background HandlerThread.quitSafely suffix.
    pub fn destroy_active_engines(&self) -> Result<(), CallbackFailure> {
        let guard = self.active.lock();
        let mut index = 0;
        loop {
            let object = guard.borrow().get(index).map(|entry| entry.object.clone());
            let Some(object) = object else { break; };
            object.destroy_inner()?;
            index += 1;
        }
        let retired = std::mem::take(&mut *guard.borrow_mut());
        drop(retired);
        Ok(())
    }
}

// Native peer of the newly allocated Java-side Service wrapper. The resident
// source is deliberately last: object/foreign destructors return before code retires.
struct ServicePeer { service: Arc<WallpaperService>, _source: SharedReference }
impl ServicePeer {
    fn failure(&self, original: CallbackFailure) -> CallFailure {
        CallFailure::local(original)
    }
}
impl Interface for ServicePeer {}
impl IWallpaperService for ServicePeer {
    fn attach(&self, connection: Option<Strong<dyn IWallpaperConnection>>, token: Option<SpIBinder>,
        window_type: i32, preview: bool, width: i32, height: i32, padding: Option<Rectangle>,
        display: i32, which: i32) -> Result<(), CallFailure> {
        (|| {
            begin("WPMS.ServiceWrapper.attach");
            // Constructor queues DO_ATTACH BEFORE ArrayMap.put, as in the original.
            let wrapper = EngineWrapper::new(&self.service, connection, token.clone(),
                window_type, preview, width, height, padding, display, which)?;
            self.service.insert(token, wrapper);
            // DEBUG=false in the actual original WallpaperService class.
            end();
            Ok(())
        })().map_err(|failure| self.failure(failure))
    }
    fn detach(&self, token: Option<SpIBinder>) -> Result<(), CallFailure> {
        (|| {
            let wrapper = self.service.remove(&token);
            let Some(wrapper) = wrapper else {
                // The actual token's virtual Object.toString belongs to its producer.
                // Do not infer a local Binder class from its interface descriptor.
                let text = token_text(token.as_ref())?;
                let mut message = "Engine for window token ".to_utf16_vec();
                message.extend(text);
                message.extend(" already detached".encode_utf16());
                log(5, &message)?;
                return Ok(());
            };
            wrapper.destroy_inner()
        })().map_err(|failure| self.failure(failure))
    }
}

/// The SAME IWallpaperEngineWrapper class allocation; stored in mActiveEngines.
/// peer is weak, mirroring JavaBBinderHolder, and mCaller captures only weak self.
pub struct EngineWrapper {
    same: Weak<Self>,
    service: Weak<WallpaperService>,
    caller: once_cell::sync::OnceCell<HandlerCaller>,
    peer: Mutex<Option<binder::Weak<dyn IWallpaperEngine>>>,
    connection: Option<Strong<dyn IWallpaperConnection>>,
    /// Same original Window token; null remains a legal wire value.
    pub token: Option<SpIBinder>,
    /// Original mWindowType.
    pub window_type: i32,
    /// Original mIsPreview.
    pub preview: bool,
    /// Original immutable mDisplayId.
    pub display_id: i32,
    /// Original immutable mWhich, before its actual flag-change assignment.
    pub which: AtomicI32,
    /// Original requested dimensions, changed only at doDesiredSizeChanged.
    pub requested_size: Mutex<(i32, i32)>,
    /// Same mDisplayPadding object, not the nullable attach input.
    pub display_padding: Arc<Mutex<crate::native_rect::Rect>>,
    display_manager: Mutex<Option<NativeContextDisplayManager>>,
    display: Mutex<Option<native_display_client::Display>>,
    wallpaper_manager: Mutex<Option<NativeContextWallpaperManager>>,
    engine: Mutex<Option<Arc<dyn EngineObject>>>,
    shown_reported: AtomicBool,
    pending_resize_count: AtomicI32,
    report_draw: AtomicBool,
}
impl EngineWrapper {
    #[allow(clippy::too_many_arguments, clippy::new_ret_no_self)]
    fn new(service: &Arc<WallpaperService>, connection: Option<Strong<dyn IWallpaperConnection>>,
        token: Option<SpIBinder>, window_type: i32, preview: bool, width: i32, height: i32,
        padding: Option<Rectangle>, display_id: i32, which: i32) -> Result<Arc<Self>, CallbackFailure> {
        let wrapper = Arc::new_cyclic(|same| Self { same: same.clone(), service: Arc::downgrade(service),
            caller: once_cell::sync::OnceCell::new(), peer: Mutex::new(None), connection,
            token, window_type, preview, display_id, which: AtomicI32::new(which),
            requested_size: Mutex::new((width, height)), display_padding: Arc::new(Mutex::new(crate::native_rect::Rect::default())),
            display_manager: Mutex::new(None), display: Mutex::new(None), wallpaper_manager: Mutex::new(None),
            engine: Mutex::new(None), shown_reported: AtomicBool::new(false),
            pending_resize_count: AtomicI32::new(0), report_draw: AtomicBool::new(false) });
        let callbacks = service.callbacks()?;
        *wrapper.wallpaper_manager.lock().unwrap() = callbacks.wallpaper_manager()?;
        let callback: Arc<dyn Callback> = wrapper.clone();
        let caller = HandlerCaller::new(callbacks.engine_looper()?, || callbacks.main_queue(),
            Arc::downgrade(&callback), true)?;
        assert!(wrapper.caller.set(caller).is_ok(), "new wrapper's original final HandlerCaller");
        let padding = padding.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        *wrapper.display_padding.lock().unwrap() = *padding.lock().unwrap();
        let manager = callbacks.display_manager()?;
        *wrapper.display_manager.lock().unwrap() = manager.clone();
        let display = manager.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .get_display(display_id).map_err(display_failure)?;
        *wrapper.display.lock().unwrap() = display.clone();
        if display.is_none() { return Err(native_throwable_sdk::illegal_argument_message(Some(
            &format!("Cannot find display with id{display_id}").to_utf16_vec()))); }
        wrapper.send(DO_ATTACH, 0, 0, None)?;
        Ok(wrapper)
    }
    pub(crate) fn caller(&self) -> &HandlerCaller { self.caller.get().expect("original final HandlerCaller initialized") }
    pub(crate) fn wallpaper_manager(&self) -> Option<NativeContextWallpaperManager> {
        self.wallpaper_manager.lock().unwrap().clone()
    }
    pub(crate) fn display_manager(&self) -> Option<NativeContextDisplayManager> {
        self.display_manager.lock().unwrap().clone()
    }
    pub(crate) fn display(&self) -> Option<native_display_client::Display> {
        self.display.lock().unwrap().clone()
    }
    pub(crate) fn connection(&self) -> Option<Strong<dyn IWallpaperConnection>> {
        self.connection.clone()
    }
    fn service(&self) -> Result<Arc<WallpaperService>, CallbackFailure> {
        self.service.upgrade().ok_or_else(|| boundary("Wallpaper wrapper lost its original enclosing Service"))
    }
    fn same(&self) -> Arc<Self> { self.same.upgrade().expect("active call retains same wallpaper wrapper") }
    fn root(&self) -> Result<QueuedSource, CallbackFailure> {
        let source = self.service()?.callbacks()?.active_reference()?;
        Ok(QueuedSource { _wrapper: self.same(), _source: source })
    }
    fn send(&self, what: i32, arg1: i32, arg2: i32, payload: Option<Arc<Payload>>)
        -> Result<(), CallbackFailure> {
        let message = self.caller().obtain_message(what, arg1, arg2);
        if let Some(payload) = payload {
            let payload: Arc<dyn crate::native_message::RustMessageObject> = payload;
            unsafe { crate::native_message::set_rust_object(message.as_raw(), Some(payload)); }
        }
        let root = Arc::new(self.root()?);
        self.caller().send_message(&message, SourceLease::Rust(root))
    }
    pub(crate) fn send_update_surface(&self) -> Result<(), CallbackFailure> {
        self.send(MSG_UPDATE_SURFACE, 0, 0, None)
    }
    pub(crate) fn send_window_resized(&self,
        configuration: Option<Arc<crate::native_configuration::MergedConfiguration>>, report_draw: bool)
        -> Result<(), CallbackFailure> {
        let message = self.caller().obtain_message(MSG_WINDOW_RESIZED, i32::from(report_draw), 0);
        let payload: Arc<dyn crate::native_message::RustMessageObject> =
            Payload::new(PayloadValue::Configuration(configuration));
        unsafe { crate::native_message::set_rust_object(message.as_raw(), Some(payload)); }
        self.pending_resize_count.fetch_add(1, Ordering::Relaxed);
        let root = Arc::new(self.root()?);
        self.caller().send_message(&message, SourceLease::Rust(root))
    }
    pub(crate) fn retry_surface_after_bounds_change(&self, redraw: bool) -> Result<(), CallbackFailure> {
        // Original updateSurface obtains I(MSG_WINDOW_RESIZED), with no
        // configuration object and no native Window.resized count increment.
        self.send(MSG_WINDOW_RESIZED, i32::from(redraw), 0, None)
    }
    pub(crate) fn send_window_moved(&self, x: i32, y: i32) -> Result<(), CallbackFailure> {
        self.send(MSG_WINDOW_MOVED, x, y, None)
    }
    pub(crate) fn send_window_visibility(&self, visible: bool) -> Result<(), CallbackFailure> {
        self.send(MSG_VISIBILITY_CHANGED, i32::from(visible), 0, None)
    }
    pub(crate) fn send_offsets(&self) -> Result<(), CallbackFailure> {
        self.send(MSG_WALLPAPER_OFFSETS, 0, 0, None)
    }
    pub(crate) fn send_zoom(&self, zoom: f32) -> Result<(), CallbackFailure> {
        // Float.floatToIntBits canonicalizes NaN, unlike floatToRawIntBits.
        let bits = if zoom.is_nan() { 0x7fc0_0000 } else { zoom.to_bits() };
        self.send(MSG_ZOOM, bits as i32, 0, None)
    }
    pub(crate) fn send_command(&self, command: crate::native_wallpaper_service::engine_window::WallpaperCommand)
        -> Result<(), CallbackFailure> {
        self.send(MSG_WALLPAPER_COMMAND, 0, 0, Some(Payload::new(PayloadValue::Command(command))))
    }
    pub(crate) fn send_touch(&self, event: Arc<crate::native_motion_event::MotionEvent>)
        -> Result<(), CallbackFailure> {
        self.send(MSG_TOUCH_EVENT, 0, 0, Some(Payload::new(PayloadValue::Motion(event))))
    }
    pub(crate) fn display_listener_handler(&self) -> Result<Handler, CallbackFailure> {
        let root = Arc::new(self.root()?);
        Ok(self.caller().rooted_handler(SourceLease::Rust(root)))
    }
    fn handle_resized(&self, configuration: Option<Arc<crate::native_configuration::MergedConfiguration>>,
        report_draw: bool) -> Result<(), CallbackFailure> {
        let pending = if configuration.is_some() {
            self.pending_resize_count.fetch_sub(1, Ordering::Relaxed) - 1
        } else { -1 };
        if report_draw { self.report_draw.store(true, Ordering::Relaxed); }
        if pending > 0 { return Ok(()); } // DEBUG=false; same live atomic count.
        self.require_engine()?.resized(configuration, self.report_draw.load(Ordering::Relaxed))?;
        self.report_draw.store(false, Ordering::Relaxed);
        self.require_engine()?.after_resize()
    }
    pub(crate) fn has_report_shown_message(&self) -> bool {
        self.caller().has_messages(MSG_REPORT_SHOWN)
    }
    pub(crate) fn shown_reported(&self) -> bool { self.shown_reported.load(Ordering::Relaxed) }
    pub(crate) fn request_report_shown(&self, wait: bool) -> Result<(), CallbackFailure> {
        if !wait {
            let message = self.caller().obtain_message(MSG_REPORT_SHOWN, 0, 0);
            self.caller().remove_messages(MSG_REPORT_SHOWN);
            let root = Arc::new(self.root()?);
            self.caller().send_message(&message, SourceLease::Rust(root))
        } else if !self.has_report_shown_message() {
            let message = self.caller().obtain_message(MSG_REPORT_SHOWN, 0, 0);
            let root = Arc::new(self.root()?);
            self.caller().send_message_delayed(&message, 5_000, SourceLease::Rust(root))
        } else { Ok(()) }
    }
    fn engine(&self) -> Option<Arc<dyn EngineObject>> { self.engine.lock().unwrap().clone() }
    fn require_engine(&self) -> Result<Arc<dyn EngineObject>, CallbackFailure> {
        self.engine().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    /// Only a real outward Binder issuance promotes its original Service source.
    /// The class object's weak holder never adds Service->map->peer->Service.
    pub fn binder(&self) -> Result<Strong<dyn IWallpaperEngine>, CallbackFailure> {
        let source = self.service()?.callbacks()?.active_reference()?;
        let mut peer = self.peer.lock().unwrap();
        if let Some(old) = peer.as_ref() {
            match old.upgrade() {
                Ok(peer) => return Ok(peer),
                Err(binder::StatusCode::DEAD_OBJECT) => {},
                Err(status) => return Err(native_binder_failure_sdk::status_to_callback_failure(status.into())),
            }
        }
        let strong = BnWallpaperEngine::new_binder(EnginePeer { object: self.same(), _source: source },
            binder::BinderFeatures::default());
        let old = peer.replace(Strong::downgrade(&strong));
        drop(peer);
        drop(old);
        Ok(strong)
    }
    fn destroy_inner(&self) -> Result<(), CallbackFailure> {
        // Original obtains DO_DETACH first, removes all H work, then sends it.
        let message = self.caller().obtain_message(DO_DETACH, 0, 0);
        self.caller().remove_callbacks_and_messages()?;
        let root = Arc::new(self.root()?);
        self.caller().send_message(&message, SourceLease::Rust(root))
    }
    fn do_attach(&self) -> Result<(), CallbackFailure> {
        begin("WPMS.onCreateEngine");
        let engine = self.service()?.callbacks()?.create_engine()?;
        end();
        let old = std::mem::replace(&mut *self.engine.lock().unwrap(), engine.clone());
        drop(old);
        begin(&format!("WPMS.mConnection.attachEngine-{}", self.display_id));
        // finally traceEnd includes a failure from either detach or Log.w too.
        let result = (|| {
            let connection = self.connection.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let result = connection.attach_engine(Some(self.binder()?), self.display_id);
            match result {
                Err(failure) if failure.remote_exception => {
                    engine.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.detach()?;
                    log_failure("Wallpaper host disappeared", &failure.original)?;
                    Ok(false)
                }
                Err(failure) if native_throwable_sdk::has_catch_membership(&failure.original,
                    native_throwable_sdk::CatchMembership::IllegalState) => {
                    log_failure("Connector instance already destroyed, can't attach engine to non existing connector",
                        &failure.original)?;
                    Ok(false)
                }
                Err(failure) => Err(failure.original),
                Ok(()) => Ok(true),
            }
        })();
        end();
        if !result? { return Ok(()); }
        begin("WPMS.engine.attach");
        engine.ok_or_else(native_throwable_sdk::null_pointer_failure)?.attach(&self.same())?;
        end();
        Ok(())
    }
    fn do_detach(&self) -> Result<(), CallbackFailure> {
        let engine = self.require_engine()?;
        if !engine.destroyed() {
            engine.detach()?;
            self.service()?.toggle_visible_engines()?;
        }
        Ok(())
    }
    /// Original once-only reportShown: commit BEFORE the connection call and
    /// retain its peer through the first synchronous callback/reentrant detach.
    pub fn report_shown(&self) -> Result<(), CallbackFailure> {
        let Some(engine) = self.engine() else { return log(4,
            &"Can't report null engine as shown.".to_utf16_vec()); };
        if engine.destroyed() { return log(4,
            &"Engine was destroyed before we could draw.".to_utf16_vec()); }
        if !self.shown_reported.swap(true, Ordering::Relaxed) {
            begin("WPMS.mConnection.engineShown");
            let result = (|| {
                let connection = self.connection.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let result = connection.engine_shown(Some(self.binder()?)).map_err(|failure| failure.original);
                result?;
                let manager = self.wallpaper_manager.lock().unwrap().clone()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let mut message = "Wallpaper has updated the surface:".to_utf16_vec();
                message.extend(self.service()?.callbacks()?.wallpaper_info_text(&manager)?);
                log(3, &message)
            })();
            match result {
                Err(failure) if native_binder_death::is_remote_callback_failure(&failure) =>
                    log_failure("Wallpaper host disappeared", &failure)?,
                Err(failure) => return Err(failure),
                Ok(()) => {},
            }
            // No finally in the original reportShown; an unchecked failure leaves trace open.
            end();
        }
        Ok(())
    }
}

// This outer resident queue lease drops the wrapper BEFORE its actual Service/
// component/image root. Accepted dispatch and rejected/recycled entries share it.
struct QueuedSource { _wrapper: Arc<EngineWrapper>, _source: SharedReference }
enum PayloadValue { Padding(Option<Rectangle>), AmbientDuration(i64),
    Configuration(Option<Arc<crate::native_configuration::MergedConfiguration>>),
    Command(crate::native_wallpaper_service::engine_window::WallpaperCommand), Motion(Arc<crate::native_motion_event::MotionEvent>) }
struct Payload { value: PayloadValue, identity: native_handler_runtime::ObjectToken }
impl Payload {
    fn new(value: PayloadValue) -> Arc<Self> {
        Arc::new(Self { value, identity: native_handler_runtime::ObjectToken::new() })
    }
}
impl crate::native_message::RustMessageObject for Payload {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn identity(&self) -> native_handler_runtime::ObjectToken { self.identity }
    unsafe fn to_string_utf16(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        Err(boundary("Wallpaper HandlerCaller private payload Object.toString is not selected"))
    }
}
impl Callback for EngineWrapper {
    fn execute_message(&self, message: &Message) -> Result<(), CallbackFailure> {
        let fields = message.scalars();
        match fields.what {
            DO_ATTACH => { begin("WPMS.DO_ATTACH"); self.do_attach()?; end(); },
            DO_DETACH => { begin("WPMS.DO_DETACH"); self.do_detach()?; end(); },
            DO_SET_DESIRED_SIZE => self.require_engine()?.desired_size_changed(fields.arg1, fields.arg2)?,
            DO_SET_DISPLAY_PADDING | DO_IN_AMBIENT_MODE => {
                let payload = unsafe { crate::native_message::rust_object(message.as_raw()) }
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let payload = payload.as_any().downcast_ref::<Payload>()
                    .ok_or_else(|| boundary("Wallpaper H received another owner's payload"))?;
                match (&payload.value, fields.what) {
                    (PayloadValue::Padding(padding), DO_SET_DISPLAY_PADDING) =>
                        self.require_engine()?.display_padding_changed(padding.clone())?,
                    (PayloadValue::AmbientDuration(duration), DO_IN_AMBIENT_MODE) =>
                        self.require_engine()?.ambient_mode_changed(fields.arg1 != 0, *duration)?,
                    _ => return Err(boundary("Wallpaper HandlerCaller payload/what mismatch")),
                }
            },
            MSG_VISIBILITY_CHANGED => self.require_engine()?.visibility_changed(fields.arg1 != 0)?,
            MSG_WALLPAPER_OFFSETS => self.require_engine()?.do_offsets_changed(true)?,
            MSG_WALLPAPER_COMMAND | MSG_TOUCH_EVENT => {
                let payload = unsafe { crate::native_message::rust_object(message.as_raw()) }
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let payload = payload.as_any().downcast_ref::<Payload>()
                    .ok_or_else(|| boundary("Wallpaper input/command message has another owner's object"))?;
                match (&payload.value, fields.what) {
                    (PayloadValue::Command(command), MSG_WALLPAPER_COMMAND) =>
                        self.require_engine()?.do_command(command)?,
                    (PayloadValue::Motion(event), MSG_TOUCH_EVENT) => self.require_engine()?.dispatch_touch(event)?,
                    _ => return Err(boundary("Wallpaper input/command message payload mismatch")),
                }
            },
            MSG_UPDATE_SURFACE => self.require_engine()?.update_surface(true, false, false)?,
            MSG_WINDOW_RESIZED => {
                let configuration = unsafe { crate::native_message::rust_object(message.as_raw()) };
                let configuration = match configuration.as_ref() {
                    None => None,
                    Some(payload) => match &payload.as_any().downcast_ref::<Payload>()
                        .ok_or_else(|| boundary("Wallpaper resized message has another owner's object"))?.value {
                        PayloadValue::Configuration(configuration) => configuration.clone(),
                        _ => return Err(boundary("Wallpaper resized message has another payload kind")),
                    },
                };
                self.handle_resized(configuration, fields.arg1 != 0)?;
            },
            MSG_WINDOW_MOVED => {}, // Original switch body deliberately does nothing.
            MSG_UPDATE_SCREEN_TURNING_ON => self.require_engine()?.screen_turning_on_changed(fields.arg1 != 0)?,
            MSG_ZOOM => self.require_engine()?.set_zoom(f32::from_bits(fields.arg1 as u32))?,
            MSG_UPDATE_DIMMING => self.require_engine()?.update_dimming(f32::from_bits(fields.arg1 as u32))?,
            MSG_WALLPAPER_FLAGS_CHANGED => self.require_engine()?.wallpaper_flags_changed(fields.arg1)?,
            MSG_REQUEST_WALLPAPER_COLORS => {
                if let Some(connection) = self.connection.as_ref() {
                    let engine = self.require_engine()?;
                    let result = (|| {
                        let colors = engine.compute_colors()?;
                        engine.set_primary_colors(colors.clone())?;
                        connection.on_wallpaper_colors_changed(colors, self.display_id)
                            .map_err(|failure| failure.original)
                    })();
                    if let Err(failure) = result {
                        if !native_binder_death::is_remote_callback_failure(&failure) { return Err(failure); }
                    }
                }
            },
            MSG_REPORT_SHOWN => { begin("WPMS.MSG_REPORT_SHOWN"); self.report_shown()?; end(); },
            what => log(5, &format!("Unknown message type {what}").to_utf16_vec())?,
        }
        Ok(())
    }
}

struct EnginePeer { object: Arc<EngineWrapper>, _source: SharedReference }
impl EnginePeer {
    fn failure(&self, original: CallbackFailure) -> CallFailure {
        CallFailure::local(original)
    }
}
impl Interface for EnginePeer {}
impl IWallpaperEngine for EnginePeer {
    fn set_desired_size(&self, width: i32, height: i32) -> Result<(), CallFailure> {
        self.object.send(DO_SET_DESIRED_SIZE, width, height, None).map_err(|failure| self.failure(failure))
    }
    fn set_display_padding(&self, padding: Option<Rectangle>) -> Result<(), CallFailure> {
        self.object.send(DO_SET_DISPLAY_PADDING, 0, 0, Some(Payload::new(PayloadValue::Padding(padding))))
            .map_err(|failure| self.failure(failure))
    }
    fn set_visibility(&self, visible: bool) -> Result<(), CallFailure> {
        self.object.send(MSG_VISIBILITY_CHANGED, i32::from(visible), 0, None).map_err(|failure| self.failure(failure))
    }
    fn on_screen_turning_on(&self) -> Result<(), CallFailure> {
        self.object.send(MSG_UPDATE_SCREEN_TURNING_ON, 1, 0, None).map_err(|failure| self.failure(failure))
    }
    fn on_screen_turned_on(&self) -> Result<(), CallFailure> {
        self.object.send(MSG_UPDATE_SCREEN_TURNING_ON, 0, 0, None).map_err(|failure| self.failure(failure))
    }
    fn set_in_ambient_mode(&self, ambient: bool, duration: i64) -> Result<(), CallFailure> {
        self.object.send(DO_IN_AMBIENT_MODE, i32::from(ambient), 0,
            Some(Payload::new(PayloadValue::AmbientDuration(duration)))).map_err(|failure| self.failure(failure))
    }
    fn dispatch_wallpaper_command(&self, action: Option<Vec<u16>>, x: i32, y: i32, z: i32,
        extras: Option<native_bundle_object_client::Bundle>) -> Result<(), CallFailure> {
        if let Some(engine) = self.object.engine() {
            engine.dispatch_wallpaper_command(action, x, y, z, extras).map_err(|failure| self.failure(failure))?;
        }
        Ok(())
    }
    fn request_wallpaper_colors(&self) -> Result<(), CallFailure> {
        self.object.send(MSG_REQUEST_WALLPAPER_COLORS, 0, 0, None).map_err(|failure| self.failure(failure))
    }
    fn destroy(&self) -> Result<(), CallFailure> { self.object.destroy_inner().map_err(|failure| self.failure(failure)) }
    fn set_zoom_out(&self, value: f32) -> Result<(), CallFailure> {
        self.object.send_zoom(value).map_err(|failure| self.failure(failure))
    }
    fn apply_dimming(&self, value: f32) -> Result<(), CallFailure> {
        // Original Float.floatToIntBits (not floatToRawIntBits), like send_zoom.
        let bits = if value.is_nan() { 0x7fc0_0000 } else { value.to_bits() };
        self.object.send(MSG_UPDATE_DIMMING, bits as i32, 0, None).map_err(|failure| self.failure(failure))
    }
    fn set_wallpaper_flags(&self, which: i32) -> Result<(), CallFailure> {
        if self.object.which.load(Ordering::Relaxed) == which { return Ok(()); }
        self.object.which.store(which, Ordering::Relaxed);
        self.object.send(MSG_WALLPAPER_FLAGS_CHANGED, which, 0, None).map_err(|failure| self.failure(failure))
    }
}
fn display_failure(error: crate::native_display_manager_client::GetDisplayError<String>) -> CallbackFailure {
    match error {
        crate::native_display_manager_client::GetDisplayError::Query(error) => native_binder_failure_sdk::status_to_callback_failure(
            match error { native_display_client::QueryError::Framework(status) => status,
                native_display_client::QueryError::DeadSystem(status) |
                native_display_client::QueryError::RemoteFromSystemServer(status) => status }),
        crate::native_display_manager_client::GetDisplayError::Context(message) |
        crate::native_display_manager_client::GetDisplayError::Resources(message) =>
            crate::native_context_impl::resource_context_boundary(message),
    }
}
fn token_text(token: Option<&SpIBinder>) -> Result<Vec<u16>, CallbackFailure> {
    match token {
        None => Ok("null".to_utf16_vec()),
        Some(token) if crate::native_framework_binder::is_original_plain_binder(token) =>
            Ok(unsafe { native_binder_death::plain_binder_object_to_string_utf16(token) }),
        Some(token) => native_binder_death::binder_proxy_object_to_string_utf16(token)
            .ok_or_else(|| boundary("local wallpaper token's constructor-issued Object.toString is not paired")),
    }
}
fn log(priority: i32, message: &[u16]) -> Result<(), CallbackFailure> {
    let tag = "WallpaperService".to_utf16_vec();
    match priority {
        3 => crate::native_log_output::debug_nullable(0, Some(&tag), Some(message)),
        4 => crate::native_log_output::info_nullable(0, Some(&tag), Some(message)),
        _ => crate::native_log_output::warning_nullable(0, Some(&tag), Some(message)),
    }.map(|_| ())
}
fn log_failure(message: &str, failure: &CallbackFailure) -> Result<(), CallbackFailure> {
    let exception = native_throwable_sdk::borrowed_readout(failure)
        .ok_or_else(|| boundary("Wallpaper original Log.w Throwable readout is unavailable"))?;
    let tag = "WallpaperService".to_utf16_vec();
    let message = message.to_utf16_vec();
    let mut output = 0;
    // Same owner/API producer; do not link Log owner and its equal-crate-name
    // SDK representation together, or turn an owned print failure into Status.
    let failure = unsafe { crate::native_log_output::native_log_sdk_warning_cause(
        tag.as_ptr(), tag.len(), message.as_ptr(), message.len(), exception, &mut output) };
    if failure.is_null() { Ok(()) } else {
        Err(unsafe { CallbackFailure::from_owned_handle(failure) })
    }
}
fn begin(name: &str) { native_trace_client::trace_begin(TRACE_TAG_APP, Some(name)); }
fn end() { native_trace_client::trace_end(TRACE_TAG_APP); }
fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}
fn thread_failure(error: std::io::Error) -> CallbackFailure {
    error.get_ref().and_then(|original| original.downcast_ref::<CallbackFailure>()).cloned()
        .unwrap_or_else(|| CallbackFailure::new(error))
}
fn looper_failure(error: LooperError) -> CallbackFailure {
    match error {
        LooperError::CallbackFailed(original) => original,
        diagnostic => CallbackFailure::new(diagnostic),
    }
}
