// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original ListenerInfo fields own their actual callback data. Captured owners
//! are accepted only for invocation or a real escaping queue reference.
use crate::native_view::{item_listener_abi as abi, View, ViewObject};
use native_application_abi::{Reference, SharedReference, SourceLease};
use native_handler_runtime::CallbackFailure;
use crate::native_handler_runtime_owner::OwnerLocalValue;
use std::{ffi::c_void, sync::{Arc, Weak}};

/// Same original OnClickListener object. Invocation is only on the View owner.
pub trait OnClickListener: Send + Sync {
    /// Complete independent callback source, never an empty-path projection.
    fn source_root(&self) -> Result<Option<Reference>, CallbackFailure> { Err(unpaired_source()) }
    /// # Safety
    /// Caller holds the original complete receiver/source on its MAIN owner.
    unsafe fn on_click(&self, view: &crate::native_view::ViewReference) -> Result<(), CallbackFailure>;
}
pub trait OnLongClickListener:Send+Sync{
    /// Original Java default method returns true; actual Framework overrides may
    /// replace this on the SAME listener. APP override-table support is unselected.
    /// # Safety
    /// Same original listener and View source through RETURN.
    unsafe fn on_long_click_use_default_haptic_feedback(&self, _view:&crate::native_view::ViewReference) -> Result<bool,CallbackFailure> { Ok(true) }
    /// Complete independent source of this actual callback.
    fn source_root(&self)->Result<Option<Reference>,CallbackFailure>{Err(unpaired_source())}
    /// # Safety
    /// Same actual MAIN receiver and independently rooted listener captures.
    unsafe fn on_long_click(&self,view:&crate::native_view::ViewReference)->Result<bool,CallbackFailure>;
}
/// Original ListenerInfo.mOnTouchListener. This field is not a substitute
/// implementation of dispatchTouchEvent or GestureDetector.onTouchEvent.
pub trait OnTouchListener:Send+Sync{
    /// # Safety
    /// Actual MAIN View and borrowed event. The implementation accepts its exact
    /// selected listener/captures at this callback boundary and keeps them to RETURN.
    unsafe fn on_touch(&self,view:&crate::native_view::ViewReference,event:&crate::native_motion_event::MotionEvent)->Result<bool,CallbackFailure>;
}

pub(crate) unsafe fn bind_touch_listener(input: Option<&abi::TouchListener>)
    -> Result<Option<Arc<dyn OnTouchListener>>, CallbackFailure> {
    input.map(|input| Foreign::new_touch(input).map(|listener| listener as Arc<dyn OnTouchListener>)).transpose()
}

fn unpaired_source() -> CallbackFailure {
    crate::native_view::construction::unpaired("actual listener has no paired independent source issuer")
}

struct Local {
    instance: Reference,
    invoke: Option<unsafe extern "C" fn(*const c_void, &crate::native_view::object_abi::Object, bool) -> *mut c_void>,
    touch: Option<abi::TouchInvoke>,
    long_click:Option<unsafe extern "C" fn(*const c_void,&crate::native_view::object_abi::Object,*mut bool)->*mut c_void>,
    apply_insets: Option<unsafe extern "C" fn(
        *const c_void,
        &crate::native_view::object_abi::Object,
        Option<&super::object_abi::WindowInsetsValue>,
        *mut bool,
        *mut super::object_abi::WindowInsetsValue,
    ) -> *mut c_void>,
}
// Only the resident listener constructor can select this branch. The
// callback instance is a synchronized owner receipt, with its UI use confined
// to the View dispatch path.
struct Resident(Local);
unsafe impl Send for Resident {}
unsafe impl Sync for Resident {}
// These are immutable constructor captures, not a mutable Android field owner.
struct Captures {
    view: Option<Weak<View>>,
    component: Option<Arc<dyn crate::native_view::ComponentFieldSource>>,
}
impl Captures {
    fn is_empty(&self) -> bool { self.view.is_none() && self.component.is_none() }
}
struct Foreign {
    captures: Captures,
    local:Storage,
}
enum Storage {
    Owner(OwnerLocalValue<Local>),
    Resident(Arc<Resident>),
}

