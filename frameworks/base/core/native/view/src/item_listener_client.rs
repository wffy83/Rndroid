// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use super::BorrowedMotionEvent;
use super::{item_listener_abi as abi, ScopedViewResult, View, ViewWeak};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{
    ffi::c_void,
    marker::PhantomData,
    panic::{catch_unwind, AssertUnwindSafe},
    rc::Rc,
    sync::Arc,
};

/// The original View.OnClickListener implementation on its receiving View's Looper.
pub trait ClickAction: 'static {
    /// Called on the original View's Looper.
    fn click(&self, view: &ScopedViewResult<'_>) -> Result<(), CallbackFailure>;
}

/// The original View.OnFocusChangeListener implementation.
pub trait FocusAction: 'static {
    /// Called with the same View and focus state.
    fn focus_changed(
        &self,
        view: &ScopedViewResult<'_>,
        focused: bool,
    ) -> Result<(), CallbackFailure>;
}

/// The original View.OnLongClickListener implementation.
pub trait LongClickAction: 'static {
    /// Returns the listener's original handled flag.
    fn long_click(&self, view: &ScopedViewResult<'_>) -> Result<bool, CallbackFailure>;
}

/// The original View.OnTouchListener and the source of its accepted dispatch.
pub trait TouchAction: 'static {
    /// Handles the same event with the captures rooted through return.
    fn touch(
        &self,
        view: ScopedViewResult<'_>,
        event: BorrowedMotionEvent<'_>,
        source: TouchDispatch<'_>,
    ) -> Result<bool, CallbackFailure>;
}

/// The owner-issued source for this touch receiver and the installed listener.
pub struct TouchDispatch<'event> {
    source: &'event Reference,
    view_identity: usize,
}

impl TouchDispatch<'_> {
    /// Borrows the source when it retains the same receiver as well as the installed listener.
    pub fn source_for(&self, receiver_identity: usize) -> Result<&Reference, CallbackFailure> {
        if self.view_identity == receiver_identity {
            Ok(self.source)
        } else {
            Err(native_throwable_sdk::illegal_argument_message(None))
        }
    }
}

/// The original View.OnAttachStateChangeListener implementation.
pub trait AttachAction: 'static {
    /// Called after the View attaches to its original window.
    fn attached(&self, view: &View<'_>) -> Result<(), CallbackFailure>;
    /// Called when the View detaches from that window.
    fn detached(&self, view: &View<'_>) -> Result<(), CallbackFailure>;
}

/// An outline provider called with the actual View and Outline from rendering.
pub trait OutlineAction: 'static {
    /// Fills the same Android Outline prepared by the rendering owner.
    fn outline(
        &self,
        view: &ScopedViewResult<'_>,
        outline: &native_outline_client::Outline,
    ) -> Result<(), CallbackFailure>;
}

/// The original pair of child callbacks for a ViewGroup.
pub trait HierarchyAction: 'static {
    /// Runs after the originating add or remove and receives the actual Views.
    fn child_changed(
        &self,
        parent: &View<'_>,
        child: &View<'_>,
        added: bool,
    ) -> Result<(), CallbackFailure>;
}

/// Applies the original nullable WindowInsets to the actual receiver.
pub trait InsetsAction: 'static {
    /// Returns the WindowInsets that should continue through dispatch.
    fn apply(
        &self,
        view: &ScopedViewResult<'_>,
        insets: Option<&super::object_abi::WindowInsetsValue>,
    ) -> Result<Option<super::object_abi::WindowInsetsValue>, CallbackFailure>;
}

#[derive(Clone, Default)]
struct Captures {
    view: Option<ViewWeak>,
    activity: Option<Reference>,
}

impl Captures {
    fn view(&self) -> *const super::object_abi::Weak {
        self.view
            .as_ref()
            .map_or(std::ptr::null(), |view| view.as_metadata())
    }
    fn activity(&self) -> *const Reference {
        self.activity
            .as_ref()
            .map_or(std::ptr::null(), std::ptr::from_ref)
    }
}

type Invoke = unsafe extern "C" fn(*const c_void, &super::object_abi::Object, bool) -> *mut c_void;

#[derive(Clone)]
struct ViewListener {
    instance: LocalReference,
    invoke: Invoke,
    captures: Captures,
}

