// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Typed adapters for the existing View virtual-method transport.
use super::{
    class_abi::ClassOperations,
    object_abi::{LayoutParams, Object, WindowInsetsValue},
    AccessibilityDelegate, ConstructorContext, ScopedViewResult, View, ViewClass, ViewInterfaces,
    ViewOwner, ViewWeak,
};
use native_application_abi::Reference;
use native_canvas_sdk::Canvas;
use native_color_state_list_client::ColorStateList;
use native_configuration_client::Configuration;
use native_drawable_client::class_abi::DrawableValue;
use native_handler_runtime::CallbackFailure;
use native_key_event_client::BorrowedKeyEvent;
use native_motion_event_client::BorrowedMotionEvent;
use native_spannable_client::CharSequence;
use native_system_resources_client::XmlParserSdkView;
use std::{ffi::c_void, mem::MaybeUninit, ptr::NonNull};

/// The original mutable drawable-state array returned by the protected API.
#[derive(Clone)]
pub struct DrawableState(Reference);

impl DrawableState {
    /// Adopts the drawable-state array returned by the actual Frame owner.
    ///
    /// # Safety
    /// The original API supplies this reference to its admitted caller.
    pub unsafe fn from_owner_reference(reference: Reference) -> Self {
        Self(reference)
    }

    /// The same retained original array.
    pub fn as_reference(&self) -> &Reference {
        &self.0
    }

    /// Original View.mergeDrawableStates, mutating the same base array.
    ///
    /// # Safety
    /// The actual owner serializes mutation with its original readers.
    pub unsafe fn merge(&self, additional: Option<&[u32]>) -> Result<Self, CallbackFailure> {
        extern "C" {
            fn native_view_sdk_merge_drawable_states(
                base: *const Reference,
                additional: *const u32,
                length: usize,
                present: bool,
                output: *mut Reference,
            ) -> *mut c_void;
        }
        let mut output = MaybeUninit::uninit();
        let failure = unsafe {
            native_view_sdk_merge_drawable_states(
                &self.0,
                additional.map_or(std::ptr::null(), <[u32]>::as_ptr),
                additional.map_or(0, <[u32]>::len),
                additional.is_some(),
                output.as_mut_ptr(),
            )
        };
        if !failure.is_null() {
            return Err(unsafe { CallbackFailure::from_owned_handle(failure) });
        }
        Ok(Self(unsafe { output.assume_init() }))
    }
}

/// The same executing View and declaring fields, with its UI owner already admitted.
pub struct ViewCallback<'scope, T> {
    fields: &'scope T,
    view: &'scope View<'scope>,
}

impl<'scope, T> ViewCallback<'scope, T> {
    // The resident dispatcher checked this View owner. The declaration supplied
    // a stable pointer to the same T for all methods in its operation table.
    pub(super) unsafe fn issue(data: *const c_void, view: &'scope View<'scope>) -> Self {
        Self {
            fields: unsafe { &*data.cast::<T>() },
            view,
        }
    }

    /// The original declaration fields in this callback.
    pub fn fields(&self) -> &'scope T {
        self.fields
    }

    /// The actual borrowed View that received the virtual call.
    pub fn view(&self) -> &'scope View<'scope> {
        self.view
    }

    /// The original UI thread admission for the duration of this callback.
    pub fn owner(&self) -> ViewOwner<'scope> {
        ViewOwner::from_view(self.view)
    }
}

/// One declaration paired with its class and typestate before the original constructor.
#[repr(transparent)]
pub struct ViewDeclaration(ClassOperations);

impl ViewDeclaration {
    /// Actual constant override of hasOverlappingRendering.
    pub fn with_overlapping_rendering(mut self, value: bool) -> Self {
        self.0.constant_has_overlapping_rendering = i32::from(value);
        self
    }

    /// Actual constant override of canReceivePointerEvents.
    pub fn with_pointer_events(mut self, value: bool) -> Self {
        self.0.constant_can_receive_pointer_events = i32::from(value);
        self
    }

    /// Actual constant override of shouldDelayChildPressedState.
    pub fn with_delayed_child_pressed_state(mut self, value: bool) -> Self {
        self.0.constant_delay_child_pressed_state = i32::from(value);
        self
    }

    /// Uses the original superclass key callbacks for this declaration.
    pub fn inherit_key_callbacks(mut self) -> Self {
        self.0.constant_inherits_key_callbacks = 1;
        self
    }