impl Storage {
    fn local(value: Local) -> Result<Self, CallbackFailure> {
        OwnerLocalValue::bind(value, None).map(Self::Owner)
            .map_err(|_| CallbackFailure::new(native_handler_runtime::LooperError::WrongThread))
    }

    fn with<R>(&self, call: impl FnOnce(&Local) -> Result<R, CallbackFailure>) -> Result<R, CallbackFailure> {
        match self {
            Self::Owner(local) => local.with(call).map_err(CallbackFailure::new)?,
            Self::Resident(resident) => call(&resident.0),
        }
    }

    fn hold(&self, source: Option<Arc<Sources>>) -> Result<RetainedListener, CallbackFailure> {
        match self {
            Self::Owner(local) => match source {
                Some(source) => Ok(RetainedListener::WithSource {
                    _lease: local.release_fence(SourceLease::Rust(source)).map_err(CallbackFailure::new)?,
                }),
                None => Ok(RetainedListener::Owner { _lease: local.clone() }),
            },
            Self::Resident(local) => Ok(RetainedListener::Resident { _lease: local.clone() }),
        }
    }
}

enum RetainedListener {
    Owner { _lease: OwnerLocalValue<Local> },
    WithSource { _lease: OwnerLocalValue<OwnerLocalValue<Local>> },
    Resident { _lease: Arc<Resident> },
}

struct Root {
    _listener: RetainedListener,
    _sources: Option<Arc<Sources>>,
}

// The listener's original View/component roots survive its owner-local release.
// Immutable resident metadata may be retained directly.
#[derive(Default)]
struct Sources { _view: Option<crate::native_view::ViewReference>, _component: Option<SharedReference> }
// API: M:android.view.View#setOnClickListener(android.view.View.OnClickListener), M:android.view.View#setOnFocusChangeListener(android.view.View.OnFocusChangeListener), M:android.view.View#setOnTouchListener(android.view.View.OnTouchListener), M:android.view.View#setOnLongClickListener(android.view.View.OnLongClickListener)
unsafe extern "C" fn retain_root(data: *const c_void) { Arc::increment_strong_count(data.cast::<Root>()); }
// API: M:android.view.View#setOnClickListener(android.view.View.OnClickListener), M:android.view.View#setOnFocusChangeListener(android.view.View.OnFocusChangeListener), M:android.view.View#setOnTouchListener(android.view.View.OnTouchListener), M:android.view.View#setOnLongClickListener(android.view.View.OnLongClickListener)
unsafe extern "C" fn release_root(data: *const c_void) { drop(Arc::from_raw(data.cast::<Root>())); }
impl Foreign {
    unsafe fn captures(view:*const crate::native_view::object_abi::Weak,activity:*const Reference)
        ->Result<Captures,CallbackFailure>{
        let view=view.as_ref().map(|view|crate::native_view::object_owner::weak_view(view.object.as_reference())).transpose()?;
        let component=activity.as_ref().map(|activity|crate::native_view::object_owner::component_backedge(activity)).transpose()?;
        Ok(Captures{view,component})
    }
    unsafe fn new(input: &abi::Listener) -> Result<Arc<Self>, CallbackFailure> {
        if input.instance.as_ptr().is_null() { return Err(native_throwable_sdk::null_pointer_failure()); }
        let captures=Self::captures(input.enclosing,input.enclosing_activity)?;
        let local=Local{
            instance: input.instance.clone(), invoke: Some(input.invoke),touch:None,long_click:None, apply_insets: None,
        };
        let local=if input.resident{Storage::Resident(Arc::new(Resident(local)))}
            else { Storage::local(local)? };
        Ok(Arc::new(Self {captures,local}))
    }
    unsafe fn new_touch(input:&abi::TouchListener)->Result<Arc<Self>,CallbackFailure>{
        if input.instance.as_ptr().is_null(){return Err(native_throwable_sdk::null_pointer_failure());}
        let captures=Self::captures(input.enclosing,std::ptr::null())?;
        Ok(Arc::new(Self{captures,local:Storage::local(Local {
            instance:input.instance.clone(),invoke:None,touch:Some(input.invoke),long_click:None,apply_insets:None})?}))
    }
    unsafe fn new_long_click(input:&abi::LongClickListener)->Result<Arc<Self>,CallbackFailure>{
        if input.instance.as_ptr().is_null(){return Err(native_throwable_sdk::null_pointer_failure());}
        let captures=Self::captures(input.enclosing,input.enclosing_activity)?;
        Ok(Arc::new(Self{captures,local:Storage::local(Local {
            instance:input.instance.clone(),invoke:None,touch:None,long_click:Some(input.invoke),apply_insets:None})?}))
    }
    unsafe fn new_apply_insets(input: &abi::ApplyWindowInsetsListener) -> Result<Arc<Self>, CallbackFailure> {
        if input.instance.as_ptr().is_null() { return Err(native_throwable_sdk::null_pointer_failure()); }
        let captures = Self::captures(input.enclosing, input.enclosing_activity)?;
        let local = Local {
            instance: input.instance.clone(),
            invoke: None,
            touch: None,
            long_click: None,
            apply_insets: Some(input.invoke),
        };
        let local = if input.resident {
            Storage::Resident(Arc::new(Resident(local)))
        } else {
            Storage::local(local)?
        };
        Ok(Arc::new(Self { captures, local }))
    }