impl ViewListener {
    fn descriptor(&self) -> abi::Listener {
        abi::Listener {
            instance: self.instance.0.clone(),
            enclosing: self.captures.view(),
            invoke: self.invoke,
            enclosing_activity: self.captures.activity(),
            resident: false,
        }
    }
}

/// The same click listener allocation, confined to the installing View's owner.
#[derive(Clone)]
pub struct ClickListener(ViewListener);

impl ClickListener {
    /// Declares the original receiver and typed callback.
    pub fn new<T: ClickAction>(instance: Rc<T>) -> Self {
        Self(ViewListener {
            instance: local_reference(instance),
            invoke: call_click::<T>,
            captures: Captures::default(),
        })
    }

    /// Records the listener's original inward Activity edge for dispatch.
    pub fn with_activity(mut self, activity: &Reference) -> Self {
        self.0.captures.activity = Some(activity.clone());
        self
    }
}

/// The same focus listener allocation, confined to the installing View's owner.
#[derive(Clone)]
pub struct FocusListener(ViewListener);

impl FocusListener {
    /// Declares the original receiver and typed callback.
    pub fn new<T: FocusAction>(instance: Rc<T>, enclosing: Option<&ViewWeak>) -> Self {
        Self(ViewListener {
            instance: local_reference(instance),
            invoke: call_focus::<T>,
            captures: Captures {
                view: enclosing.cloned(),
                activity: None,
            },
        })
    }
}

/// The original long-click listener and its owner-local receiver.
#[derive(Clone)]
pub struct LongClickListener {
    instance: LocalReference,
    invoke:
        unsafe extern "C" fn(*const c_void, &super::object_abi::Object, *mut bool) -> *mut c_void,
    captures: Captures,
}

impl LongClickListener {
    /// Declares the original receiver with its long-click callback.
    pub fn new<T: LongClickAction>(instance: Rc<T>, enclosing: Option<&ViewWeak>) -> Self {
        Self {
            instance: local_reference(instance),
            invoke: call_long_click::<T>,
            captures: Captures {
                view: enclosing.cloned(),
                activity: None,
            },
        }
    }

    /// Retains an existing static listener allocation. Invocation still belongs to the View's Looper.
    pub fn from_arc<T: LongClickAction + Send + Sync>(instance: Arc<T>) -> Self {
        Self {
            instance: shared_reference(instance),
            invoke: call_long_click::<T>,
            captures: Captures::default(),
        }
    }

    /// Records the listener's original inward Activity edge for dispatch.
    pub fn with_activity(mut self, activity: &Reference) -> Self {
        self.captures.activity = Some(activity.clone());
        self
    }
}

/// An owner-local original touch listener.
pub struct TouchListener {
    _framework_source: Option<Reference>,
    instance: LocalReference,
    invoke: abi::TouchInvoke,
    enclosing: Option<ViewWeak>,
}

impl TouchListener {
    /// Declares the original callback and its captured View, if present.
    pub fn new<T: TouchAction>(instance: Rc<T>, enclosing: Option<&ViewWeak>) -> Self {
        Self {
            instance: local_reference(instance),
            _framework_source: None,
            invoke: call_touch::<T>,
            enclosing: enclosing.cloned(),
        }
    }

    pub(crate) fn descriptor(&self) -> abi::TouchListener {
        abi::TouchListener {
            instance: self.instance.0.clone(),
            enclosing: self.enclosing.as_ref().map_or(std::ptr::null(), |view| view.as_metadata()),
            invoke: self.invoke,
        }
    }

    /// # Safety
    /// The Framework issued the matching callback and original receiver together.
    pub(crate) unsafe fn from_framework(
        instance: Reference, invoke: abi::TouchInvoke, source: Reference,
    ) -> Self {
        Self {
            instance: LocalReference(instance, PhantomData),
            invoke,
            enclosing: None,
            _framework_source: Some(source),
        }
    }
}

/// The same attach listener identity used for registration and removal.
pub struct AttachListener {
    instance: LocalReference,
    enclosing: Option<ViewWeak>,
    attached: super::attach_listener_abi::Notify,
    detached: super::attach_listener_abi::Notify,
}

impl AttachListener {
    /// Declares callbacks on the installing View's Looper.
    pub fn new<T: AttachAction>(instance: Rc<T>, enclosing: Option<&ViewWeak>) -> Self {
        Self {
            instance: local_reference(instance),
            enclosing: enclosing.cloned(),
            attached: call_attached::<T>,
            detached: call_detached::<T>,
        }
    }
}

