// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/inputmethod/InputMethodManager.java
// Copyright (C) 2007-2008 The Android Open Source Project

//! The original display-scoped InputMethodManager, folded once into Framework.
//! This is the constructor/registration and process class state, not an IMMS
//! authority or a replacement input method. Its real client/connection objects
//! remain paired with the original Binder receivers in this same package.
#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

#[cfg(native_framework_libcore)]
use crate::native_process_uid;
// This original class's service field is compiled exactly once, in the same
// owner internal crate shared with ImeTracing. Do not also compile it as a mod.
#[allow(unused_imports)] // Some consumers are feature/test gated.
#[cfg(native_framework_libcore)]
use crate::native_system_properties;
use native_utf16::EncodeUtf16 as _;
use crate::native_input_method_manager_global_invoker as global_invoker;
mod client;
mod base_input_connection;
pub(crate) use base_input_connection::dispatch_default_editor_action;
pub(crate) use base_input_connection::{mark_composing_region, query_editable, validate_text_query};
pub use base_input_connection::{
    commit_editable, delete_code_points_editable, delete_surrounding_editable, get_composing_span_start,
    get_composing_span_end, remove_composing_spans, set_composing_editable, set_editable_selection,
    ComposingSpans,
};
mod remote_input_connection;
mod focus;
mod input_dispatch;
pub use input_dispatch::FinishedInputEvent;
mod message_handler;
mod binding_state;
mod sdk_queries;
pub use native_input_method_manager_client::InputMethodManager as InputMethodManagerSdkReference;

use binder::{SpIBinder, Strong};
use native_handler_runtime::{CallbackFailure, Handler, Looper, MessageQueue};
use crate::native_input_method_manager_interface::IInputMethodManager;
use once_cell::sync::OnceCell;
use parking_lot::ReentrantMutex;
use std::sync::{Arc, Mutex, Weak, atomic::{AtomicBool, AtomicI32, Ordering}};

use client::InputMethodClient;
use base_input_connection::BaseInputConnection;
use remote_input_connection::RemoteInputConnection;

static CLASS_MONITOR: ReentrantMutex<()> = ReentrantMutex::new(());
static INSTANCE_MAP: Mutex<Vec<(i32, Arc<Instance>)>> = Mutex::new(Vec::new());
static DEFAULT_INSTANCE: Mutex<Option<Arc<Instance>>> = Mutex::new(None);
static OPTIMIZE_NONEDITABLE_VIEWS: OnceCell<bool> = OnceCell::new();
// Original class field, updated at every actual forContext resource read, even
// when its display's instance is already cached. No Context-local policy copy.
static PREVENT_IME_STARTUP_UNLESS_TEXT_EDITOR: AtomicBool = AtomicBool::new(false);

// The original sInstanceMap/sInstance strong object reference includes the
// instance's two Binder members. Native inward bindings are weak, so this same
// published class reference roots those exact members alongside their IMM.
// It is constructed only after addClient returns normally, never as a failed
// construction cache or a second registry. Escaping Binders independently root
// the whole IMM when registration fails after an actual Binder has escaped.
struct Instance {
    _owner: Arc<InputMethodManager>,
    _client: SpIBinder,
    _fallback: SpIBinder,
    // The original class reference roots its original lazy mReceiver member.
    // Its identity slot remains ResultReceiver's; this is only the same Native
    // class envelope's strong member root, not an independent Binder cache.
    result_receiver_member: Mutex<Option<SpIBinder>>,
}

fn initialize_class() -> Result<(), CallbackFailure> {
    // Preserve the original class-field sampling point instead of re-reading
    // this property on every focus transition, or making an IMM-local default.
    OPTIMIZE_NONEDITABLE_VIEWS.get_or_try_init(|| {
        native_system_properties::get_boolean("debug.imm.optimize_noneditable_views", true)
            .map_err(CallbackFailure::new)
    })?;
    Ok(())
}

