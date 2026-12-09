// Copyright (C) 2009 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original CommandQueue state and L1/L2 messages on its one main-Looper Handler.
//! StatusBar Binder registration is a separate original caller; construction alone
//! does not publish a ready endpoint or claim the selected functional batch complete.
use crate::{command_registry::CommandRegistry, dump_handler::DumpHandler,
    proto_tracer::ProtoTracer, settings::display_tracker::{CallbackExecutor,
        DisplayCallback, DisplayTracker, DisplayValues}};
use native_application_abi::{Reference, SourceBinding};
use native_application_client::InwardApplicationContext;
use native_handler_runtime::{CallbackFailure, Handler, Looper, MessageQueue, ObjectToken};
use native_handler_runtime::runnable_abi::Object;
use native_message_client::{handler_with_dispatch, HandlerSubclass, Message};
use native_some_args_sdk::SomeArgs;
use native_status_bar_icon_sdk::StatusBarIcon;
use native_status_bar_icon_sdk::attributes::{self, SystemBarAttributes};
use native_status_bar_icon_sdk::arrays::{AppearanceRegions, Letterboxes};
use binder::{SpIBinder, WpIBinder};
use parking_lot::ReentrantMutex;
use std::{cell::RefCell, ffi::c_void,
    sync::{Arc, Mutex, OnceLock, Weak, atomic::{AtomicI32, Ordering}}};

const MSG_MASK: i32 = 0xffff0000u32 as i32;
const MSG_ICON: i32 = 1 << 16;
const OP_SET_ICON: i32 = 1;
const OP_REMOVE_ICON: i32 = 2;
const MSG_DISABLE: i32 = 2 << 16;
const MSG_SYSTEM_BAR_CHANGED: i32 = 6 << 16;
const MSG_DISPLAY_READY: i32 = 7 << 16;
const MSG_SHOW_IME_BUTTON: i32 = 8 << 16;
const MSG_TOGGLE_RECENT_APPS: i32 = 9 << 16;
const MSG_PRELOAD_RECENT_APPS: i32 = 10 << 16;
const MSG_CANCEL_PRELOAD_RECENT_APPS: i32 = 11 << 16;
const MSG_SET_WINDOW_STATE: i32 = 12 << 16;
const MSG_SHOW_RECENT_APPS: i32 = 13 << 16;
const MSG_HIDE_RECENT_APPS: i32 = 14 << 16;
const MSG_APP_TRANSITION_PENDING: i32 = 19 << 16;
const MSG_APP_TRANSITION_CANCELLED: i32 = 20 << 16;
const MSG_APP_TRANSITION_STARTING: i32 = 21 << 16;
const MSG_APP_TRANSITION_FINISHED: i32 = 31 << 16;
const MSG_SET_UDFPS_REFRESH_RATE_CALLBACK: i32 = 60 << 16;
const MSG_SET_BIOMETRICS_LISTENER: i32 = 63 << 16;
const MSG_SET_TOP_APP_HIDES_STATUS_BAR: i32 = 37 << 16;
const MSG_ROTATION_PROPOSAL: i32 = 38 << 16;
const MSG_RECENTS_ANIMATION_STATE_CHANGED: i32 = 47 << 16;
const MSG_SHOW_TRANSIENT: i32 = 48 << 16;
const MSG_ABORT_TRANSIENT: i32 = 49 << 16;

fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData, message))
}