impl View<'_> {
    /// Sets the original outline provider and an optional captured View.
    pub fn set_outline_action<T: OutlineAction>(
        &self,
        provider: Option<Rc<T>>,
        enclosing: Option<&ViewWeak>,
    ) -> Result<(), CallbackFailure> {
        let provider = provider.map(|provider| super::outline_provider_abi::Provider {
            instance: local_reference(provider).0,
            enclosing: enclosing.map_or(std::ptr::null(), |view| view.as_metadata()),
            get_outline: call_outline::<T>,
        });
        unsafe { self.set_outline_provider(provider.as_ref()) }
    }

    /// Sets or clears the original hierarchy listener.
    pub fn set_hierarchy_action<T: HierarchyAction>(
        &self,
        listener: Option<Rc<T>>,
    ) -> Result<(), CallbackFailure> {
        let listener = listener.map(|instance| super::hierarchy_listener_abi::Listener {
            instance: local_reference(instance).0,
            added: call_child::<T, true>,
            removed: call_child::<T, false>,
        });
        unsafe { self.set_on_hierarchy_change_listener(listener.as_ref()) }
    }

    /// Sets or clears the original WindowInsets listener on this View's owner.
    pub fn set_insets_action<T: InsetsAction>(
        &self,
        listener: Option<Rc<T>>,
    ) -> Result<(), CallbackFailure> {
        let listener = listener.map(|instance| abi::ApplyWindowInsetsListener {
            instance: local_reference(instance).0,
            enclosing: std::ptr::null(),
            enclosing_activity: std::ptr::null(),
            invoke: call_insets::<T>,
            resident: false,
        });
        unsafe { self.set_on_apply_window_insets_listener(listener.as_ref()) }
    }

    /// Sets the original nullable click listener on this View's owner.
    pub fn set_click_listener(
        &self,
        listener: Option<&ClickListener>,
    ) -> Result<(), CallbackFailure> {
        let descriptor = listener.map(|listener| listener.0.descriptor());
        unsafe { self.set_on_click_listener(descriptor.as_ref()) }
    }

    /// Sets the original nullable focus listener on this View's owner.
    pub fn set_focus_listener(
        &self,
        listener: Option<&FocusListener>,
    ) -> Result<(), CallbackFailure> {
        let descriptor = listener.map(|listener| listener.0.descriptor());
        unsafe { self.set_on_focus_change_listener(descriptor.as_ref()) }
    }

    /// Sets the original nullable long-click listener on this View's owner.
    pub fn set_long_click_listener(
        &self,
        listener: Option<&LongClickListener>,
    ) -> Result<(), CallbackFailure> {
        let descriptor = listener.map(|listener| abi::LongClickListener {
            instance: listener.instance.0.clone(),
            enclosing: listener.captures.view(),
            invoke: listener.invoke,
            enclosing_activity: listener.captures.activity(),
        });
        unsafe { self.set_on_long_click_listener(descriptor.as_ref()) }
    }

    /// Sets the original nullable touch listener on this View's Looper.
    pub fn set_touch_listener(
        &self,
        listener: Option<&TouchListener>,
    ) -> Result<(), CallbackFailure> {
        let descriptor = listener.map(TouchListener::descriptor);
        unsafe { self.set_on_touch_listener(descriptor.as_ref()) }
    }

    /// Registers the original nullable attach listener.
    pub fn add_attach_listener(
        &self,
        listener: Option<&AttachListener>,
    ) -> Result<(), CallbackFailure> {
        let descriptor = listener.map(|listener| super::attach_listener_abi::Listener {
            instance: listener.instance.0.clone(),
            enclosing: listener
                .enclosing
                .as_ref()
                .map_or(std::ptr::null(), |view| view.as_metadata()),
            attached: listener.attached,
            detached: listener.detached,
        });
        unsafe { self.add_on_attach_state_change_listener(descriptor.as_ref()) }
    }

    pub(super) fn add_splash_attach_action<T: AttachAction + Send + Sync>(
        &self,
        action: T,
    ) -> Result<(), CallbackFailure> {
        let descriptor = super::attach_listener_abi::Listener {
            instance: shared_reference(Arc::new(action)).0,
            enclosing: std::ptr::null(),
            attached: call_attached::<T>,
            detached: call_detached::<T>,
        };
        // SplashContent has checked the original Handler. The shared callback
        // can be dropped before the detached view is added to its window.
        unsafe { self.add_resident_on_attach_state_change_listener(Some(&descriptor)) }
    }

    /// Removes the same attach listener by its original allocation identity.
    pub fn remove_attach_listener(
        &self,
        listener: Option<&AttachListener>,
    ) -> Result<(), CallbackFailure> {
        unsafe {
            self.remove_on_attach_state_change_listener(
                listener.map(|listener| &listener.instance.0),
            )
        }
    }
}