/// One actual IMM per display, with the same permanent original sInstanceMap.
/// Final fields are assigned once during its private constructor. The inward
/// client/connection bindings do not retain their own enclosing allocation;
/// each escaping Binder receiver must retain this whole actual owner.
pub struct InputMethodManager {
    same: Weak<InputMethodManager>,
    // Java field initializers precede the constructor body and its H assignment.
    // Original member retained for its later back-dispatch consumer.
    #[allow(dead_code)]
    ime_dispatcher: Arc<crate::native_ime_on_back_invoked_dispatcher::ImeOnBackInvokedDispatcher>,
    client: InputMethodClient,
    service: OnceCell<Strong<dyn IInputMethodManager>>,
    main_queue: OnceCell<Option<MessageQueue>>,
    handler: OnceCell<Handler>,
    display_id: AtomicI32,
    fallback_input_connection: OnceCell<Arc<RemoteInputConnection>>,
    // The original H object monitor, independent of short Rust field guards.
    h_monitor: ReentrantMutex<()>,
    fields: Mutex<Fields>,
}

// Preserve the original constructor fields and nullable roots. Registration
// does not replay focus/editor events; their real later consumers remain unpaired.
#[allow(dead_code)]
pub(in crate::native_input_method_manager) struct Fields {
    pub(in crate::native_input_method_manager) active: bool,
    pub(in crate::native_input_method_manager) restart_on_next_window_focus: bool,
    pub(in crate::native_input_method_manager) fullscreen_mode: bool,
    pub(in crate::native_input_method_manager) served_view: Option<crate::native_view::ViewReference>,
    pub(in crate::native_input_method_manager) next_served_view: Option<crate::native_view::ViewReference>,
    // Opaque whole-object lease for the original EditorInfo. Its allocator
    // and typed field reader belong to the later editor producer, not addClient.
    pub(in crate::native_input_method_manager) current_editor_info: Option<Arc<crate::native_editor_info::EditorInfo>>,
    pub(in crate::native_input_method_manager) completions: Option<native_application_abi::SharedReference>,
    pub(in crate::native_input_method_manager) served_connecting: bool,
    pub(in crate::native_input_method_manager) served_input_connection: Option<Arc<RemoteInputConnection>>,
    pub(in crate::native_input_method_manager) served_input_connection_handler: Option<Handler>,
    pub(in crate::native_input_method_manager) cursor_selection: [i32; 2],
    pub(in crate::native_input_method_manager) initial_selection: [i32; 2],
    pub(in crate::native_input_method_manager) cursor_candidates: [i32; 2],
    pub(in crate::native_input_method_manager) cursor_rect: crate::native_rect::Rect,
    pub(in crate::native_input_method_manager) cursor_anchor_info: Option<native_application_abi::SharedReference>,
    pub(in crate::native_input_method_manager) previous_view_focus_parameters: Option<focus::ViewFocusParameters>,
    pub(in crate::native_input_method_manager) virtual_display_to_screen_matrix: Option<native_application_abi::SharedReference>,
    pub(in crate::native_input_method_manager) request_update_cursor_anchor_info_monitor_mode: i32,
    pub(in crate::native_input_method_manager) cur_bind_state: Option<Arc<binding_state::BindState>>,
    pub(in crate::native_input_method_manager) cur_channel: Option<Arc<crate::native_framework_input_channel::InputChannel>>,
    cur_sender: Option<Arc<crate::native_input_event_receiver::InputEventSender>>,
    pending_events: std::collections::BTreeMap<i32, Arc<input_dispatch::PendingEvent>>,
    pub(in crate::native_input_method_manager) accessibility_sessions: Vec<(i32, Arc<binding_state::AccessibilitySessionInvoker>)>,
    pub(in crate::native_input_method_manager) cur_root_view: Option<Arc<dyn InputMethodRoot>>,
    pub(in crate::native_input_method_manager) cur_root_view_window_focused: bool,
    pub(in crate::native_input_method_manager) ime_insets_consumer: Option<Arc<dyn ImeConsumer>>,
}

/// The actual ImeInsetsSourceConsumer object retained in mImeInsetsConsumer.
/// This same-object facet breaks only the Rust import cycle; it owns no copy
/// of the consumer's animation/control fields or its enclosing Root lifetime.
pub trait ImeConsumer: std::any::Any + Send + Sync {
    /// Original object identity, independent of an outward rooted lease wrapper.
    fn same_consumer(&self, other: &dyn ImeConsumer) -> bool;
    /// Same object's downcast identity; not an APP ABI or replacement consumer registry.
    fn as_any(&self) -> &dyn std::any::Any;
    /// Original onShowRequested reads only animation state and commits its pending flag.
    /// The actual object must support the original IMM caller, including any-thread show.
    fn on_show_requested(&self);
}