    /// Records the simple class name of the original named nested declaration.
    pub fn with_simple_name(mut self, name: &'static str) -> Self {
        self.0.declaration_name.simple_data = name.as_ptr();
        self.0.declaration_name.simple_length = name.len();
        self
    }

    /// Publishes the original APP interfaces on this same declaration.
    pub fn with_interfaces<I: Sync + 'static>(
        mut self,
        interfaces: &'static ViewInterfaces<I>,
        table: &'static I,
    ) -> Self {
        self.0.interfaces = interfaces.facet(table);
        self
    }
}

impl<T: 'static> ViewClass<T> {
    /// Declares owner-local fields while inheriting all virtual methods.
    pub fn declare_inherited(&'static self, fields: T, name: &'static str) -> ViewDeclaration {
        ViewDeclaration(self.owner_operations(fields, name))
    }

    /// Declares fields owned by the constructing View's prepared Looper.
    pub fn declare<S: ViewOverrides<T>>(
        &'static self,
        fields: T,
        name: &'static str,
    ) -> ViewDeclaration {
        let mut operations = self.owner_operations(fields, name);
        install::<T, S>(&mut operations);
        ViewDeclaration(operations)
    }

    /// Declares fields eligible for one prepublication worker-to-UI handoff.
    pub fn declare_movable<S: ViewOverrides<T>>(
        &'static self,
        fields: T,
        name: &'static str,
    ) -> ViewDeclaration
    where
        T: Send,
    {
        let mut declaration = self.declare::<S>(fields, name);
        declaration.0.can_move = Some(super::class_abi::can_move::<T>);
        declaration
    }
}

impl<T: 'static> ViewClass<T> {
    /// Registers a listener on this declaration's actual View. The original
    /// listener descriptor only transports the class and an optional backedge.
    /// The callback borrows fields on the receiving View's owner.
    pub fn set_click_listener<C: ViewClick<T>>(
        &'static self,
        receiver: &ScopedViewResult<'_>,
        enclosing: Option<&ViewWeak>,
    ) -> Result<(), CallbackFailure> {
        self.borrow(receiver)?
            .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        // API: M:android.view.View#setOnClickListener(android.view.View.OnClickListener)
        unsafe extern "C" fn retain_class(_class: *const c_void) {}
        // API: M:android.view.View#setOnClickListener(android.view.View.OnClickListener)
        unsafe extern "C" fn release_class(_class: *const c_void) {}
        let descriptor = super::item_listener_abi::Listener {
            instance: unsafe {
                native_application_abi::Reference::from_raw_parts(
                    std::ptr::from_ref(self).cast(), retain_class, release_class,
                )
            },
            enclosing: enclosing.map_or(std::ptr::null(), |view| view.as_metadata()),
            invoke: on_click::<T, C>,
            enclosing_activity: std::ptr::null(),
            // The resident data is immutable class identity. Original View
            // and capture sources keep its image live through callback return.
            resident: true,
        };
        unsafe { receiver.view().set_on_click_listener(Some(&descriptor)) }
    }

    /// Registers this declaration's listener on a child that receives the original click.
    pub fn set_child_click_listener<C: ViewClick<T>>(
        &'static self,
        child: &ScopedViewResult<'_>,
        parent: &ViewWeak<T>,
    ) -> Result<(), CallbackFailure> {
        let listener = std::sync::Arc::new(ChildClick { class: self, parent: parent.clone() });
        let descriptor = super::item_listener_abi::Listener::resident_arc(
            listener, parent.as_metadata(), on_child_click::<T, C>, std::ptr::null(),
        );
        unsafe { child.view().set_on_click_listener(Some(&descriptor)) }
    }
}

/// Original View.OnClickListener with its actual callback receiver and owner.
pub trait ViewClick<T> {
    /// Handles the click on the admitted View owner.
    fn on_click(
        fields: &T,
        view: &ScopedViewResult<'_>,
        owner: &ViewOwner<'_>,
    ) -> Result<(), CallbackFailure>;
}

struct ChildClick<T: 'static> {
    class: &'static ViewClass<T>,
    parent: ViewWeak<T>,
}