#[derive(Clone)]
struct LocalReference(Reference, PhantomData<Rc<()>>);

fn local_reference<T: 'static>(value: Rc<T>) -> LocalReference {
    // API: M:android.view.View#setOnClickListener(android.view.View.OnClickListener), M:android.view.View#setOnFocusChangeListener(android.view.View.OnFocusChangeListener), M:android.view.View#setOnLongClickListener(android.view.View.OnLongClickListener), M:android.view.View#setOnTouchListener(android.view.View.OnTouchListener), M:android.view.View#addOnAttachStateChangeListener(android.view.View.OnAttachStateChangeListener), M:android.view.ViewGroup#setOnHierarchyChangeListener(android.view.ViewGroup.OnHierarchyChangeListener), M:android.view.View#setOutlineProvider(android.view.ViewOutlineProvider), M:android.view.View#setOnApplyWindowInsetsListener(android.view.View.OnApplyWindowInsetsListener), M:android.view.ViewTreeObserver#addOnDrawListener(android.view.ViewTreeObserver.OnDrawListener), M:android.view.ViewTreeObserver#addOnPreDrawListener(android.view.ViewTreeObserver.OnPreDrawListener)
    unsafe extern "C" fn retain<T>(data: *const c_void) {
        unsafe { Rc::increment_strong_count(data.cast::<T>()) };
    }
    // API: M:android.view.View#setOnClickListener(android.view.View.OnClickListener), M:android.view.View#setOnFocusChangeListener(android.view.View.OnFocusChangeListener), M:android.view.View#setOnLongClickListener(android.view.View.OnLongClickListener), M:android.view.View#setOnTouchListener(android.view.View.OnTouchListener), M:android.view.View#addOnAttachStateChangeListener(android.view.View.OnAttachStateChangeListener), M:android.view.ViewGroup#setOnHierarchyChangeListener(android.view.ViewGroup.OnHierarchyChangeListener), M:android.view.View#setOutlineProvider(android.view.ViewOutlineProvider), M:android.view.View#setOnApplyWindowInsetsListener(android.view.View.OnApplyWindowInsetsListener), M:android.view.ViewTreeObserver#addOnDrawListener(android.view.ViewTreeObserver.OnDrawListener), M:android.view.ViewTreeObserver#addOnPreDrawListener(android.view.ViewTreeObserver.OnPreDrawListener)
    unsafe extern "C" fn release<T>(data: *const c_void) {
        drop(unsafe { Rc::from_raw(data.cast::<T>()) });
    }
    LocalReference(
        unsafe { Reference::from_raw_parts(Rc::into_raw(value).cast(), retain::<T>, release::<T>) },
        PhantomData,
    )
}