/// The original virtual reads of the same current ViewRoot, not another Root,
/// a configuration projection or a default implementation. Concrete Root
/// publication must provide its whole owner/Activity lease to this member.
pub trait InputMethodRoot: crate::native_ime_on_back_invoked_dispatcher::RootDispatcher {
    /// Same actual Root allocation, for original == comparisons with View's root.
    fn root_reference(&self) -> crate::native_view_root_impl::ViewRootReference;
    /// Original getView reads the live nullable root View from this same hierarchy.
    fn root_view(&self) -> Result<Option<crate::native_view::ViewReference>, CallbackFailure>;
    /// Original ViewRootImpl.getWindowToken reads the same AttachInfo's IWindow
    /// token, even when the root View is detached; not the Activity/app token.
    fn window_token(&self) -> SpIBinder;
    /// Original mContext.getApplicationInfo().targetSdkVersion read.
    /// # Safety
    /// Invoke on the same Root/Context's original component owner, retaining its
    /// complete allocation and code lease through the virtual getter and failure release.
    unsafe fn application_target_sdk(&self) -> Result<i32, CallbackFailure>;
    /// Same actual Root mLastClickToolType, populated only by actual input.
    fn last_click_tool_type(&self) -> i32;
}

impl crate::native_ime_on_back_invoked_dispatcher::ReceivingDispatcher for InputMethodManager {
    fn retain_result_receiver_member(&self, receiver: SpIBinder) {
        let instance = INSTANCE_MAP.lock().unwrap_or_else(|e| e.into_inner()).iter()
            .find(|(_, instance)| std::ptr::eq(instance._owner.as_ref(), self)).map(|(_, instance)| instance.clone())
            .expect("actual focus Parcel writer uses a published original IMM class instance");
        let previous = instance.result_receiver_member.lock().unwrap_or_else(|e| e.into_inner()).replace(receiver);
        drop(previous);
    }
    unsafe fn receiving_dispatcher(&self)
        -> Result<Option<Arc<dyn crate::native_ime_on_back_invoked_dispatcher::WindowDispatcher>>,
            CallbackFailure> {
        let _monitor = self.h_monitor.lock();
        let root = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .cur_root_view.clone();
        // No field guard crosses the virtual getter. The promoted same Root
        // lease covers the complete call and its returned dispatcher lease.
        match root { Some(root) => root.on_back_invoked_dispatcher(), None => Ok(None) }
    }
}