    fn independent_root(&self) -> Result<Option<Reference>, CallbackFailure> {
        if self.captures.is_empty(){return Ok(None);}
        let mut sources=Sources::default();
        if let Some(view)=&self.captures.view {
            let view=view.upgrade().ok_or_else(||CallbackFailure::new(crate::native_view::ReleasedViewAllocation))?;
            sources._view=Some(view.reference()?);
        }
        if let Some(component) = &self.captures.component {
            sources._component = component.root_independent()?.map(|source| {
                // Component roots contain resident retirement metadata for local data.
                unsafe { SharedReference::from_owned(source) }
            });
        }
        let sources=Arc::new(sources);
        self.root(Some(sources)).map(Some)
    }

    fn root(&self, sources: Option<Arc<Sources>>) -> Result<Reference, CallbackFailure> {
        let listener = self.local.hold(sources.clone())?;
        let root = Arc::new(Root { _listener: listener, _sources: sources });
        Ok(unsafe { Reference::from_raw_parts(Arc::into_raw(root).cast(), retain_root, release_root) })
    }

    unsafe fn call(&self, view: &crate::native_view::ViewReference, focused: bool) -> Result<(), CallbackFailure> {
        let receiver = crate::native_view::object_owner::result(view.clone());
        self.local.with(|local| {
            let failure = (local.invoke.expect("actual click/focus method"))(
                local.instance.as_ptr(), &receiver, focused,
            );
            if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        })
    }
}