// API: M:android.view.View.OnClickListener#onClick(android.view.View)
unsafe extern "C" fn on_child_click<T: 'static, C: ViewClick<T>>(
    data: *const c_void,
    child: &Object,
    _focused: bool,
) -> *mut c_void {
    complete((|| {
        let listener = unsafe { &*data.cast::<ChildClick<T>>() };
        let child = ScopedViewResult::borrowed(child);
        let parent = listener.parent.rooted()?;
        let parent = listener.class.borrow(&parent)?
            .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        C::on_click(parent.fields(), &child, &parent.owner())
    })())
}

// API: M:android.view.View.OnClickListener#onClick(android.view.View)
unsafe extern "C" fn on_click<T: 'static, C: ViewClick<T>>(
    data: *const c_void,
    view: &Object,
    _focused: bool,
) -> *mut c_void {
    complete((|| {
        let class = unsafe { &*data.cast::<ViewClass<T>>() };
        let original = ScopedViewResult::borrowed(view);
        let view = class.borrow(&original)?
            .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        C::on_click(view.fields(), &original, &view.owner())
    })())
}
fn complete(result: Result<(), CallbackFailure>) -> *mut c_void {
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

unsafe fn write_output<T>(result: Result<T, CallbackFailure>, output: *mut T) -> *mut c_void {
    complete(result.map(|value| unsafe { output.write(value) }))
}

unsafe fn write_nullable<T>(
    result: Result<Option<T>, CallbackFailure>,
    present: *mut bool,
    output: *mut T,
) -> *mut c_void {
    complete(result.map(|value| unsafe {
        present.write(value.is_some());
        if let Some(value) = value {
            output.write(value);
        }
    }))
}

macro_rules! adapter {
    (direct, $slot:ident, ($($argument:ident: $kind:ty),*), $result:ty, $api:literal) => {
        // API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
        pub(super) unsafe extern "C" fn invoke<T: 'static, S: ViewOverrides<T>>(
            data: *const c_void, view: &View<'_>, $($argument: $kind),*
        ) -> *mut c_void {
            let receiver = unsafe { ViewCallback::issue(data, view) };
            complete(S::CALLBACKS.$slot.unwrap()(receiver, $($argument),*))
        }
    };
    (output, $slot:ident, ($($argument:ident: $kind:ty),*), $result:ty, $api:literal) => {
        // API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
        pub(super) unsafe extern "C" fn invoke<T: 'static, S: ViewOverrides<T>>(
            data: *const c_void, view: &View<'_>, $($argument: $kind,)* output: *mut $result,
        ) -> *mut c_void {
            let receiver = unsafe { ViewCallback::issue(data, view) };
            let result = S::CALLBACKS.$slot.unwrap()(receiver, $($argument),*);
            unsafe { write_output(result, output) }
        }
    };
    (canvas, $slot:ident, $args:tt, $result:ty, $api:literal) => {
        // API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
        pub(super) unsafe extern "C" fn invoke<T: 'static, S: ViewOverrides<T>>(
            data: *const c_void, view: &View<'_>, canvas: &native_canvas_sdk_abi::Canvas,
        ) -> *mut c_void {
            let receiver = unsafe { ViewCallback::issue(data, view) };
            complete(S::CALLBACKS.$slot.unwrap()(receiver, Canvas::from_borrowed_api(canvas)))
        }
    };
    (child, $slot:ident, $args:tt, $result:ty, $api:literal) => {
        // API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
        pub(super) unsafe extern "C" fn invoke<T: 'static, S: ViewOverrides<T>>(
            data: *const c_void, view: &View<'_>, child: &Object,
        ) -> *mut c_void {
            let receiver = unsafe { ViewCallback::issue(data, view) };
            let child = ScopedViewResult::borrowed(child);
            complete(S::CALLBACKS.$slot.unwrap()(receiver, &child))
        }
    };
    (context_menu, $slot:ident, $args:tt, $result:ty, $api:literal) => {
        // API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
        pub(super) unsafe extern "C" fn invoke<T: 'static, S: ViewOverrides<T>>(
            data: *const c_void, view: &View<'_>, menu: &Reference,
        ) -> *mut c_void {
            let receiver = unsafe { ViewCallback::issue(data, view) };
            let menu = unsafe { crate::menu::ContextMenu::from_callback_reference(menu) };
            complete(S::CALLBACKS.$slot.unwrap()(receiver, &menu))
        }
    };
    (show_child_menu, $slot:ident, $args:tt, $result:ty, $api:literal) => {
        // API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
        pub(super) unsafe extern "C" fn invoke<T: 'static, S: ViewOverrides<T>>(
            data: *const c_void, view: &View<'_>, child: Option<&Object>, _x: f32, _y: f32, output: *mut bool,
        ) -> *mut c_void {
            let receiver = unsafe { ViewCallback::issue(data, view) };
            let child = child.map(ScopedViewResult::borrowed);
            let result = S::CALLBACKS.$slot.unwrap()(receiver, child.as_ref());
            unsafe { write_output(result, output) }
        }
    };
    (show_child_menu_at, $slot:ident, $args:tt, $result:ty, $api:literal) => {
        // API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
        pub(super) unsafe extern "C" fn invoke<T: 'static, S: ViewOverrides<T>>(
            data: *const c_void, view: &View<'_>, child: Option<&Object>, x: f32, y: f32, output: *mut bool,
        ) -> *mut c_void {
            let receiver = unsafe { ViewCallback::issue(data, view) };
            let child = child.map(ScopedViewResult::borrowed);
            let result = S::CALLBACKS.$slot.unwrap()(receiver, child.as_ref(), x, y);
            unsafe { write_output(result, output) }
        }
    };
    (nullable, $slot:ident, $args:tt, $result:ty, $api:literal) => {
        // API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
        pub(super) unsafe extern "C" fn invoke<T: 'static, S: ViewOverrides<T>>(
            data: *const c_void, view: &View<'_>, present: *mut bool, output: *mut $result,
        ) -> *mut c_void {
            let receiver = unsafe { ViewCallback::issue(data, view) };
            unsafe { write_nullable(S::CALLBACKS.$slot.unwrap()(receiver), present, output) }
        }
    };
    (insets, $slot:ident, $args:tt, $result:ty, $api:literal) => {
        // API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
        pub(super) unsafe extern "C" fn invoke<T: 'static, S: ViewOverrides<T>>(
            data: *const c_void, view: &View<'_>, insets: Option<&WindowInsetsValue>,
            present: *mut bool, output: *mut WindowInsetsValue,
        ) -> *mut c_void {
            let receiver = unsafe { ViewCallback::issue(data, view) };
            unsafe { write_nullable(S::CALLBACKS.$slot.unwrap()(receiver, insets), present, output) }
        }
    };
    (params_xml, $slot:ident, $args:tt, $result:ty, $api:literal) => {
        // API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
        pub(super) unsafe extern "C" fn invoke<T: 'static, S: ViewOverrides<T>>(
            data: *const c_void, view: &View<'_>, context: *const ConstructorContext,
            attributes: *const XmlParserSdkView, output: *mut LayoutParams,
        ) -> *mut c_void {
            let receiver = unsafe { ViewCallback::issue(data, view) };
            let result = S::CALLBACKS.$slot.unwrap()(receiver, unsafe { context.as_ref() },
                unsafe { attributes.as_ref() });
            unsafe { write_output(result, output) }
        }
    };
    (configuration, $slot:ident, $args:tt, $result:ty, $api:literal) => {
        // API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
        pub(super) unsafe extern "C" fn invoke<T: 'static, S: ViewOverrides<T>>(
            data: *const c_void, view: &View<'_>, config: *const Configuration,
        ) -> *mut c_void {
            let receiver = unsafe { ViewCallback::issue(data, view) };
            complete(S::CALLBACKS.$slot.unwrap()(receiver, unsafe { config.as_ref() }))
        }
    };
    (text, $slot:ident, $args:tt, $result:ty, $api:literal) => {
        // API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
        pub(super) unsafe extern "C" fn invoke<T: 'static, S: ViewOverrides<T>>(
            data: *const c_void, view: &View<'_>, text: *const Reference,
            start: i32, before: i32, after: i32,
        ) -> *mut c_void {
            let receiver = unsafe { ViewCallback::issue(data, view) };
            let text = unsafe { text.as_ref().map(|value| CharSequence::from_reference(value.clone())) };
            complete(S::CALLBACKS.$slot.unwrap()(receiver, text.as_ref(), start, before, after))
        }
    };
    (colors, $slot:ident, $args:tt, $result:ty, $api:literal) => {
        // API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
        pub(super) unsafe extern "C" fn invoke<T: 'static, S: ViewOverrides<T>>(
            data: *const c_void, view: &View<'_>, colors: *const c_void,
        ) -> *mut c_void {
            let receiver = unsafe { ViewCallback::issue(data, view) };
            let colors = NonNull::new(colors.cast_mut())
                .map(|value| unsafe { ColorStateList::from_borrowed_handle(value) });
            complete(S::CALLBACKS.$slot.unwrap()(receiver, colors))
        }
    };
    (delegate, $slot:ident, $args:tt, $result:ty, $api:literal) => {
        // API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
        pub(super) unsafe extern "C" fn invoke<T: 'static, S: ViewOverrides<T>>(
            data: *const c_void, view: &View<'_>, delegate: *const Reference,
        ) -> *mut c_void {
            let receiver = unsafe { ViewCallback::issue(data, view) };
            let delegate = unsafe { delegate.as_ref().map(|value| AccessibilityDelegate::from_borrowed(value)) };
            complete(S::CALLBACKS.$slot.unwrap()(receiver, delegate.as_ref()))
        }
    };
    (state, $slot:ident, $args:tt, $result:ty, $api:literal) => {
        // API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
        pub(super) unsafe extern "C" fn invoke<T: 'static, S: ViewOverrides<T>>(
            data: *const c_void, view: &View<'_>, extra: i32, present: *mut bool, output: *mut Reference,
        ) -> *mut c_void {
            let receiver = unsafe { ViewCallback::issue(data, view) };
            let result = S::CALLBACKS.$slot.unwrap()(receiver, extra)
                .map(|state| state.map(|state| state.0));
            unsafe { write_nullable(result, present, output) }
        }
    };
    (rectangle, $slot:ident, $args:tt, $result:ty, $api:literal) => {
        // API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
        pub(super) unsafe extern "C" fn invoke<T: 'static, S: ViewOverrides<T>>(
            data: *const c_void, view: &View<'_>, child: &Object, bounds: *mut i32,
            immediate: bool, scrolled: *mut bool,
        ) -> *mut c_void {
            let receiver = unsafe { ViewCallback::issue(data, view) };
            let child = ScopedViewResult::borrowed(child);
            let bounds = unsafe { &mut *bounds.cast::<[i32;4]>() };
            let result = S::CALLBACKS.$slot.unwrap()(receiver, &child, bounds, immediate);
            unsafe { write_output(result, scrolled) }
        }
    };
}