impl InputMethodManager {
    /// Original registerImeConsumer: null check precedes the same mH monitor.
    /// The supplied outward lease retains the actual consumer/Controller/Root image.
    pub fn register_ime_consumer(&self, consumer: Option<Arc<dyn ImeConsumer>>)
        -> Result<(), CallbackFailure> {
        let consumer = consumer.ok_or_else(|| native_throwable_sdk::illegal_state_message(Some(
            &"ImeInsetsSourceConsumer cannot be null.".to_utf16_vec())))?;
        let _monitor = self.h_monitor.lock();
        let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .ime_insets_consumer.replace(consumer);
        drop(previous);
        Ok(())
    }
    /// Original identity-only unregister, not unconditional clearing or a new readiness gate.
    pub fn unregister_ime_consumer(&self, consumer: Option<&dyn ImeConsumer>)
        -> Result<(), CallbackFailure> {
        let consumer = consumer.ok_or_else(|| native_throwable_sdk::illegal_state_message(Some(
            &"ImeInsetsSourceConsumer cannot be null.".to_utf16_vec())))?;
        let _monitor = self.h_monitor.lock();
        let current = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .ime_insets_consumer.clone();
        let previous = if current.as_ref().map_or(false, |current| current.same_consumer(consumer)) {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .ime_insets_consumer.take()
        } else { None };
        drop(previous);
        Ok(())
    }
    /// Original reportPerceptible has no mH monitor, readiness or token precheck.
    pub fn report_perceptible(&self, window: Option<SpIBinder>, perceptible: bool)
        -> Result<(), CallbackFailure> {
        global_invoker::report_perceptible(window, perceptible)
    }
    /// Original same mH monitor encloses getService and local/oneway invocation.
    pub fn remove_ime_surface(&self, window: Option<SpIBinder>) -> Result<(), CallbackFailure> {
        let _monitor = self.h_monitor.lock();
        global_invoker::remove_ime_surface_from_window(window)
    }
    /// Public getInputMethodList uses the process user, not Binder's calling user.
    pub fn input_method_list(&self)
        -> Result<Option<Vec<Option<Arc<crate::native_input_method_info::InputMethodInfo>>>>, CallbackFailure> {
        global_invoker::input_method_list(native_process_uid::my_uid() / 100000, 0)
    }
    /// Original process-user enabled-list query. No new IMM or local list cache is created.
    pub fn enabled_input_method_list(&self)
        -> Result<Option<Vec<Option<Arc<crate::native_input_method_info::InputMethodInfo>>>>, CallbackFailure> {
        global_invoker::enabled_input_method_list(native_process_uid::my_uid() / 100000)
    }
    /// Original nullable current subtype, without substituting an enabled/selected snapshot.
    pub fn current_input_method_subtype(&self)
        -> Result<Option<Arc<crate::native_input_method_subtype::InputMethodSubtype>>, CallbackFailure> {
        global_invoker::current_input_method_subtype(native_process_uid::my_uid() / 100000)
    }
    /// Original additional-subtype setter, including nullable wire values and process user.
    pub fn set_additional_input_method_subtypes(&self, id: Option<&[u16]>,
        values: Option<&[Option<Arc<crate::native_input_method_subtype::InputMethodSubtype>>]>)
        -> Result<(), CallbackFailure> {
        global_invoker::set_additional_input_method_subtypes(id, values,
            native_process_uid::my_uid() / 100000)
    }
    /// Reads getId on this same nullable Info before invoking the original shared service.
    pub fn enabled_input_method_subtype_list(&self,
        info: Option<&crate::native_input_method_info::InputMethodInfo>, implicit: bool)
        -> Result<Option<Vec<Option<Arc<crate::native_input_method_subtype::InputMethodSubtype>>>>, CallbackFailure> {
        let id = info.and_then(crate::native_input_method_info::InputMethodInfo::id_utf16);
        global_invoker::enabled_input_method_subtype_list(id.as_deref(), implicit,
            native_process_uid::my_uid() / 100000)
    }
    /// Original local shortcut algorithm: stable system-first order, then Info.getSubtypeAt
    /// with the enabled-list SIZE (not its elements). The first voice entry is the sole result.
    pub fn shortcut_input_methods_and_subtypes(&self)
        -> Result<Vec<(Arc<crate::native_input_method_info::InputMethodInfo>,
            Vec<Option<Arc<crate::native_input_method_subtype::InputMethodSubtype>>>)>, CallbackFailure> {
        let mut enabled = self.enabled_input_method_list()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // Java Comparator only dereferences an entry when sort actually compares it. A
        // one-element null list therefore reaches the later getEnabled.../getSubtypeAt path.
        // This insertion sort retains stability without turning comparator errors into order.
        for index in 1..enabled.len() {
            let mut at = index;
            while at > 0 {
                let right = enabled[at].as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let left = enabled[at - 1].as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if i32::from(!right.is_system()) >= i32::from(!left.is_system()) { break; }
                enabled.swap(at, at - 1); at -= 1;
            }
        }
        for info in enabled {
            let subtypes = self.enabled_input_method_subtype_list(info.as_deref(), true)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            for index in 0..subtypes.len() {
                let same = info.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let subtype = same.subtype_at(index as i32)?;
                let subtype = subtype.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if subtype.mode().iter().copied().eq("voice".encode_utf16()) {
                    return Ok(vec![(Arc::clone(same), vec![Some(subtype)])]);
                }
            }
        }
        Ok(Vec::new())
    }
    /// Original Context service construction. Class initialization precedes the
    /// supplied exact Context display/Looper/Resources expression sequence.
    pub fn for_context_reference(prepare: impl FnOnce()
        -> Result<(i32, Option<MessageQueue>, bool), CallbackFailure>)
        -> Result<crate::native_input_method_manager_reference::InputMethodManagerReference,
            CallbackFailure> {
        initialize_class()?;
        let (display_id, queue, prevent_startup) = prepare()?;
        PREVENT_IME_STARTUP_UNLESS_TEXT_EDITOR.store(prevent_startup, Ordering::Relaxed);
        let instance = Self::for_context_internal(display_id, queue)?;
        // Only the original completed/registered same cached Instance is
        // erased, not IMM fields, an independent map or a newly allocated facade.
        Ok(unsafe { crate::native_input_method_manager_reference::InputMethodManagerReference
            ::from_original_instance(instance) })
    }