impl OnTouchListener for Foreign {
    unsafe fn on_touch(&self, view: &crate::native_view::ViewReference,
        event: &crate::native_motion_event::MotionEvent) -> Result<bool, CallbackFailure> {
        // A queued gesture holds the actual listener even if dispatch replaces its View field.
        let capture = match self.independent_root()? {
            Some(capture) => capture,
            None => self.root(None)?,
        };
        let receiver = crate::native_view::object_owner::result(view.clone());
        let event = abi::BorrowedMotionEvent::from_raw(std::ptr::from_ref(event).cast());
        let captured_view = self.captures.view.as_ref().map_or(0, |view| view.as_ptr() as usize);
        self.local.with(|local| {
            let mut handled = false;
            let failure = (local.touch.expect("actual touch method"))(
                local.instance.as_ptr(), &receiver, event, &capture, captured_view, &mut handled,
            );
            if failure.is_null() { Ok(handled) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        })
    }
}
impl OnClickListener for Foreign {
    fn source_root(&self)->Result<Option<Reference>,CallbackFailure>{self.independent_root()}
    unsafe fn on_click(&self, view: &crate::native_view::ViewReference) -> Result<(), CallbackFailure> { self.call(view, false) }
}
impl OnLongClickListener for Foreign{
    fn source_root(&self)->Result<Option<Reference>,CallbackFailure>{self.independent_root()}
    unsafe fn on_long_click(&self,view:&crate::native_view::ViewReference)->Result<bool,CallbackFailure>{
        // performLongClick keeps the accepted source across both callbacks.
        let receiver = crate::native_view::object_owner::result(view.clone());
        self.local.with(|local| {
            let mut handled = false;
            let failure = (local.long_click.expect("actual long-click method"))(
                local.instance.as_ptr(), &receiver, &mut handled,
            );
            if failure.is_null() { Ok(handled) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        })
    }
}
impl crate::native_view::OnFocusChangeListener for Foreign {
    fn source_root(&self) -> Result<Option<Reference>, CallbackFailure> { self.independent_root() }
    unsafe fn on_focus_change(&self, view: &crate::native_view::ViewReference, focused: bool) -> Result<(), CallbackFailure> {
        self.call(view, focused)
    }
}
impl crate::native_view::OnApplyWindowInsetsListener for Foreign {
    unsafe fn on_apply_window_insets(
        &self,
        view: &crate::native_view::ViewReference,
        insets: Option<Arc<crate::native_window_insets::WindowInsets>>,
    ) -> Result<Option<Arc<crate::native_window_insets::WindowInsets>>, CallbackFailure> {
        let _source = self.independent_root()?;
        self.local.with(|local| {
            let receiver = crate::native_view::object_owner::result(view.clone());
            let incoming = insets.as_ref().map(crate::native_window_insets::sdk::issue_value);
            let mut present = false;
            let mut output = std::mem::MaybeUninit::<super::object_abi::WindowInsetsValue>::uninit();
            let failure = (local.apply_insets.expect("actual apply-window-insets method"))(
                local.instance.as_ptr(),
                &receiver,
                incoming.as_ref(),
                &mut present,
                output.as_mut_ptr(),
            );
            if !failure.is_null() {
                return Err(CallbackFailure::from_owned_handle(failure));
            }
            if present {
                Ok(Some(crate::native_window_insets::sdk::adopt_reference(output.assume_init().into_reference())?))
            } else {
                Ok(None)
            }
        })
    }
}

impl View {
    unsafe fn set_long_click_listener(&self, incoming: Option<Arc<dyn OnLongClickListener>>) -> Result<(), CallbackFailure> {
        let _source = self.reference()?;
        if !self.is_long_clickable() { self.set_long_clickable(true)?; }
        let old = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.listener_info_initialized = true;
            std::mem::replace(&mut fields.long_click_listener, incoming)
        };
        drop(old);
        Ok(())
    }
    /// Installs a Framework-owned listener on this View's original ListenerInfo.
    /// # Safety
    /// The actual View and callback receiver must remain live on their owner through return.
    pub unsafe fn set_touch_listener(&self, incoming: Option<Arc<dyn OnTouchListener>>) -> Result<(), CallbackFailure> {
        let old = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.listener_info_initialized = true;
            std::mem::replace(&mut fields.touch_listener, incoming)
        };
        drop(old);
        Ok(())
    }
    /// Original same-View setter for Framework allocating owners such as AlertController.
    /// The field owns the listener data; its enclosing owner is an inward backedge.
    /// # Safety
    /// Same actual hierarchy owner with View/listener captures rooted through RETURN.
    pub unsafe fn set_click_listener(&self, incoming: Option<Arc<dyn OnClickListener>>) -> Result<(), CallbackFailure> {
        // Original virtual prefix runs before ListenerInfo, including null assignments.
        let source = self.inherited_view().reference()?;
        let receiver = source.allocation()?;
        if receiver.list_view_superclass().is_some() || receiver.spinner_superclass().is_some() {
            return Err(crate::native_adapter::direct_click_listener_failure());
        }
        if !receiver.is_clickable()? { receiver.set_clickable(true)?; }
        let old = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.listener_info_initialized = true;
            std::mem::replace(&mut fields.click_listener, incoming)
        };
        // A callback destructor can reenter this same View and sees the new field.
        drop(old);
        Ok(())
    }
    unsafe fn set_focus_listener(&self, incoming: Option<Arc<dyn crate::native_view::OnFocusChangeListener>>) -> Result<(), CallbackFailure> {
        let old = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.listener_info_initialized = true;
            std::mem::replace(&mut fields.focus_change_listener, incoming)
        };
        drop(old);
        Ok(())
    }
}