fn shared_reference<T: Send + Sync + 'static>(value: Arc<T>) -> LocalReference {
    // API: M:android.view.View#addOnAttachStateChangeListener(android.view.View.OnAttachStateChangeListener), M:android.view.View#setOnLongClickListener(android.view.View.OnLongClickListener), M:android.view.ViewTreeObserver#addOnWindowFocusChangeListener(android.view.ViewTreeObserver.OnWindowFocusChangeListener), M:android.view.ViewTreeObserver#addOnWindowVisibilityChangeListener(android.view.ViewTreeObserver.OnWindowVisibilityChangeListener), M:android.view.ViewTreeObserver#addOnDrawListener(android.view.ViewTreeObserver.OnDrawListener)
    unsafe extern "C" fn retain<T>(data: *const c_void) {
        unsafe { Arc::increment_strong_count(data.cast::<T>()) };
    }
    // API: M:android.view.View#addOnAttachStateChangeListener(android.view.View.OnAttachStateChangeListener), M:android.view.View#setOnLongClickListener(android.view.View.OnLongClickListener), M:android.view.ViewTreeObserver#addOnWindowFocusChangeListener(android.view.ViewTreeObserver.OnWindowFocusChangeListener), M:android.view.ViewTreeObserver#addOnWindowVisibilityChangeListener(android.view.ViewTreeObserver.OnWindowVisibilityChangeListener), M:android.view.ViewTreeObserver#addOnDrawListener(android.view.ViewTreeObserver.OnDrawListener)
    unsafe extern "C" fn release<T>(data: *const c_void) {
        drop(unsafe { Arc::from_raw(data.cast::<T>()) });
    }
    LocalReference(
        unsafe {
            Reference::from_raw_parts(Arc::into_raw(value).cast(), retain::<T>, release::<T>)
        },
        PhantomData,
    )
}

fn invoke(call: impl FnOnce() -> Result<(), CallbackFailure>) -> *mut c_void {
    catch_unwind(AssertUnwindSafe(call))
        .unwrap_or_else(|_| {
            Err(CallbackFailure::new(std::io::Error::other(
                "View listener panicked",
            )))
        })
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

// API: M:android.view.View.OnClickListener#onClick(android.view.View)
unsafe extern "C" fn call_click<T: ClickAction>(
    data: *const c_void,
    view: &super::object_abi::Object,
    _focused: bool,
) -> *mut c_void {
    let receiver = unsafe { &*data.cast::<T>() };
    invoke(|| receiver.click(&ScopedViewResult::borrowed(view)))
}

// API: M:android.view.View.OnFocusChangeListener#onFocusChange(android.view.View,boolean)
unsafe extern "C" fn call_focus<T: FocusAction>(
    data: *const c_void,
    view: &super::object_abi::Object,
    focused: bool,
) -> *mut c_void {
    let receiver = unsafe { &*data.cast::<T>() };
    invoke(|| receiver.focus_changed(&ScopedViewResult::borrowed(view), focused))
}

// API: M:android.view.View.OnLongClickListener#onLongClick(android.view.View)
unsafe extern "C" fn call_long_click<T: LongClickAction>(
    data: *const c_void,
    view: &super::object_abi::Object,
    output: *mut bool,
) -> *mut c_void {
    let receiver = unsafe { &*data.cast::<T>() };
    invoke(|| {
        receiver
            .long_click(&ScopedViewResult::borrowed(view))
            .map(|handled| unsafe { output.write(handled) })
    })
}

// API: M:android.view.View.OnTouchListener#onTouch(android.view.View,android.view.MotionEvent)
unsafe extern "C" fn call_touch<T: TouchAction>(
    data: *const c_void,
    view: &super::object_abi::Object,
    event: BorrowedMotionEvent<'_>,
    source: *const Reference,
    captured_view: usize,
    output: *mut bool,
) -> *mut c_void {
    let receiver = unsafe { &*data.cast::<T>() };
    invoke(|| {
        let source =
            unsafe { source.as_ref() }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let view = ScopedViewResult::borrowed(view);
        let identity = view.member().identity();
        let dispatch = TouchDispatch { source, view_identity: if captured_view == identity { identity } else { 0 } };
        receiver
            .touch(view, event, dispatch)
            .map(|handled| unsafe { output.write(handled) })
    })
}

// API: M:android.view.View.OnAttachStateChangeListener#onViewAttachedToWindow(android.view.View)
unsafe extern "C" fn call_attached<T: AttachAction>(
    data: *const c_void,
    view: &View<'_>,
) -> *mut c_void {
    let listener = unsafe { &*data.cast::<T>() };
    invoke(|| listener.attached(view))
}

// API: M:android.view.View.OnAttachStateChangeListener#onViewDetachedFromWindow(android.view.View)
unsafe extern "C" fn call_detached<T: AttachAction>(
    data: *const c_void,
    view: &View<'_>,
) -> *mut c_void {
    let listener = unsafe { &*data.cast::<T>() };
    invoke(|| listener.detached(view))
}

// API: M:android.view.ViewOutlineProvider#getOutline(android.view.View,android.graphics.Outline)
unsafe extern "C" fn call_outline<T: OutlineAction>(
    data: *const c_void,
    view: &super::object_abi::Object,
    outline: *const Reference,
) -> *mut c_void {
    let receiver = unsafe { &*data.cast::<T>() };
    invoke(|| {
        let outline =
            unsafe { outline.as_ref() }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let outline = unsafe { native_outline_client::Outline::from_reference(outline.clone()) };
        receiver.outline(&ScopedViewResult::borrowed(view), &outline)
    })
}

// API: M:android.view.ViewGroup.OnHierarchyChangeListener#onChildViewAdded(android.view.View,android.view.View), M:android.view.ViewGroup.OnHierarchyChangeListener#onChildViewRemoved(android.view.View,android.view.View)
unsafe extern "C" fn call_child<T: HierarchyAction, const ADDED: bool>(
    data: *const c_void,
    parent: *const Reference,
    child: *const Reference,
) -> *mut c_void {
    let receiver = unsafe { &*data.cast::<T>() };
    invoke(|| {
        let scope = ();
        let parent =
            unsafe { parent.as_ref() }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let child =
            unsafe { child.as_ref() }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        receiver.child_changed(
            &View::issue(parent.clone(), &scope),
            &View::issue(child.clone(), &scope),
            ADDED,
        )
    })
}

// API: M:android.view.View.OnApplyWindowInsetsListener#onApplyWindowInsets(android.view.View,android.view.WindowInsets)
unsafe extern "C" fn call_insets<T: InsetsAction>(
    data: *const c_void,
    view: &super::object_abi::Object,
    insets: Option<&super::object_abi::WindowInsetsValue>,
    present: *mut bool,
    output: *mut super::object_abi::WindowInsetsValue,
) -> *mut c_void {
    let receiver = unsafe { &*data.cast::<T>() };
    invoke(|| {
        let result = receiver.apply(&ScopedViewResult::borrowed(view), insets)?;
        unsafe { present.write(result.is_some()) };
        if let Some(result) = result {
            unsafe { output.write(result) };
        }
        Ok(())
    })
}

/// A callback from this ViewTreeObserver's actual onDraw dispatch.
pub trait DrawAction: 'static {
    /// Runs while the observer holds the same callback allocation.
    fn draw(&self) -> Result<(), CallbackFailure>;
}