    /// Borrows back the exact cached instance owned by this original class.
    /// The leaf's adoption contract excludes foreign objects; this downcast is
    /// an internal type invariant, not an Android service/availability branch.
    pub fn from_reference(reference:
        &crate::native_input_method_manager_reference::InputMethodManagerReference) -> Arc<Self> {
        reference.original_instance().downcast_ref::<Instance>()
            .expect("IMM leaf lease is the same original cached Instance")._owner.clone()
    }
    /// The original Context-cached complete Instance, exposed only through its Android SDK.
    pub fn sdk_reference(reference:
        &crate::native_input_method_manager_reference::InputMethodManagerReference) -> InputMethodManagerSdkReference {
        sdk_queries::reference(reference)
    }

    /// Same original final DelegateImpl facet, with its outer IMM strongly
    /// retained. It owns no focus fields independently of this IMM allocation.
    pub fn get_delegate(self: &Arc<Self>) -> Arc<Self> { self.clone() }

    /// WMG's original default-display side effect, before openSession lookup.
    /// This does not substitute availability/readiness for an actual addClient.
    pub fn ensure_default_instance_for_default_display_if_necessary()
        -> Result<(), CallbackFailure> {
        initialize_class()?;
        // The original Looper argument is evaluated even on the instance hit.
        let queue = Looper::main_queue();
        Self::for_context_internal(0, queue).map(|_| ())
    }

    fn for_context_internal(display_id: i32, queue: Option<MessageQueue>)
        -> Result<Arc<Instance>, CallbackFailure> {
        let _monitor = CLASS_MONITOR.lock();
        let current = INSTANCE_MAP.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter().find(|(id, _)| *id == display_id).map(|(_, value)| Arc::clone(value));
        if let Some(current) = current { return Ok(current); }
        let instance = Self::create_real_instance(display_id, queue)?;
        if display_id == 0 {
            let mut field = DEFAULT_INSTANCE.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if field.is_none() { *field = Some(Arc::clone(&instance)); }
        }
        // SparseArray's sorted display keys, after sInstance publication. No
        // failed constructor/registration is inserted and no side effect above
        // is rolled back on an original failure.
        let previous = {
            let mut map = INSTANCE_MAP.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match map.binary_search_by_key(&display_id, |(id, _)| *id) {
                Ok(index) => Some(std::mem::replace(&mut map[index].1, Arc::clone(&instance))),
                Err(index) => { map.insert(index, (display_id, Arc::clone(&instance))); None },
            }
        };
        drop(previous);
        Ok(instance)
    }

    fn create_real_instance(display_id: i32, queue: Option<MessageQueue>)
        -> Result<Arc<Instance>, CallbackFailure> {
        let service = global_invoker::get_service()?.ok_or_else(||
            native_throwable_sdk::illegal_state_message(Some(&
                "IInputMethodManager is not available".to_utf16_vec())))?;
        let imm = Self::new(service, display_id, queue)?;
        let (client, fallback) = {
            let _identity = native_binder_process::BinderCallingIdentity::clear();
            // Argument evaluation follows the original mClient then fallback
            // order. Returned Binder leases retain this same IMM allocation,
            // including a partial remote registration followed by failure.
            let client = imm.client.binder_for_owner(&imm)?;
            let fallback = imm.fallback_input_connection.get()
                .expect("constructor-assigned fallback connection").binder_for_owner(&imm)?;
            global_invoker::add_client(client.clone(), fallback.clone(), display_id)?;
            (client, fallback)
        };
        // Restore identity before returning, and publish neither class field
        // until registration completed. Keep the same two members between
        // successful return and the original class publication point.
        Ok(Arc::new(Instance { _owner: imm, _client: client, _fallback: fallback,
            result_receiver_member: Mutex::new(None) }))
    }