/// # Safety
/// Same View, actual nullable listener and original hierarchy/MAIN owner.
// API: M:android.view.View#setOnClickListener(android.view.View.OnClickListener)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_click_listener(view: *const Reference, listener: *const abi::Listener) -> *mut c_void {
    let result = (|| {
        let view = crate::native_view::sdk::receiver(view)?;
        crate::native_view::object_owner::check_ui_owner(view.view())?;
        let listener = listener.as_ref().map(|value| Foreign::new(value)).transpose()?.map(|value| value as Arc<dyn OnClickListener>);
        view.view().set_click_listener(listener)
    })(); result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same original receiver/listener. No APP Rc operation runs off owner Looper.
// API: M:android.view.View#setOnFocusChangeListener(android.view.View.OnFocusChangeListener)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_focus_listener(view: *const Reference, listener: *const abi::Listener) -> *mut c_void {
    let result = (|| {
        let view = crate::native_view::sdk::receiver(view)?;
        crate::native_view::object_owner::check_ui_owner(view.view())?;
        let listener = listener.as_ref().map(|value| Foreign::new(value)).transpose()?.map(|value| value as Arc<dyn crate::native_view::OnFocusChangeListener>);
        view.view().set_focus_listener(listener)
    })(); result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same owner Looper receiver, actual nullable listener/field and complete source.
// API: M:android.view.View#setOnTouchListener(android.view.View.OnTouchListener)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_touch_listener(view:*const Reference,listener:*const abi::TouchListener)->*mut c_void{
    let result=(||{let view=crate::native_view::sdk::receiver(view)?;
        crate::native_view::object_owner::check_ui_owner(view.view())?;
        let listener = bind_touch_listener(listener.as_ref())?;
        view.view().set_touch_listener(listener)
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Original owner Looper View receiver and actual independent boolean-return listener.
// API: M:android.view.View#setOnLongClickListener(android.view.View.OnLongClickListener)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_long_click_listener(view:*const Reference,listener:*const abi::LongClickListener)->*mut c_void{
    let result=(||{let view=crate::native_view::sdk::receiver(view)?;
        crate::native_view::object_owner::check_ui_owner(view.view())?;
        let listener=listener.as_ref().map(|input|Foreign::new_long_click(input)).transpose()?.map(|value|value as Arc<dyn OnLongClickListener>);
        view.view().set_long_click_listener(listener)
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same owner Looper View receiver and actual nullable OnApplyWindowInsetsListener.
// API: M:android.view.View#setOnApplyWindowInsetsListener(android.view.View.OnApplyWindowInsetsListener)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_on_apply_window_insets_listener(
    view: *const Reference,
    listener: *const abi::ApplyWindowInsetsListener,
) -> *mut c_void {
    let result = (|| {
        let view = crate::native_view::sdk::receiver(view)?;
        crate::native_view::object_owner::check_ui_owner(view.view())?;
        let listener = listener
            .as_ref()
            .map(|input| Foreign::new_apply_insets(input))
            .transpose()?
            .map(|value| value as Arc<dyn crate::native_view::OnApplyWindowInsetsListener>);
        view.view().set_on_apply_window_insets_listener(listener);
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