/// A callback that can cancel the original draw.
pub trait PreDrawAction: 'static {
    /// Returns the original proceed flag.
    fn pre_draw(&self) -> Result<bool, CallbackFailure>;
}

/// The callback registered for original window focus or visibility changes.
pub trait WindowChangeAction: Send + Sync + 'static {
    /// Receives the original visibility or boolean focus value as an integer.
    fn window_changed(&self, value: i32) -> Result<(), CallbackFailure>;
}

type DrawInvoke = unsafe extern "C" fn(*const c_void, *mut bool) -> *mut c_void;

fn draw_descriptor<T: 'static>(
    callback: Rc<T>,
    enclosing: Option<&ViewWeak>,
    class_name: &[u16],
    invoke: DrawInvoke,
) -> super::observer_listener_abi::Listener {
    super::observer_listener_abi::Listener {
        instance: local_reference(callback).0,
        enclosing: enclosing.map_or(std::ptr::null(), |view| view.as_metadata()),
        class_name: class_name.as_ptr(),
        class_name_length: class_name.len(),
        invoke,
    }
}

impl super::ViewTreeObserver {
    /// Registers an original draw listener with its optional View backedge.
    pub fn add_draw_action<T: DrawAction>(
        &self,
        callback: Rc<T>,
        enclosing: Option<&ViewWeak>,
        class_name: &[u16],
    ) -> Result<(), CallbackFailure> {
        let listener = draw_descriptor(callback, enclosing, class_name, call_draw::<T>);
        unsafe { self.add_on_draw_listener(Some(&listener)) }
    }

    /// Removes the original draw callback allocation.
    pub fn remove_draw_action<T: DrawAction>(
        &self,
        callback: Rc<T>,
    ) -> Result<(), CallbackFailure> {
        unsafe { self.remove_on_draw_listener(Some(&local_reference(callback).0)) }
    }