macro_rules! optional_result {
    (nullable, $result:ty) => { Option<$result> };
    (insets, $result:ty) => { Option<$result> };
    (state, $result:ty) => { Option<$result> };
    ($adapter:ident, $result:ty) => { $result };
}

macro_rules! view_callbacks {
    ($($adapter:ident $slot:ident($($argument:ident: $kind:ty),*) -> $result:ty = $api:literal;)*) => {
        /// Safe overrides for a typed View declaration, using the original method slots.
        #[allow(clippy::type_complexity)]
        pub struct ViewCallbacks<T> {
            $(#[doc = $api]
            pub $slot: Option<fn(ViewCallback<'_, T>, $($kind),*)
                -> Result<optional_result!($adapter, $result), CallbackFailure>>,)*
        }

        impl<T> ViewCallbacks<T> {
            /// Every method inherits the original superclass behavior.
            pub const INHERITED: Self = Self { $($slot: None,)* };
        }

        /// The concrete subclass selects its overrides once when it is declared.
        pub trait ViewOverrides<T> {
            /// Original override set for this subclass.
            const CALLBACKS: ViewCallbacks<T>;
            /// Original ViewGroup nested-scroll overrides. Each absent method inherits the base.
            const NESTED_SCROLL: super::NestedScrollCallbacks<T> = super::NestedScrollCallbacks::INHERITED;
        }

        fn install<T: 'static, S: ViewOverrides<T>>(operations: &mut ClassOperations) {
            // The declaration starts with all methods inherited. The compiler folds
            // each associated constant and only emits stores for overridden methods.
            $(if S::CALLBACKS.$slot.is_some() {
                operations.$slot = Some($slot::invoke::<T, S> as _);
            })*
            if let Some(callback) = super::nested_scroll_callbacks::callback::<T, S>() {
                operations.nested_scroll_parent = Some(callback);
            }
        }

        $(mod $slot {
            use super::*;
            adapter!($adapter, $slot, ($($argument: $kind),*), $result, $api);
        })*
    };
}