    fn new(service: Strong<dyn IInputMethodManager>, display_id: i32,
        queue: Option<MessageQueue>) -> Result<Arc<Self>, CallbackFailure> {
        // mImeDispatcher's field initializer evaluates Handler.getMain first,
        // not a newly allocated per-IMM Handler or the later mH.
        // This original private class read is a same-Framework Rust call.
        // Do not add the queue owner to the APP-visible stateless Handler
        // platform facade (which would statically copy its class/TLS state).
        let main_handler = match crate::native_handler_runtime_owner::main_handler_class_reference() {
            Some(reference) => unsafe { Handler::from_owned_native_handle(reference) },
            None => Handler::new_on_queue(None)?,
        };
        let imm = Arc::new_cyclic(|owner| Self {
            same: owner.clone(),
            ime_dispatcher: Arc::new(crate::native_ime_on_back_invoked_dispatcher::ImeOnBackInvokedDispatcher
                ::new(main_handler, owner.clone() as Weak<dyn
                    crate::native_ime_on_back_invoked_dispatcher::ReceivingDispatcher>)),
            client: InputMethodClient::new_inward(owner.clone()),
            service: OnceCell::new(), main_queue: OnceCell::new(),
            handler: OnceCell::new(), display_id: AtomicI32::new(0),
            fallback_input_connection: OnceCell::new(),
            h_monitor: ReentrantMutex::new(()),
            fields: Mutex::new(Fields { active: false,
                restart_on_next_window_focus: true, fullscreen_mode: false,
                served_view: None, next_served_view: None, current_editor_info: None,
                completions: None, served_connecting: false, served_input_connection: None,
                served_input_connection_handler: None, cursor_selection: [-1; 2],
                initial_selection: [-1; 2], cursor_candidates: [-1; 2],
                cursor_rect: crate::native_rect::Rect::default(), cursor_anchor_info: None,
                previous_view_focus_parameters: None,
                virtual_display_to_screen_matrix: None,
                request_update_cursor_anchor_info_monitor_mode: 0,
                cur_bind_state: None,
                cur_channel: None, cur_sender: None, pending_events: Default::default(),
                accessibility_sessions: Vec::new(),
                cur_root_view: None, cur_root_view_window_focused: false,
                ime_insets_consumer: None }),
        });
        assert!(imm.service.set(service).is_ok(), "single final mService assignment");
        assert!(imm.main_queue.set(queue.clone()).is_ok(), "single final mMainLooper assignment");
        let queue = queue.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let dispatch = Arc::new(message_handler::Dispatcher { owner: Arc::downgrade(&imm) });
        let handler = unsafe { Handler::from_owned_native_handle(
            crate::native_handler_runtime_owner::new_rust_message_handler_on_owned_queue(
                queue.clone().into_owned_native_handle(), true, dispatch)) };
        assert!(imm.handler.set(handler).is_ok(), "single final mH assignment");
        imm.display_id.store(display_id, Ordering::Relaxed);
        let input_connection = Arc::new(BaseInputConnection::new_inward(&imm, false));
        let fallback = RemoteInputConnection::new(imm.main_queue.get().unwrap().clone(), input_connection, &imm, None)?;
        assert!(imm.fallback_input_connection.set(fallback).is_ok(),
            "single final fallback connection assignment");
        Ok(imm)
    }

    // Original H is retained; the future client message receiver remains unpaired.
    #[allow(dead_code)]
    pub(in crate::native_input_method_manager) fn handler(&self) -> &Handler {
        self.handler.get().expect("published IMM has its actual H")
    }

    // The resident member stays inward; each original Message target escaping
    // mClient carries its actual enclosing IMM to dispatch/recycle/failed post.
    pub(in crate::native_input_method_manager) fn outward_handler(self: &Arc<Self>) -> Handler {
        let source = native_application_abi::SourceLease::Rust(self.clone());
        unsafe { Handler::from_owned_native_handle(crate::native_handler_runtime_owner::handler_with_source_lease(
            self.handler().clone().into_owned_native_handle(), source)) }
    }

    /// The original immutable mDisplayId; no registry or service re-query.
    pub fn display_id(&self) -> i32 { self.display_id.load(Ordering::Relaxed) }

    // Later IMM calls must reuse this same published member, not create a token.
    #[allow(dead_code)]
    pub(in crate::native_input_method_manager) fn client_binder(self: &Arc<Self>) -> Result<SpIBinder, CallbackFailure> {
        self.client.binder_for_owner(self)
    }
}