    /// Registers the original draw listener whose existing allocation also serves background work.
    pub fn add_shared_draw_action<T: DrawAction + Send + Sync>(
        &self,
        callback: Arc<T>,
    ) -> Result<(), CallbackFailure> {
        let listener = super::observer_listener_abi::Listener {
            instance: shared_reference(callback).0,
            enclosing: std::ptr::null(),
            class_name: std::ptr::null(),
            class_name_length: 0,
            invoke: call_draw::<T>,
        };
        unsafe { self.add_on_draw_listener(Some(&listener)) }
    }

    /// Removes the original shared draw callback by its allocation identity.
    pub fn remove_shared_draw_action<T: DrawAction + Send + Sync>(
        &self,
        callback: Arc<T>,
    ) -> Result<(), CallbackFailure> {
        unsafe { self.remove_on_draw_listener(Some(&shared_reference(callback).0)) }
    }

    /// Registers a listener with Android's original pre-draw decision.
    pub fn add_pre_draw_action<T: PreDrawAction>(
        &self,
        callback: Rc<T>,
    ) -> Result<(), CallbackFailure> {
        let listener = draw_descriptor(callback, None, &[], call_pre_draw::<T>);
        unsafe { self.add_on_pre_draw_listener(Some(&listener)) }
    }

    /// Removes the original pre-draw callback allocation.
    pub fn remove_pre_draw_action<T: PreDrawAction>(
        &self,
        callback: Rc<T>,
    ) -> Result<(), CallbackFailure> {
        unsafe { self.remove_on_pre_draw_listener(Some(&local_reference(callback).0)) }
    }

    /// Registers the focus callback, preserving its existing shared allocation.
    pub fn add_window_focus_action<T: WindowChangeAction>(
        &self,
        callback: Arc<T>,
    ) -> Result<(), CallbackFailure> {
        let listener = window_descriptor(callback);
        unsafe { self.add_on_window_focus_change_listener(Some(&listener)) }
    }

    /// Removes the same focus callback.
    pub fn remove_window_focus_action<T: WindowChangeAction>(
        &self,
        callback: Arc<T>,
    ) -> Result<(), CallbackFailure> {
        unsafe { self.remove_on_window_focus_change_listener(Some(&shared_reference(callback).0)) }
    }

    /// Registers the visibility callback, preserving its existing shared allocation.
    pub fn add_window_visibility_action<T: WindowChangeAction>(
        &self,
        callback: Arc<T>,
    ) -> Result<(), CallbackFailure> {
        let listener = window_descriptor(callback);
        unsafe { self.add_on_window_visibility_change_listener(Some(&listener)) }
    }

    /// Removes the same visibility callback.
    pub fn remove_window_visibility_action<T: WindowChangeAction>(
        &self,
        callback: Arc<T>,
    ) -> Result<(), CallbackFailure> {
        unsafe {
            self.remove_on_window_visibility_change_listener(Some(&shared_reference(callback).0))
        }
    }
}

fn window_descriptor<T: WindowChangeAction>(
    callback: Arc<T>,
) -> super::observer_listener_abi::WindowListener {
    super::observer_listener_abi::WindowListener {
        instance: shared_reference(callback).0,
        invoke: call_window::<T>,
    }
}

// API: M:android.view.ViewTreeObserver.OnDrawListener#onDraw()
unsafe extern "C" fn call_draw<T: DrawAction>(
    data: *const c_void,
    output: *mut bool,
) -> *mut c_void {
    let callback = unsafe { &*data.cast::<T>() };
    invoke(|| callback.draw().map(|()| unsafe { output.write(true) }))
}

// API: M:android.view.ViewTreeObserver.OnPreDrawListener#onPreDraw()
unsafe extern "C" fn call_pre_draw<T: PreDrawAction>(
    data: *const c_void,
    output: *mut bool,
) -> *mut c_void {
    let callback = unsafe { &*data.cast::<T>() };
    invoke(|| {
        callback
            .pre_draw()
            .map(|proceed| unsafe { output.write(proceed) })
    })
}

// API: M:android.view.ViewTreeObserver.OnWindowFocusChangeListener#onWindowFocusChanged(boolean), M:android.view.ViewTreeObserver.OnWindowVisibilityChangeListener#onWindowVisibilityChanged(int)
unsafe extern "C" fn call_window<T: WindowChangeAction>(
    data: *const c_void,
    value: i32,
) -> *mut c_void {
    let callback = unsafe { &*data.cast::<T>() };
    invoke(|| callback.window_changed(value))
}