view_callbacks! {
    direct on_measure(width:i32, height:i32) -> () = "M:android.view.View#onMeasure(int,int)";
    direct on_layout(changed:bool, left:i32, top:i32, right:i32, bottom:i32) -> () = "M:android.view.View#onLayout(boolean,int,int,int,int)";
    direct on_size_changed(width:i32, height:i32, old_width:i32, old_height:i32) -> () = "M:android.view.View#onSizeChanged(int,int,int,int)";
    canvas on_draw(canvas:&Canvas) -> () = "M:android.view.View#onDraw(android.graphics.Canvas)";
    canvas dispatch_draw(canvas:&Canvas) -> () = "M:android.view.View#dispatchDraw(android.graphics.Canvas)";
    canvas draw(canvas:&Canvas) -> () = "M:android.view.View#draw(android.graphics.Canvas)";
    direct on_finish_inflate() -> () = "M:android.view.View#onFinishInflate()";
    context_menu on_create_context_menu(menu:&crate::menu::ContextMenu) -> () = "M:android.view.View#onCreateContextMenu(android.view.ContextMenu)";
    show_child_menu show_context_menu_for_child(child:Option<&ScopedViewResult<'_>>) -> bool = "M:android.view.ViewGroup#showContextMenuForChild(android.view.View)";
    show_child_menu_at show_context_menu_for_child_at(child:Option<&ScopedViewResult<'_>>, x:f32, y:f32) -> bool = "M:android.view.ViewGroup#showContextMenuForChild(android.view.View,float,float)";
    direct on_attached_to_window() -> () = "M:android.view.View#onAttachedToWindow()";
    direct on_detached_from_window() -> () = "M:android.view.View#onDetachedFromWindow()";
    direct on_window_focus_changed(focused:bool) -> () = "M:android.view.View#onWindowFocusChanged(boolean)";
    direct on_window_visibility_changed(visibility:i32) -> () = "M:android.view.View#onWindowVisibilityChanged(int)";
    direct on_visibility_aggregated(visible:bool) -> () = "M:android.view.View#onVisibilityAggregated(boolean)";
    output on_set_alpha(alpha:i32) -> bool = "M:android.view.View#onSetAlpha(int)";
    direct set_background_color(color:u32) -> () = "M:android.view.View#setBackgroundColor(int)";
    direct on_visibility_changed(child:&View<'_>, visibility:i32) -> () = "M:android.view.View#onVisibilityChanged(android.view.View,int)";
    child on_view_added(child:&ScopedViewResult<'_>) -> () = "M:android.view.ViewGroup#onViewAdded(android.view.View)";
    child on_view_removed(child:&ScopedViewResult<'_>) -> () = "M:android.view.ViewGroup#onViewRemoved(android.view.View)";
    output check_layout_params(params:&LayoutParams) -> bool = "M:android.view.ViewGroup#checkLayoutParams(android.view.ViewGroup.LayoutParams)";
    output copy_layout_params(params:&LayoutParams) -> LayoutParams = "M:android.view.ViewGroup#generateLayoutParams(android.view.ViewGroup.LayoutParams)";
    direct set_text_color(color:u32) -> () = "M:android.widget.TextView#setTextColor(int)";
    colors set_text_color_list(colors:Option<ColorStateList>) -> () = "M:android.widget.TextView#setTextColor(android.content.res.ColorStateList)";
    text on_text_changed(text:Option<&CharSequence>, start:i32, before:i32, after:i32) -> () = "M:android.widget.TextView#onTextChanged(java.lang.CharSequence,int,int,int)";
    state on_create_drawable_state(extra:i32) -> DrawableState = "M:android.view.View#onCreateDrawableState(int)";
    delegate set_accessibility_delegate(delegate:Option<&AccessibilityDelegate>) -> () = "M:android.view.View#setAccessibilityDelegate(android.view.View.AccessibilityDelegate)";
    direct request_layout() -> () = "M:android.view.View#requestLayout()";
    output verify_drawable(drawable:&DrawableValue) -> bool = "M:android.view.View#verifyDrawable(android.graphics.drawable.Drawable)";
    direct on_scroll_changed(x:i32, y:i32, old_x:i32, old_y:i32) -> () = "M:android.view.View#onScrollChanged(int,int,int,int)";
    direct compute_scroll() -> () = "M:android.view.View#computeScroll()";
    output compute_horizontal_scroll_range() -> i32 = "M:android.view.View#computeHorizontalScrollRange()";
    output compute_horizontal_scroll_offset() -> i32 = "M:android.view.View#computeHorizontalScrollOffset()";
    output compute_horizontal_scroll_extent() -> i32 = "M:android.view.View#computeHorizontalScrollExtent()";
    output compute_vertical_scroll_range() -> i32 = "M:android.view.View#computeVerticalScrollRange()";
    output compute_vertical_scroll_offset() -> i32 = "M:android.view.View#computeVerticalScrollOffset()";
    output compute_vertical_scroll_extent() -> i32 = "M:android.view.View#computeVerticalScrollExtent()";
    output get_child_drawing_order(count:i32, index:i32) -> i32 = "M:android.view.ViewGroup#getChildDrawingOrder(int,int)";
    nullable generate_default_layout_params() -> LayoutParams = "M:android.view.ViewGroup#generateDefaultLayoutParams()";
    params_xml generate_layout_params(context:Option<&ConstructorContext>, attributes:Option<&XmlParserSdkView>) -> LayoutParams = "M:android.view.ViewGroup#generateLayoutParams(android.util.AttributeSet)";
    insets on_apply_window_insets(insets:Option<&WindowInsetsValue>) -> WindowInsetsValue = "M:android.view.View#onApplyWindowInsets(android.view.WindowInsets)";
    insets dispatch_apply_window_insets(insets:Option<&WindowInsetsValue>) -> WindowInsetsValue = "M:android.view.View#dispatchApplyWindowInsets(android.view.WindowInsets)";
    direct set_padding(left:i32, top:i32, right:i32, bottom:i32) -> () = "M:android.view.View#setPadding(int,int,int,int)";
    direct on_rtl_properties_changed(direction:i32) -> () = "M:android.view.View#onRtlPropertiesChanged(int)";
    output dispatch_touch_event(event:BorrowedMotionEvent<'_>) -> bool = "M:android.view.View#dispatchTouchEvent(android.view.MotionEvent)";
    output on_touch_event(event:BorrowedMotionEvent<'_>) -> bool = "M:android.view.View#onTouchEvent(android.view.MotionEvent)";
    output intercept_touch_event(event:BorrowedMotionEvent<'_>) -> bool = "M:android.view.ViewGroup#onInterceptTouchEvent(android.view.MotionEvent)";
    direct request_disallow_intercept(disallow:bool) -> () = "M:android.view.ViewParent#requestDisallowInterceptTouchEvent(boolean)";
    output filter_touch_event(event:BorrowedMotionEvent<'_>) -> bool = "M:android.view.View#onFilterTouchEventForSecurity(android.view.MotionEvent)";
    direct cancel_long_press() -> () = "M:android.view.View#cancelLongPress()";
    configuration on_configuration_changed(configuration:Option<&Configuration>) -> () = "M:android.view.View#onConfigurationChanged(android.content.res.Configuration)";
    direct set_visibility(visibility:i32) -> () = "M:android.view.View#setVisibility(int)";
    output dispatch_key_event(event:BorrowedKeyEvent<'_>) -> bool = "M:android.view.View#dispatchKeyEvent(android.view.KeyEvent)";
    output on_key_shortcut(event:BorrowedKeyEvent<'_>) -> bool = "M:android.view.View#onKeyShortcut(int,android.view.KeyEvent)";
    direct on_action_view_expanded() -> () = "M:android.view.CollapsibleActionView#onActionViewExpanded()";
    direct on_action_view_collapsed() -> () = "M:android.view.CollapsibleActionView#onActionViewCollapsed()";
    direct set_checked(checked:bool) -> () = "M:android.widget.Checkable#setChecked(boolean)";
    output is_checked() -> bool = "M:android.widget.Checkable#isChecked()";
    direct toggle_checked() -> () = "M:android.widget.Checkable#toggle()";
    output dispatch_key_event_pre_ime(event:BorrowedKeyEvent<'_>) -> bool = "M:android.view.View#dispatchKeyEventPreIme(android.view.KeyEvent)";
    rectangle request_child_rectangle_on_screen(child:&ScopedViewResult<'_>, rect:&mut [i32;4], immediate:bool) -> bool = "M:android.view.ViewGroup#requestChildRectangleOnScreen(android.view.View,android.graphics.Rect,boolean)";
}