// Private Pair/String transport folds into native data. Integer.valueOf's
// observable cache aliases stay with Core and use its canonical Message.obj token.
// The public Message and Handler still reside in their one Framework owner.
enum MessageValue {
    IconPair { slot: Option<Vec<u16>>, icon: Option<StatusBarIcon> },
    IconSlot(Vec<u16>),
    BiometricListener(SpIBinder),
    UdfpsCallback(SpIBinder),
}
struct MessageData { identity: ObjectToken, identity_hash: OnceLock<i32>, value: MessageValue }
// Holding: data / accepted Message.obj / native immutable fields + same Icon
// reference / Message retirement; source / descriptor / independent supplying
// image code / after final instance release returns. The Message separately
// acquires its full Application root before acceptance.
impl MessageData {
    fn object(value: MessageValue, source: &SourceBinding) -> Object {
        let data = Arc::new(Self { identity: ObjectToken::new(), identity_hash: OnceLock::new(), value });
        let identity = data.identity.as_raw();
        Object { instance: unsafe { Reference::from_class_parts( Arc::into_raw(data).cast(),
            retain_message_data, release_message_data, MESSAGE_DATA_REFERENCE_CLASS.identity()) }, identity,
            to_string: message_data_text, source: source.reference().clone() }
    }
    fn original(object: &Object) -> Result<&Self, CallbackFailure> {
        let value = &object.instance;
        if !value.has_class(MESSAGE_DATA_REFERENCE_CLASS.identity()) {
            return Err(boundary("NativeBoundary: CommandQueue Message.obj has a different producer"));
        }
        Ok(unsafe { &*value.as_ptr().cast::<Self>() })
    }
}
// API: F:android.os.Message#obj
unsafe extern "C" fn retain_message_data(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<MessageData>()) };
}
// API: F:android.os.Message#obj
unsafe extern "C" fn release_message_data(data: *const c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<MessageData>()) });
}
// API: M:java.lang.Object#toString()
unsafe extern "C" fn message_data_text(data: *const c_void, context: *mut c_void,
    emit: unsafe extern "C" fn(*mut c_void, *const u16, usize)) -> *mut c_void {
    let result = (|| {
        let data = unsafe { &*data.cast::<MessageData>() };
        let text: Vec<u16> = match &data.value {
            MessageValue::IconSlot(value) => value.clone(),
            MessageValue::BiometricListener(_) | MessageValue::UdfpsCallback(_) => {
                let class = if matches!(&data.value, MessageValue::BiometricListener(_)) {
                    "android.hardware.biometrics.IBiometricContextListener$Stub$Proxy"
                } else { "android.hardware.fingerprint.IUdfpsRefreshRateRequestCallback$Stub$Proxy" };
                let hash = *data.identity_hash.get_or_init(|| {
                    extern "C" { fn arc4random() -> u32; }
                    (unsafe { arc4random() } & 0x7fff_ffff).max(1) as i32
                });
                native_object_sdk::default_to_string(class, hash)?
            },
            MessageValue::IconPair { slot, icon } => {
                let mut text: Vec<u16> = "Pair{".encode_utf16().collect();
                text.extend_from_slice(slot.as_deref().unwrap_or(&[110, 117, 108, 108]));
                text.push(32);
                match icon { Some(icon) => text.extend(icon.description()?),
                    None => text.extend_from_slice(&[110, 117, 108, 108]) }
                text.push(125); text
            },
        };
        unsafe { emit(context, text.as_ptr(), text.len()) };
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original DisplayTracker interface facet used by CommandQueue's constructor.
/// Its actual implementation continues to own DisplayManager registration; unit
/// samples supply the same mocked interface as CommandQueueTest.java.
pub trait CommandQueueDisplayTracker: Send + Sync {
    fn default_display_id(&self) -> i32;
    fn add_display_change_callback(&self, callback: Arc<dyn DisplayCallback>,
        executor: Arc<CallbackExecutor>) -> Result<(), CallbackFailure>;
}
impl CommandQueueDisplayTracker for DisplayTracker {
    fn default_display_id(&self) -> i32 { DisplayTracker::default_display_id(self) }
    fn add_display_change_callback(&self, callback: Arc<dyn DisplayCallback>,
        executor: Arc<CallbackExecutor>) -> Result<(), CallbackFailure> {
        DisplayTracker::add_display_change_callback(self, callback, executor)
    }
}

/// Original CommandQueue.Callbacks defaults for the selected L1/L2 consumers.
pub trait CommandCallback: Send + Sync + 'static {
    fn set_icon(&self, _slot: Option<&[u16]>, _icon: Option<&StatusBarIcon>)
        -> Result<(), CallbackFailure> { Ok(()) }
    fn remove_icon(&self, _slot: Option<&[u16]>) -> Result<(), CallbackFailure> { Ok(()) }
    fn set_biometric_context_listener(&self, _listener: Option<&SpIBinder>) -> Result<(), CallbackFailure> { Ok(()) }
    fn set_udfps_refresh_rate_callback(&self, _callback: Option<&SpIBinder>) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_system_bar_attributes_changed(&self, _value: &SystemBarAttributes<'_>) -> Result<(), CallbackFailure> { Ok(()) }

    fn disable(&self, _display: i32, _first: i32, _second: i32, _animate: bool)
        -> Result<(), CallbackFailure> { Ok(()) }
    fn on_display_removed(&self, _display: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn set_window_state(&self, _display: i32, _window: i32, _state: i32)
        -> Result<(), CallbackFailure> { Ok(()) }
    fn on_display_ready(&self, _display: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn set_ime_window_status(&self, _display: i32, _token: Option<&SpIBinder>, _visibility: i32,
        _back_disposition: i32, _show_switcher: bool) -> Result<(), CallbackFailure> { Ok(()) }
    fn toggle_recent_apps(&self) -> Result<(), CallbackFailure> { Ok(()) }
    fn preload_recent_apps(&self) -> Result<(), CallbackFailure> { Ok(()) }
    fn cancel_preload_recent_apps(&self) -> Result<(), CallbackFailure> { Ok(()) }
    fn show_recent_apps(&self, _from_alt_tab: bool) -> Result<(), CallbackFailure> { Ok(()) }
    fn hide_recent_apps(&self, _from_alt_tab: bool, _from_home: bool)
        -> Result<(), CallbackFailure> { Ok(()) }
    fn app_transition_pending(&self, _display: i32, _forced: bool)
        -> Result<(), CallbackFailure> { Ok(()) }
    fn app_transition_cancelled(&self, _display: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn app_transition_starting(&self, _display: i32, _start_time: i64, _duration: i64, _forced: bool)
        -> Result<(), CallbackFailure> { Ok(()) }
    fn app_transition_finished(&self, _display: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn set_top_app_hides_status_bar(&self, _hides: bool) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_rotation_proposal(&self, _rotation: i32, _valid: bool) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_recents_animation_state_changed(&self, _running: bool) -> Result<(), CallbackFailure> { Ok(()) }
    fn show_transient(&self, _display: i32, _types: i32, _gesture: bool)
        -> Result<(), CallbackFailure> { Ok(()) }
    fn abort_transient(&self, _display: i32, _types: i32) -> Result<(), CallbackFailure> { Ok(()) }
}

/// H's inward outer-instance binding, published once before display registration.
/// Framework owns the dispatch Arc; its independent source is only image code/weak
/// Application metadata. Each queued Message separately roots the actual Application.
struct QueueHandler { owner: OnceLock<Weak<CommandQueue>> }
impl HandlerSubclass for QueueHandler {
    const CLASS_NAME: &'static str = "com.android.systemui.statusbar.CommandQueue$H";

    fn handle_message(&self, message: &Message) -> Result<(), CallbackFailure> {
        let owner = self.owner.get().and_then(Weak::upgrade).ok_or_else(||
            boundary("NativeBoundary: accepted CommandQueue Message lost its original owner"))?;
        owner.handle_message(message)
    }
}

struct QueueDisplayCallback { owner: Weak<CommandQueue> }
impl DisplayCallback for QueueDisplayCallback {
    fn on_display_removed(&self, display: i32) -> Result<(), CallbackFailure> {
        let owner = self.owner.upgrade().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::BrokenPipe, "NativeBoundary: accepted CommandQueue callback lost owner")))?;
        {
            let _command_monitor = owner.command_lock.lock();
            let monitor = owner.disabled.lock();
            monitor.borrow_mut().remove(display);
        }
        // Original reverse LIVE ArrayList loop. A callback may remove/change
        // entries; no snapshot or RefCell borrow spans the virtual invocation.
        let mut index = owner.callbacks.lock().borrow().len() as isize - 1;
        while index >= 0 {
            let (callback, size) = {
                let monitor = owner.callbacks.lock();
                let entries = monitor.borrow();
                (entries.get(index as usize).cloned(), entries.len())
            };
            let callback = callback.ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(
                Some(&format!("Index: {index}, Size: {size}").encode_utf16().collect::<Vec<_>>())) )?;
            callback.on_display_removed(display)?;
            index -= 1;
        }
        Ok(())
    }
}

// The Frame Binder owns this same CommandQueue and its complete Application
// lease while any native Binder peer is alive. CommandQueue keeps only a weak
// peer cache, matching the original weak JavaBBinderHolder native-peer cache.
// There is no CommandQueue -> peer -> Application -> CommandQueue strong cycle.
struct QueueBinder(Arc<CommandQueue>);
impl native_binder_constructor_sdk::BinderImplementation for QueueBinder {
    fn on_transact(&self, code: u32, data: &binder::binder_impl::BorrowedParcel<'_>,
        reply: &mut binder::binder_impl::BorrowedParcel<'_>)
        -> Result<Result<(), binder::StatusCode>, CallbackFailure> {
        use native_istatusbar_aidl::aidl::com::android::internal::statusbar::IStatusBar as wire;
        wire::on_transact(self.0.as_ref(), code, data, reply).map(|known|
            if known { Ok(()) } else { Err(binder::StatusCode::UNKNOWN_TRANSACTION) })
    }
}
/// Holding table: handler / member / same H identity and Looper / queue owner end;
/// source / inward / same Application with independent image code / owner end;
/// callbacks / registered members / original ArrayList entries / remove or owner end;
/// disabled / member values / original per-display flags / display removal or owner end;
/// display_tracker / member / original shared display subscription owner / queue end;
/// proto_tracer, registry, dump_handler / nullable members / original tracing, CLI and
/// dump dependencies / queue end; original two-argument constructor leaves them null;
/// display callback / inward / weak same CommandQueue / tracker registration retirement.
/// Queued Message carries the outward Application root; this resident object never does.
pub struct CommandQueue {
    handler: Handler,
    source: SourceBinding,
    binder_peer: Mutex<Option<WpIBinder>>,
    command_lock: ReentrantMutex<()>,
    display_tracker: Arc<dyn CommandQueueDisplayTracker>,
    _proto_tracer: Option<Arc<ProtoTracer>>,
    _registry: Option<Arc<CommandRegistry>>,
    _dump_handler: Option<Arc<DumpHandler>>,
    callbacks: ReentrantMutex<RefCell<Vec<Arc<dyn CommandCallback>>>>,
    disabled: ReentrantMutex<RefCell<DisplayValues<(i32, i32)>>>,
    last_ime_display_id: AtomicI32,
    _display_callback: Arc<QueueDisplayCallback>,
}
impl CommandQueue {
    pub fn new(_context: InwardApplicationContext, display_tracker: Arc<DisplayTracker>,
        proto_tracer: Arc<ProtoTracer>, registry: Arc<CommandRegistry>, dump_handler: Arc<DumpHandler>,
        source: SourceBinding) -> Result<Arc<Self>, CallbackFailure> {
        // Original field initializer new H(Looper.getMainLooper()), not @Main
        // provider's different Handler identity, precedes constructor body.
        let queue = Looper::main_queue().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Self::construct(queue, display_tracker, Some(proto_tracer), Some(registry), Some(dump_handler), source)
    }
    fn construct(queue: MessageQueue, display_tracker: Arc<dyn CommandQueueDisplayTracker>,
        proto_tracer: Option<Arc<ProtoTracer>>, registry: Option<Arc<CommandRegistry>>,
        dump_handler: Option<Arc<DumpHandler>>, source: SourceBinding)
        -> Result<Arc<Self>, CallbackFailure> {
        let binding = Arc::new(QueueHandler { owner: OnceLock::new() });
        let handler = handler_with_dispatch(Some(&queue), binding.clone(), source.weak_owner())?;
        let owner = Arc::new_cyclic(|weak| Self { handler: handler.clone(),
            source: source.clone(), binder_peer: Mutex::new(None), command_lock: ReentrantMutex::new(()),
            display_tracker, _proto_tracer: proto_tracer, _registry: registry,
            _dump_handler: dump_handler, callbacks: ReentrantMutex::new(RefCell::new(Vec::new())),
            disabled: ReentrantMutex::new(RefCell::new(DisplayValues::new())),
            last_ime_display_id: AtomicI32::new(-1), _display_callback: Arc::new(QueueDisplayCallback { owner: weak.clone() }) });
        // Only construction writes this inward outer edge. No accepted work can reach H
        // until the original constructor below registers the display callback.
        let _ = binding.owner.set(Arc::downgrade(&owner));
        let callback: Arc<dyn DisplayCallback> = owner._display_callback.clone();
        owner.display_tracker.add_display_change_callback(callback,
            CallbackExecutor::new(handler, source, "com.android.systemui.statusbar.CommandQueue$H"))?;
        // Not a finally: registration failure leaves the original default
        // display initialization unperformed.
        owner.disabled.lock().borrow_mut().insert(owner.display_tracker.default_display_id(), (0, 0));
        Ok(owner)
    }
    /// Original asBinder native-peer promotion. This constructs no windows and
    /// publishes nothing; the original service registration caller owns both.
    pub fn as_binder(self: &Arc<Self>) -> Result<SpIBinder, CallbackFailure> {
        use native_istatusbar_aidl::aidl::com::android::internal::statusbar::IStatusBar as wire;
        let mut peer = self.binder_peer.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(binder) = peer.as_ref().and_then(WpIBinder::promote) { return Ok(binder); }
        let source = self.source.rooted().ok_or_else(||
            boundary("NativeBoundary: CommandQueue Binder publication lost its Application source"))?;
        let mut binder = native_binder_constructor_sdk::new_attached_rooted_generated(
            QueueBinder(self.clone()), binder::BinderFeatures::default(), &source,
            wire::DESCRIPTOR, "com.android.systemui.statusbar.CommandQueue", &wire::methods())?;
        let retired = peer.replace(binder.downgrade());
        drop(peer);
        drop(retired);
        Ok(binder)
    }
    pub fn add_callback(&self, callback: Arc<dyn CommandCallback>) -> Result<(), CallbackFailure> {
        self.callbacks.lock().borrow_mut().push(callback.clone());
        let mut index = 0;
        loop {
            let pair = self.disabled.lock().borrow().iter().nth(index)
                .map(|(id, (first, second))| (*id, *first, *second));
            match pair {
                Some((id, first, second)) => callback.disable(id, first, second, false)?,
                None => break,
            }
            index += 1;
        }
        Ok(())
    }
    pub fn remove_callback(&self, callback: &Arc<dyn CommandCallback>) {
        let retired = {
            let monitor = self.callbacks.lock();
            let mut entries = monitor.borrow_mut();
            entries.iter().position(|entry| std::ptr::eq(Arc::as_ptr(entry) as *const (),
                Arc::as_ptr(callback) as *const ())).map(|index| entries.remove(index))
        };
        drop(retired);
    }

    /// Original forward LIVE ArrayList loop. Registration/removal during an invocation
    /// affects the next size/get; no snapshot or field borrow crosses the virtual call.
    fn for_each_callback(&self, mut call: impl FnMut(&dyn CommandCallback)
        -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        let mut index = 0;
        loop {
            let callback = self.callbacks.lock().borrow().get(index).cloned();
            let Some(callback) = callback else { break; };
            call(callback.as_ref())?;
            index += 1;
        }
        Ok(())
    }

    fn obtain_message(&self, what: i32, first: i32, second: i32, object: Option<&Object>)
        -> Result<Message, CallbackFailure> {
        let message = Message::obtain();
        message.set_target(Some(&self.handler));
        message.set_what(what);
        message.set_arg1(first);
        message.set_arg2(second);
        unsafe { message.set_original_object(object)?; }
        Ok(message)
    }
    fn send_message(&self, message: &Message) -> Result<(), CallbackFailure> {
        let source = self.source.rooted().ok_or_else(||
            boundary("NativeBoundary: CommandQueue sender lost the published Application"))?;
        // Original sendToTarget is void and ignores Handler's false result on quit.
        let _ = message.send_to_handler_with_source(&self.handler, &source)?;
        Ok(())
    }
    fn send_scalars(&self, what: i32, first: i32, second: i32, coalesce: bool,
        asynchronous: bool) -> Result<(), CallbackFailure> {
        if coalesce { self.handler.remove_messages(what); }
        let message = self.obtain_message(what, first, second, None)?;
        message.set_asynchronous(asynchronous);
        self.send_message(&message)
    }
    fn send_integer_args(&self, what: i32, values: [i32; 4]) -> Result<(), CallbackFailure> {
        let arguments = SomeArgs::obtain();
        arguments.set_integers(values)?;
        let object = arguments.message_object()?;
        let message = self.obtain_message(what, 0, 0, Some(&object))?;
        self.send_message(&message)
    }

    pub fn set_icon(&self, slot: Option<Vec<u16>>, icon: Option<StatusBarIcon>)
        -> Result<(), CallbackFailure> {
        let _monitor = self.command_lock.lock();
        let object = MessageData::object(MessageValue::IconPair { slot, icon }, &self.source);
        let message = self.obtain_message(MSG_ICON, OP_SET_ICON, 0, Some(&object))?;
        self.send_message(&message)
    }
    pub fn remove_icon(&self, slot: Option<Vec<u16>>) -> Result<(), CallbackFailure> {
        let _monitor = self.command_lock.lock();
        let object = slot.map(|slot| MessageData::object(MessageValue::IconSlot(slot), &self.source));
        let message = self.obtain_message(MSG_ICON, OP_REMOVE_ICON, 0, object.as_ref())?;
        self.send_message(&message)
    }

    /// Preserve every state notification, including identical consecutive values.
    pub fn set_window_state(&self, display: i32, window: i32, state: i32)
        -> Result<(), CallbackFailure> {
        let _monitor = self.command_lock.lock();
        let object = native_integer_client::value_of_message_object(state)?;
        let message = self.obtain_message(MSG_SET_WINDOW_STATE, display, window, Some(&object))?;
        self.send_message(&message)
    }
    pub fn disable(&self, display: i32, first: i32, second: i32, animate: bool)
        -> Result<(), CallbackFailure> {
        let _monitor = self.command_lock.lock();
        self.disabled.lock().borrow_mut().insert(display, (first, second));
        self.handler.remove_messages(MSG_DISABLE);
        let arguments = SomeArgs::obtain();
        arguments.set_integers([display, first, second, i32::from(animate)])?;
        let object = arguments.message_object()?;
        let message = self.obtain_message(MSG_DISABLE, 0, 0, Some(&object))?;
        if self.handler.is_current_thread() {
            // Original synchronous handleMessage while mLock remains held. Recycle is
            // after successful delivery, not a finally; callback failures stop the loop.
            unsafe { self.handler.handle_message(message.as_raw())?; }
            message.recycle()?;
            Ok(())
        } else { self.send_message(&message) }
    }
    pub fn disable_from_status_bar(&self, display: i32, first: i32, second: i32)
        -> Result<(), CallbackFailure> {
        self.disable(display, first, second, true)
    }
    pub fn recompute_disable_flags(&self, display: i32, animate: bool) -> Result<(), CallbackFailure> {
        let _monitor = self.command_lock.lock();
        let (first, second) = *self.disabled.lock().borrow_mut().get_or_insert_default(display);
        self.disable(display, first, second, animate)
    }
    pub(crate) fn panels_enabled(&self, display: i32) -> bool {
        const DISABLE_EXPAND: i32 = 0x0001_0000;
        const DISABLE2_NOTIFICATION_SHADE: i32 = 0x0000_0004;
        let _monitor = self.command_lock.lock();
        let (first, second) = *self.disabled.lock().borrow_mut().get_or_insert_default(display);
        first & DISABLE_EXPAND == 0 && second & DISABLE2_NOTIFICATION_SHADE == 0
    }
    pub fn on_display_ready(&self, display: i32) -> Result<(), CallbackFailure> {
        let _monitor = self.command_lock.lock();
        self.send_scalars(MSG_DISPLAY_READY, display, 0, false, false)
    }
    pub fn set_ime_window_status(&self, display: i32, token: Option<&SpIBinder>, visibility: i32,
        back_disposition: i32, show_switcher: bool) -> Result<(), CallbackFailure> {
        let _monitor = self.command_lock.lock();
        self.handler.remove_messages(MSG_SHOW_IME_BUTTON);
        let arguments = SomeArgs::obtain();
        arguments.set_integers([display, visibility, back_disposition, i32::from(show_switcher)])?;
        arguments.set_binder_arg1(token)?;
        let object = arguments.message_object()?;
        let message = self.obtain_message(MSG_SHOW_IME_BUTTON, 0, 0, Some(&object))?;
        self.send_message(&message)
    }
    pub fn show_recent_apps(&self, from_alt_tab: bool) -> Result<(), CallbackFailure> {
        let _monitor = self.command_lock.lock();
        self.send_scalars(MSG_SHOW_RECENT_APPS, i32::from(from_alt_tab), 0, true, false)
    }
    pub fn hide_recent_apps(&self, from_alt_tab: bool, from_home: bool) -> Result<(), CallbackFailure> {
        let _monitor = self.command_lock.lock();
        self.send_scalars(MSG_HIDE_RECENT_APPS, i32::from(from_alt_tab), i32::from(from_home), true, false)
    }
    pub fn toggle_recent_apps(&self) -> Result<(), CallbackFailure> {
        let _monitor = self.command_lock.lock();
        self.send_scalars(MSG_TOGGLE_RECENT_APPS, 0, 0, true, true)
    }
    pub fn preload_recent_apps(&self) -> Result<(), CallbackFailure> {
        let _monitor = self.command_lock.lock();
        self.send_scalars(MSG_PRELOAD_RECENT_APPS, 0, 0, true, false)
    }
    pub fn cancel_preload_recent_apps(&self) -> Result<(), CallbackFailure> {
        let _monitor = self.command_lock.lock();
        self.send_scalars(MSG_CANCEL_PRELOAD_RECENT_APPS, 0, 0, true, false)
    }
    pub fn app_transition_pending(&self, display: i32, forced: bool) -> Result<(), CallbackFailure> {
        let _monitor = self.command_lock.lock();
        self.send_scalars(MSG_APP_TRANSITION_PENDING, display, i32::from(forced), false, false)
    }
    pub fn app_transition_cancelled(&self, display: i32) -> Result<(), CallbackFailure> {
        let _monitor = self.command_lock.lock();
        self.send_scalars(MSG_APP_TRANSITION_CANCELLED, display, 0, false, false)
    }
    pub fn app_transition_finished(&self, display: i32) -> Result<(), CallbackFailure> {
        let _monitor = self.command_lock.lock();
        self.send_scalars(MSG_APP_TRANSITION_FINISHED, display, 0, false, false)
    }
    pub fn app_transition_starting(&self, display: i32, start_time: i64, duration: i64, forced: bool)
        -> Result<(), CallbackFailure> {
        let _monitor = self.command_lock.lock();
        let arguments = SomeArgs::obtain();
        arguments.set_integers([display, i32::from(forced), 0, 0])?;
        arguments.set_transition_times(start_time, duration)?;
        let object = arguments.message_object()?;
        let message = self.obtain_message(MSG_APP_TRANSITION_STARTING, 0, 0, Some(&object))?;
        self.send_message(&message)
    }
    pub fn set_top_app_hides_status_bar(&self, hides: bool) -> Result<(), CallbackFailure> {
        // Original method has no mLock, unlike the other selected producers.
        self.send_scalars(MSG_SET_TOP_APP_HIDES_STATUS_BAR, i32::from(hides), 0, true, false)
    }
    pub fn on_proposed_rotation_changed(&self, rotation: i32, valid: bool) -> Result<(), CallbackFailure> {
        let _monitor = self.command_lock.lock();
        self.send_scalars(MSG_ROTATION_PROPOSAL, rotation, i32::from(valid), true, false)
    }
    pub fn on_recents_animation_state_changed(&self, running: bool) -> Result<(), CallbackFailure> {
        let _monitor = self.command_lock.lock();
        self.send_scalars(MSG_RECENTS_ANIMATION_STATE_CHANGED, i32::from(running), 0, false, false)
    }
    pub fn show_transient(&self, display: i32, types: i32, gesture: bool) -> Result<(), CallbackFailure> {
        let _monitor = self.command_lock.lock();
        self.send_integer_args(MSG_SHOW_TRANSIENT, [display, types, i32::from(gesture), 0])
    }
    pub fn abort_transient(&self, display: i32, types: i32) -> Result<(), CallbackFailure> {
        let _monitor = self.command_lock.lock();
        self.send_integer_args(MSG_ABORT_TRANSIENT, [display, types, 0, 0])
    }

    fn arguments(message: &Message) -> Result<SomeArgs, CallbackFailure> {
        let object = unsafe { message.original_object()? }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        SomeArgs::from_message_object(&object)
    }
    fn handle_show_ime_button(&self, display: i32, token: Option<&SpIBinder>, visibility: i32,
        back_disposition: i32, show_switcher: bool) -> Result<(), CallbackFailure> {
        if display == -1 { return Ok(()); } // original Display.INVALID_DISPLAY
        let previous = self.last_ime_display_id.load(Ordering::Relaxed);
        if previous != display && previous != -1 {
            // Single-session IME moved displays: hide the previous NavBar's IME
            // state first. Keep the original live field read before each callback.
            self.for_each_callback(|callback| callback.set_ime_window_status(
                self.last_ime_display_id.load(Ordering::Relaxed), None, 4, 0, false))?;
        }
        self.for_each_callback(|callback| callback.set_ime_window_status(display, token,
            visibility, back_disposition, show_switcher))?;
        // Successful callbacks only, matching original assignment after the loop.
        self.last_ime_display_id.store(display, Ordering::Relaxed);
        Ok(())
    }
    fn handle_message(&self, message: &Message) -> Result<(), CallbackFailure> {
        match message.scalars().what & MSG_MASK {
            MSG_SET_BIOMETRICS_LISTENER | MSG_SET_UDFPS_REFRESH_RATE_CALLBACK => {
                let object = unsafe { message.original_object()? };
                let binder = object.as_ref().map(|object| match &MessageData::original(object)?.value {
                    MessageValue::BiometricListener(value) | MessageValue::UdfpsCallback(value) => Ok(value),
                    _ => Err(boundary("NativeBoundary: interface callback Message lost its original Binder")),
                }).transpose()?;
                if message.scalars().what & MSG_MASK == MSG_SET_BIOMETRICS_LISTENER {
                    self.for_each_callback(|callback| callback.set_biometric_context_listener(binder))
                } else { self.for_each_callback(|callback| callback.set_udfps_refresh_rate_callback(binder)) }
            },
            MSG_SYSTEM_BAR_CHANGED => {
                let args = Self::arguments(message)?;
                self.for_each_callback(|callback| callback.on_system_bar_attributes_changed(&attributes::read(&args)?.as_borrowed()))?;
                args.recycle()
            },
            MSG_ICON => match message.scalars().arg1 {
                OP_SET_ICON => {
                    let object = unsafe { message.original_object()? }
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let MessageValue::IconPair { slot, icon } = &MessageData::original(&object)?.value
                        else { return Err(boundary("NativeBoundary: setIcon lost its native Pair values")); };
                    self.for_each_callback(|callback| callback.set_icon(slot.as_deref(), icon.as_ref()))
                },
                OP_REMOVE_ICON => self.for_each_callback(|callback| {
                    let object = unsafe { message.original_object()? };
                    let slot = match object.as_ref() {
                        None => None,
                        Some(object) => match &MessageData::original(object)?.value {
                            MessageValue::IconSlot(slot) => Some(slot.as_slice()),
                            _ => return Err(boundary("NativeBoundary: removeIcon lost its native String value")),
                        },
                    };
                    callback.remove_icon(slot)
                }),
                _ => Ok(()),
            },
            MSG_DISABLE => {
                let arguments = Self::arguments(message)?;
                self.for_each_callback(|callback| {
                    let values = arguments.integers()?;
                    callback.disable(values[0], values[1], values[2], values[3] != 0)
                })
                // Original H does not recycle SomeArgs for this case.
            },
            MSG_SET_WINDOW_STATE => self.for_each_callback(|callback| {
                let values = message.scalars();
                let object = unsafe { message.original_object()? };
                let state = native_integer_client::int_value(object.as_ref().map(|value| &value.instance))?;
                callback.set_window_state(values.arg1, values.arg2, state)
            }),
            MSG_DISPLAY_READY => self.for_each_callback(|callback| callback.on_display_ready(message.scalars().arg1)),
            MSG_SHOW_IME_BUTTON => {
                let arguments = Self::arguments(message)?;
                let values = arguments.integers()?;
                let token = arguments.binder_arg1()?;
                self.handle_show_ime_button(values[0], token.as_ref(), values[1], values[2], values[3] != 0)
            },
            MSG_SHOW_RECENT_APPS => self.for_each_callback(|callback| callback.show_recent_apps(message.scalars().arg1 != 0)),
            MSG_HIDE_RECENT_APPS => self.for_each_callback(|callback| {
                let values = message.scalars();
                callback.hide_recent_apps(values.arg1 != 0, values.arg2 != 0)
            }),
            MSG_TOGGLE_RECENT_APPS => self.for_each_callback(|callback| callback.toggle_recent_apps()),
            MSG_PRELOAD_RECENT_APPS => self.for_each_callback(|callback| callback.preload_recent_apps()),
            MSG_CANCEL_PRELOAD_RECENT_APPS => self.for_each_callback(|callback| callback.cancel_preload_recent_apps()),
            MSG_APP_TRANSITION_PENDING => self.for_each_callback(|callback| {
                let values = message.scalars();
                callback.app_transition_pending(values.arg1, values.arg2 != 0)
            }),
            MSG_APP_TRANSITION_CANCELLED => self.for_each_callback(|callback| callback.app_transition_cancelled(message.scalars().arg1)),
            MSG_APP_TRANSITION_STARTING => {
                let arguments = Self::arguments(message)?;
                self.for_each_callback(|callback| {
                    let values = arguments.integers()?;
                    let times = arguments.transition_times()?;
                    callback.app_transition_starting(values[0], times[0], times[1], values[1] != 0)
                })
            },
            MSG_APP_TRANSITION_FINISHED => self.for_each_callback(|callback| callback.app_transition_finished(message.scalars().arg1)),
            MSG_SET_TOP_APP_HIDES_STATUS_BAR => self.for_each_callback(|callback| callback.set_top_app_hides_status_bar(message.scalars().arg1 != 0)),
            MSG_ROTATION_PROPOSAL => self.for_each_callback(|callback| {
                let values = message.scalars();
                callback.on_rotation_proposal(values.arg1, values.arg2 != 0)
            }),
            MSG_RECENTS_ANIMATION_STATE_CHANGED => self.for_each_callback(|callback| callback.on_recents_animation_state_changed(message.scalars().arg1 > 0)),
            MSG_SHOW_TRANSIENT | MSG_ABORT_TRANSIENT => {
                let arguments = Self::arguments(message)?;
                let values = arguments.integers()?;
                arguments.recycle()?;
                if message.scalars().what & MSG_MASK == MSG_SHOW_TRANSIENT {
                    self.for_each_callback(|callback| callback.show_transient(values[0], values[1], values[2] != 0))
                } else {
                    self.for_each_callback(|callback| callback.abort_transient(values[0], values[1]))
                }
            },
            // Original H's switch has no default action. Only implemented producers
            // above are exposed here; this does not install an incomplete IStatusBar stub.
            _ => Ok(()),
        }
    }
}

// Same original IStatusBar functions, generated from the full AOSP declaration.
// This adapter is only decoding/dispatch: it retains no second command state,
// does not publish a Binder early and never bypasses H's original Message path.
#[allow(non_snake_case)] // Original AIDL names; private implementation remains idiomatic Rust.
impl native_istatusbar_aidl::aidl::com::android::internal::statusbar::IStatusBar::IStatusBar for CommandQueue {
    fn setBiometicContextListener(&self, listener: Option<SpIBinder>) -> Result<(), CallbackFailure> {
        let _monitor = self.command_lock.lock();
        let object = listener.map(|value| MessageData::object(MessageValue::BiometricListener(value), &self.source));
        let message = self.obtain_message(MSG_SET_BIOMETRICS_LISTENER, 0, 0, object.as_ref())?;
        self.send_message(&message)
    }
    fn setUdfpsRefreshRateCallback(&self, callback: Option<SpIBinder>) -> Result<(), CallbackFailure> {
        let _monitor = self.command_lock.lock();
        let object = callback.map(|value| MessageData::object(MessageValue::UdfpsCallback(value), &self.source));
        let message = self.obtain_message(MSG_SET_UDFPS_REFRESH_RATE_CALLBACK, 0, 0, object.as_ref())?;
        self.send_message(&message)
    }
    fn onSystemBarAttributesChanged(&self, display: i32, appearance: i32,
        regions: Option<AppearanceRegions>, ime_color: bool, behavior: i32, requested: i32,
        package: Option<Vec<u16>>, letterboxes: Option<Letterboxes>) -> Result<(), CallbackFailure> {
        let _monitor = self.command_lock.lock();
        let args = SomeArgs::obtain();
        attributes::write(&args, &SystemBarAttributes { display, appearance, regions: regions.as_ref(),
            ime_color, behavior, requested, package: package.as_deref(), letterboxes: letterboxes.as_ref() })?;
        let object = args.message_object()?;
        let message = self.obtain_message(MSG_SYSTEM_BAR_CHANGED, 0, 0, Some(&object))?;
        self.send_message(&message)
    }
    fn setIcon(&self, slot: Option<Vec<u16>>, icon: Option<StatusBarIcon>) -> Result<(), CallbackFailure> {
        self.set_icon(slot, icon)
    }
    fn removeIcon(&self, slot: Option<Vec<u16>>) -> Result<(), CallbackFailure> { self.remove_icon(slot) }

    fn disable(&self, display: i32, first: i32, second: i32) -> Result<(), CallbackFailure> {
        self.disable_from_status_bar(display, first, second)
    }
    fn setImeWindowStatus(&self, display: i32, token: Option<SpIBinder>, visibility: i32,
        back_disposition: i32, show_switcher: bool) -> Result<(), CallbackFailure> {
        self.set_ime_window_status(display, token.as_ref(), visibility, back_disposition, show_switcher)
    }
    fn setWindowState(&self, display: i32, window: i32, state: i32) -> Result<(), CallbackFailure> {
        self.set_window_state(display, window, state)
    }
    fn showRecentApps(&self, from_alt_tab: bool) -> Result<(), CallbackFailure> {
        self.show_recent_apps(from_alt_tab)
    }
    fn hideRecentApps(&self, from_alt_tab: bool, from_home: bool) -> Result<(), CallbackFailure> {
        self.hide_recent_apps(from_alt_tab, from_home)
    }
    fn toggleRecentApps(&self) -> Result<(), CallbackFailure> { self.toggle_recent_apps() }
    fn preloadRecentApps(&self) -> Result<(), CallbackFailure> { self.preload_recent_apps() }
    fn cancelPreloadRecentApps(&self) -> Result<(), CallbackFailure> { self.cancel_preload_recent_apps() }
    fn appTransitionPending(&self, display: i32) -> Result<(), CallbackFailure> {
        self.app_transition_pending(display, false)
    }
    fn appTransitionCancelled(&self, display: i32) -> Result<(), CallbackFailure> {
        self.app_transition_cancelled(display)
    }
    fn appTransitionStarting(&self, display: i32, start_time: i64, duration: i64) -> Result<(), CallbackFailure> {
        self.app_transition_starting(display, start_time, duration, false)
    }
    fn appTransitionFinished(&self, display: i32) -> Result<(), CallbackFailure> {
        self.app_transition_finished(display)
    }
    fn setTopAppHidesStatusBar(&self, hides: bool) -> Result<(), CallbackFailure> {
        self.set_top_app_hides_status_bar(hides)
    }
    fn onProposedRotationChanged(&self, rotation: i32, valid: bool) -> Result<(), CallbackFailure> {
        self.on_proposed_rotation_changed(rotation, valid)
    }
    fn onDisplayReady(&self, display: i32) -> Result<(), CallbackFailure> { self.on_display_ready(display) }
    fn onRecentsAnimationStateChanged(&self, running: bool) -> Result<(), CallbackFailure> {
        self.on_recents_animation_state_changed(running)
    }
    fn showTransient(&self, display: i32, types: i32, gesture: bool) -> Result<(), CallbackFailure> {
        self.show_transient(display, types, gesture)
    }
    fn abortTransient(&self, display: i32, types: i32) -> Result<(), CallbackFailure> {
        self.abort_transient(display, types)
    }
}

static MESSAGE_DATA_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
