// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless public View API transport; APPs never adopt a Rust View allocation.
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
#[cfg(native_framework_libcore)]
use crate::native_motion_event_client;
use native_motion_event_client::BorrowedMotionEvent;
#[cfg(native_framework_libcore)]
use crate::native_key_event_client;
use native_key_event_client::BorrowedKeyEvent;
use std::ffi::c_void;
mod fading_edge_client;
mod object_client;
mod typed_view;
pub use typed_view::{
    DeclaredViewConstructor, DeclaredViewFactory, OwnedView, TypedView, ViewClass, ViewInterfaces, ViewOwner,
};
#[doc(hidden)]
pub use object_abi::TransferredView;
mod typed_view_callbacks;
pub use typed_view_callbacks::{DrawableState, ViewCallback, ViewCallbacks, ViewClick, ViewDeclaration, ViewOverrides};
mod nested_scroll_callback_abi;
mod nested_scroll_callbacks;
pub use nested_scroll_callbacks::NestedScrollCallbacks;
mod item_listener_client;
pub use item_listener_client::{AttachAction, AttachListener, ClickAction, ClickListener, FocusAction, FocusListener,
    DrawAction, HierarchyAction, InsetsAction, LongClickAction, LongClickListener, OutlineAction, PreDrawAction,
    TouchAction, TouchDispatch, TouchListener, WindowChangeAction};
mod capture_client;
pub use capture_client::ViewCaptureRead;
#[path="object_abi.rs"]
pub mod object_abi;
/// Typed SDK return and owner-thread handoff for Shell's detached starting content.
mod splash_content_client;
pub use splash_content_client::{SplashContent, SplashContentParams};
pub use object_abi::View;
mod autofill_client;
pub use autofill_client::AutofillValue;
mod nested_scroll_client;
mod overlay_client;
pub use overlay_client::{ViewGroupOverlay, ViewOverlay};
use object_abi::WindowInsetsValue;
mod declared_fields;
mod layout_params_client;
mod group_client;
pub use group_client::LayoutChangeListener;
pub use group_client::ViewParent;
#[path="accessibility_delegate_abi.rs"]
mod accessibility_delegate_abi;
mod accessibility_delegate_client;
pub use accessibility_delegate_client::{AccessibilityDelegate, AccessibilityDelegateClass, AccessibilityDelegateMember};
mod tag_client;
mod tag_value;
pub use tag_value::ViewTag;
mod keyed_tags_client;
mod window_state_client;
pub use keyed_tags_client::{KeyedTag, ViewTagClass, ViewTagEquality};
pub use layout_params_client::{LayoutParams, LayoutParamsClass, LayoutParamsDeclaration};
#[path = "../../scroll_view/src/client.rs"]
pub mod scroll_view;
#[path = "../../toolbar/src/action_menu/client.rs"]
pub mod action_menu_view;
#[path = "../../toolbar/src/client.rs"]
pub mod toolbar;
#[path = "../../toolbar/src/action_mode_client.rs"]
pub mod action_mode;
#[path = "../../adapter/src/list_view/client.rs"]
pub mod list_view;
#[path = "../../popup_window/src/list_popup_client.rs"]
pub mod list_popup_window;
#[path = "../../popup_window/src/client.rs"]
pub mod popup_window;
#[path = "../../transition/src/client.rs"]
pub mod transition;
mod tooltip_client;
#[path = "../../menu/src/client.rs"]
pub mod menu;
#[path = "../../adapter/src/client.rs"]
pub mod adapter;
pub use object_client::{ScopedViewResult, ViewResult, ViewMember, ViewWeak, ViewFieldRead, ConstructorContext, ContentResolverLookup, ViewObjectResult,
    ContextClass,ContextComponent,MainValueFactory,OwnerBackedge,
    MainLocalValue,MainLocalBinding};
#[path = "class_abi.rs"]
mod class_abi;
#[path="attach_listener_abi.rs"]
mod attach_listener_abi;
pub mod hierarchy_listener_abi;
pub mod item_listener_abi;
pub mod outline_provider_abi;
pub mod observer_listener_abi;
pub mod runnable_abi;
mod observer_client;
pub use observer_client::ViewTreeObserver;
extern "C" {
    fn native_view_sdk_get_context(view:*const Reference,output:*mut ConstructorContext)->*mut c_void;
    fn native_view_sdk_set_trace_layout_steps(enabled: bool);
    fn native_view_sdk_set_traced_request_layout_class(value: *const u16, length: usize);
    fn native_view_sdk_get_system_ui_visibility(view: *const Reference, output: *mut i32) -> *mut c_void;
    fn native_view_sdk_set_system_ui_visibility(view: *const Reference, visibility: i32) -> *mut c_void;
    fn native_view_sdk_get_alpha(view: *const Reference, output: *mut f32) -> *mut c_void;
    fn native_view_sdk_set_alpha(view: *const Reference, value: f32) -> *mut c_void;
    fn native_view_sdk_get_background(view: *const Reference,
        present: *mut bool, output: *mut native_drawable_client::class_abi::DrawableValue) -> *mut c_void;
    fn native_view_sdk_super_set_background_color(view: *const Reference, color: u32) -> *mut c_void;
    fn native_view_sdk_set_focusable(view: *const Reference, focusable: bool) -> *mut c_void;
    fn native_view_sdk_get_visibility(view: *const Reference, output: *mut i32) -> *mut c_void;
    fn native_view_sdk_invalidate(view: *const Reference) -> *mut c_void;
    fn native_view_sdk_super_on_visibility_aggregated(view: *const Reference, visible: bool) -> *mut c_void;
    fn native_view_sdk_animate(view: *const Reference, output: *mut Reference) -> *mut c_void;
    fn native_view_property_animator_alpha(animator: *const Reference, value: f32) -> *mut c_void;
    fn native_view_property_animator_set_duration(animator: *const Reference, value: i64) -> *mut c_void;
    fn native_view_property_animator_start_delay(animator: *const Reference, delay: i64) -> *mut c_void;
    fn native_view_property_animator_end_action(animator: *const Reference,
        action: *const runnable_abi::Runnable<'_>) -> *mut c_void;
    fn native_view_property_animator_set_interpolator(animator: *const Reference, value: *const c_void) -> *mut c_void;
    fn native_view_property_animator_start(animator: *const Reference) -> *mut c_void;
    fn native_view_property_animator_cancel(animator: *const Reference) -> *mut c_void;
}

/// Original View process-global layout-trace setter, not an SDK field copy.
pub fn set_trace_layout_steps(enabled: bool) {
    unsafe { native_view_sdk_set_trace_layout_steps(enabled); }
}
/// Original nullable request-layout class setter. Concrete matching stays in View.
pub fn set_traced_request_layout_class(value: Option<&[u16]>) {
    unsafe { native_view_sdk_set_traced_request_layout_class(value.map_or(std::ptr::null(), <[u16]>::as_ptr),
        value.map_or(0, <[u16]>::len)); }
}

/// A complete View lease that exposes only the original cross-thread View.post.
#[derive(Clone)]
pub struct ViewPoster(SharedReference);

/// Retains an independently accepted View through a deferred owner callback.
pub struct ViewCallbackSource {
    view: SharedReference,
    owner: std::thread::ThreadId,
}

impl ViewCallbackSource {
    /// The complete View retained for work accepted by another thread.
    pub fn retained_shared_reference(&self) -> &SharedReference { &self.view }

    /// The same retained receiver lease for an original deferred message or registration.
    pub fn retained_reference(&self) -> &Reference { self.view.as_reference() }

    /// Reads the retained View's original Context for a deferred callback.
    /// View.getContext is a final field read and can run on the callback's thread.
    pub fn context(&self) -> Result<ConstructorContext, CallbackFailure> {
        view_context(self.view.as_reference())
    }

    /// Borrows the retained View on its issuing thread for this invocation.
    pub fn with_view<R>(&self, call: impl FnOnce(&View<'_>) -> Result<R, CallbackFailure>)
        -> Result<R, CallbackFailure> {
        if std::thread::current().id() != self.owner {
            return Err(CallbackFailure::new(native_handler_runtime::LooperError::WrongThread));
        }
        let view = View::issue(self.view.as_reference().clone(), self);
        if view.handler()?.is_some_and(|handler| !handler.is_current_thread()) {
            return Err(CallbackFailure::new(native_handler_runtime::LooperError::WrongThread));
        }
        call(&view)
    }
}

impl ViewPoster {
    /// Enqueues the same Runnable on the existing attached or detached View queue.
    pub fn post(&self, runnable: Option<&native_handler_runtime::runnable_abi::SharedRunnable<'_>>)
        -> Result<bool, CallbackFailure>
    {
        extern "C" {
            fn native_view_sdk_post_delayed(view: *const Reference,
                runnable: *const native_handler_runtime::runnable_abi::Runnable,
                delay: i64, accepted: *mut bool) -> *mut c_void;
        }
        let descriptor = runnable.map(|runnable| runnable.descriptor());
        let runnable = descriptor.as_ref().map_or(std::ptr::null(), std::ptr::from_ref);
        let mut accepted = false;
        unsafe { result(native_view_sdk_post_delayed(self.0.as_reference(), runnable, 0, &mut accepted))?; }
        Ok(accepted)
    }
}

fn view_context(view: &Reference) -> Result<ConstructorContext, CallbackFailure> {
    let mut output = std::mem::MaybeUninit::uninit();
    unsafe {
        result(native_view_sdk_get_context(view, output.as_mut_ptr()))?;
        Ok(output.assume_init())
    }
}

impl View<'static> {
    /// Retains this View for posting from an independent thread.
    pub fn poster(&self) -> ViewPoster {
        ViewPoster(unsafe { SharedReference::from_owned(self.0.clone()) })
    }

    /// Captures this existing independent lease for deferred use on the same View owner.
    pub fn callback_source(&self) -> ViewCallbackSource {
        ViewCallbackSource {
            view: unsafe { SharedReference::from_owned(self.0.clone()) },
            owner: std::thread::current().id(),
        }
    }
}

/// Stores the original weak Drawable callback. A present View carries its owner-thread
/// lease, and the Framework updates only the synchronized weak field, without a callback.
pub fn set_drawable_view_callback(
    drawable: &native_drawable_client::Drawable,
    view: Option<&View<'_>>,
) -> Result<(), CallbackFailure> {
    extern "C" {
        fn native_drawable_sdk_set_view_callback(
            drawable: *const Reference,
            view: *const Reference,
        ) -> *mut c_void;
    }
    let reference = view.map_or(std::ptr::null(), |view| view.as_reference());
    unsafe { result(native_drawable_sdk_set_view_callback(drawable.as_reference(), reference)) }
}

impl View<'_> {
    /// Indicator at the top of the viewport when content remains above it.
    pub const SCROLL_INDICATOR_TOP: i32 = 1;
    /// Indicator at the bottom of the viewport when content remains below it.
    pub const SCROLL_INDICATOR_BOTTOM: i32 = 2;
    /// Indicator at the physical left edge.
    pub const SCROLL_INDICATOR_LEFT: i32 = 4;
    /// Indicator at the physical right edge.
    pub const SCROLL_INDICATOR_RIGHT: i32 = 8;
    /// Indicator at the leading edge in the View's layout direction.
    pub const SCROLL_INDICATOR_START: i32 = 16;
    /// Indicator at the trailing edge in the View's layout direction.
    pub const SCROLL_INDICATOR_END: i32 = 32;

    /// Replaces the enabled scroll indicators on this View's owner Looper.
    pub fn set_scroll_indicators(&self, indicators: i32) -> Result<(), CallbackFailure> {
        self.set_scroll_indicators_masked(indicators, -1)
    }

    /// Updates only the indicator bits selected by the mask.
    pub fn set_scroll_indicators_masked(&self, indicators: i32, mask: i32) -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_view_sdk_set_scroll_indicators(view: *const Reference, indicators: i32, mask: i32) -> *mut c_void;
        }
        unsafe { result(native_view_sdk_set_scroll_indicators(self.as_reference(), indicators, mask)) }
    }

    /// Reads the enabled scroll indicators, preserving START and END as supplied.
    pub fn scroll_indicators(&self) -> Result<i32, CallbackFailure> {
        extern "C" {
            fn native_view_sdk_scroll_indicators(view: *const Reference, output: *mut i32) -> *mut c_void;
        }
        let mut output = 0;
        unsafe { result(native_view_sdk_scroll_indicators(self.as_reference(), &mut output))? };
        Ok(output)
    }

    /// Original single ViewGroup hierarchy listener field, not a new observer list.
    /// # Safety
    /// Same actual group/MAIN caller; descriptor fields describe this listener.
    unsafe fn set_on_hierarchy_change_listener(&self,listener:Option<&hierarchy_listener_abi::Listener>)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_group_sdk_set_hierarchy_listener(view:*const Reference,
            listener:*const hierarchy_listener_abi::Listener)->*mut c_void;}
        result(native_view_group_sdk_set_hierarchy_listener(self.as_reference(),listener.map_or(std::ptr::null(),|value|value)))
    }
    /// Original ViewGroup's same mGroupFlags focusability bits.
    pub fn descendant_focusability(&self)->Result<i32,CallbackFailure>{
        extern "C"{fn native_view_sdk_descendant_focusability(view:*const Reference,output:*mut i32)->*mut c_void;}
        unsafe {
            let mut output=0;result(native_view_sdk_descendant_focusability(&self.0,&mut output))?;Ok(output)
        }
    }
    /// Original static getDefaultSize; no APP copy of MeasureSpec policy.
    pub fn default_size(size:i32,spec:i32)->i32{
        extern "C"{fn native_view_sdk_default_size(size:i32,spec:i32)->i32;}
        unsafe{native_view_sdk_default_size(size,spec)}
    }
    /// Original minimum including the SAME current Drawable's minimum width.
    pub fn suggested_minimum_width(&self)->Result<i32,CallbackFailure>{
        extern "C"{fn native_view_sdk_suggested_minimum_width(view:*const Reference,output:*mut i32)->*mut c_void;}
        let mut output=0;
        unsafe { result(native_view_sdk_suggested_minimum_width(&self.0,&mut output))?; }
        Ok(output)
    }
    /// Same concrete View's Object.hashCode, not a metadata/lease address hash.
    pub fn identity_hash_code(&self)->Result<i32,CallbackFailure>{
        extern "C"{fn native_view_sdk_identity_hash_code(view:*const Reference,output:*mut i32)->*mut c_void;}
        let mut output=0;unsafe{result(native_view_sdk_identity_hash_code(&self.0,&mut output))?;}Ok(output)
    }
    /// Original same-View selection transition and callback order.
    pub fn set_selected(&self,selected:bool)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_set_selected(view:*const Reference,selected:bool)->*mut c_void;}
        unsafe { result(native_view_sdk_set_selected(&self.0, selected)) }
    }
    /// Original nullable Rect copy into View and its real RenderNode staging clip.
    pub fn set_clip_bounds(&self,bounds:Option<&native_rect_client::Rect>)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_set_clip_bounds(view:*const Reference,bounds:*const Reference)->*mut c_void;}
        unsafe {
            result(native_view_sdk_set_clip_bounds(&self.0,bounds.map_or(std::ptr::null(),|bounds|bounds.as_reference())))
        }
    }
    /// Original View superclass policy, with its owned nullable Insets result.
    pub fn on_apply_window_insets_super(&self, insets: Option<&WindowInsetsValue>)
        -> Result<Option<WindowInsetsValue>, CallbackFailure> {
        extern "C" {
            fn native_view_sdk_super_on_apply_insets(view: *const Reference, insets: Option<&WindowInsetsValue>,
                present: *mut bool, output: *mut WindowInsetsValue) -> *mut c_void;
        }
        let mut present = false;
        let mut output = std::mem::MaybeUninit::uninit();
        unsafe {
            result(native_view_sdk_super_on_apply_insets(&self.0, insets, &mut present, output.as_mut_ptr()))?;
            Ok(present.then(|| output.assume_init()))
        }
    }
    /// Original mScrollCache-null short circuit, not a locally cached false.
    pub fn awaken_scroll_bars(&self)->Result<bool,CallbackFailure>{
        extern "C"{fn native_view_sdk_awaken_scroll_bars(view:*const Reference,out:*mut bool)->*mut c_void;}
        let mut output=false;
        unsafe { result(native_view_sdk_awaken_scroll_bars(&self.0,&mut output))?; }
        Ok(output)
    }
    /// Original nullable WindowInsets from this View's actual attached Root.
    pub fn root_window_insets(&self)->Result<Option<WindowInsetsValue>,CallbackFailure>{
        extern "C"{fn native_view_sdk_root_window_insets(view:*const Reference,present:*mut bool,out:*mut WindowInsetsValue)->*mut c_void;}
        unsafe {
            let mut present=false;let mut output=std::mem::MaybeUninit::uninit();
            result(native_view_sdk_root_window_insets(&self.0,&mut present,output.as_mut_ptr()))?;
            Ok(if present{Some(output.assume_init())}else{None})
        }
    }
    /// Same original mScrollX and mScrollY fields.
    pub fn scroll(&self)->Result<[i32;2],CallbackFailure>{
        extern "C"{fn native_view_sdk_scroll(view:*const Reference,output:*mut i32)->*mut c_void;}
        let mut output=[0;2];unsafe{result(native_view_sdk_scroll(&self.0,output.as_mut_ptr()))?;}Ok(output)
    }
    /// Original virtual onScrollChanged; does not store new scroll fields.
    pub fn on_scroll_changed(&self,x:i32,y:i32,old_x:i32,old_y:i32)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_on_scroll_changed(view:*const Reference,x:i32,y:i32,old_x:i32,old_y:i32)->*mut c_void;}
        unsafe { result(native_view_sdk_on_scroll_changed(&self.0,x,y,old_x,old_y)) }
    }
    /// Original current legacy Animation clear/null prefix and parent invalidation.
    pub fn clear_animation(&self)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_clear_animation(view:*const Reference)->*mut c_void;}
        unsafe { result(native_view_sdk_clear_animation(&self.0)) }
    }
    /// Original nullable attached display, not the constructor Context's display.
    pub fn display(&self)->Result<Option<native_display_client::Display>,CallbackFailure>{
        extern "C"{fn native_view_sdk_display(input:*const Reference,present:*mut bool,
            output:*mut native_display_client::Display)->*mut c_void;}
        let mut present=false;let mut output=std::mem::MaybeUninit::uninit();
        unsafe{result(native_view_sdk_display(&self.0,&mut present,output.as_mut_ptr()))?;
            Ok(if present{Some(output.assume_init())}else{None})}
    }
    /// Original concrete View/ViewGroup transient-state query.
    pub fn has_transient_state(&self)->Result<bool,CallbackFailure>{
        extern "C"{fn native_view_sdk_has_transient_state(input:*const Reference,output:*mut bool)->*mut c_void;}
        let mut output=false;unsafe{result(native_view_sdk_has_transient_state(&self.0,&mut output))?;}Ok(output)
    }
    /// Original runtime View.isInEditMode virtual.
    pub fn is_in_edit_mode(&self)->Result<bool,CallbackFailure>{
        extern "C"{fn native_view_sdk_is_in_edit_mode(input:*const Reference,output:*mut bool)->*mut c_void;}
        let mut output=false;unsafe{result(native_view_sdk_is_in_edit_mode(&self.0,&mut output))?;}Ok(output)
    }
    /// Original same TransformationInfo Matrix, updated from the same RenderNode.
    pub fn matrix(&self)->Result<native_graphics_matrix_sdk::Matrix,CallbackFailure>{
        extern "C"{fn native_view_sdk_matrix(input:*const Reference,output:*mut Reference)->*mut c_void;}
        unsafe {
            let mut output=std::mem::MaybeUninit::uninit();result(native_view_sdk_matrix(&self.0,output.as_mut_ptr()))?;
            Ok(native_graphics_matrix_sdk::Matrix::from_reference(output.assume_init()))
        }
    }
    /// Original isLayoutRequested flag on this same View.
    pub fn is_layout_requested(&self)->Result<bool,CallbackFailure>{
        extern "C"{fn native_view_sdk_is_layout_requested(view:*const Reference,out:*mut bool)->*mut c_void;}
        let mut value=false;unsafe{result(native_view_sdk_is_layout_requested(&self.0,&mut value))?;}Ok(value)
    }
    /// Original getMinimumWidth value, not a suggested-minimum replacement.
    pub fn minimum_width(&self)->Result<i32,CallbackFailure>{
        extern "C"{fn native_view_sdk_minimum_width(view:*const Reference,out:*mut i32)->*mut c_void;}
        let mut value=0;unsafe{result(native_view_sdk_minimum_width(&self.0,&mut value))?;}Ok(value)
    }
    /// Original getMinimumHeight value, not a suggested-minimum replacement.
    pub fn minimum_height(&self)->Result<i32,CallbackFailure>{
        extern "C"{fn native_view_sdk_minimum_height(view:*const Reference,out:*mut i32)->*mut c_void;}
        let mut value=0;unsafe{result(native_view_sdk_minimum_height(&self.0,&mut value))?;}Ok(value)
    }
    /// Original View.setMinimumHeight on this same View.
    pub fn set_minimum_height(&self, height: i32) -> Result<(), CallbackFailure> {
        extern "C" { fn native_view_sdk_set_minimum_height(view: *const Reference, height: i32) -> *mut c_void; }
        unsafe { result(native_view_sdk_set_minimum_height(&self.0, height)) }
    }
    /// Original View.setElevation on this same View and its RenderNode.
    pub fn set_elevation(&self, elevation: f32) -> Result<(), CallbackFailure> {
        extern "C" { fn native_view_sdk_set_elevation(view: *const Reference, elevation: f32) -> *mut c_void; }
        unsafe { result(native_view_sdk_set_elevation(&self.0, elevation)) }
    }
    /// Original View.setClipToOutline on this same View and its RenderNode.
    pub fn set_clip_to_outline(&self, clip: bool) -> Result<(), CallbackFailure> {
        extern "C" { fn native_view_sdk_set_clip_to_outline(view: *const Reference, clip: bool) -> *mut c_void; }
        unsafe { result(native_view_sdk_set_clip_to_outline(&self.0, clip)) }
    }
    /// Original View.setOnApplyWindowInsetsListener on this same View.
    /// # Safety
    /// Same hierarchy/MAIN owner and independently resident declaring image.
    unsafe fn set_on_apply_window_insets_listener(
        &self,
        listener: Option<&item_listener_abi::ApplyWindowInsetsListener>,
    ) -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_view_sdk_set_on_apply_window_insets_listener(
                view: *const Reference,
                listener: *const item_listener_abi::ApplyWindowInsetsListener,
            ) -> *mut c_void;
        }
        result(native_view_sdk_set_on_apply_window_insets_listener(
            &self.0,
            listener.map_or(std::ptr::null(), |value| value),
        ))
    }
    /// Original resolved layout direction of this same View.
    pub fn layout_direction(&self)->Result<i32,CallbackFailure>{
        extern "C"{fn native_view_sdk_layout_direction(view:*const Reference,out:*mut i32)->*mut c_void;}
        let mut value=0;unsafe{result(native_view_sdk_layout_direction(&self.0,&mut value))?;}Ok(value)
    }
    /// Original hasFocus query, including this same class's group behavior.
    pub fn has_focus(&self)->Result<bool,CallbackFailure>{
        extern "C"{fn native_view_sdk_has_focus(view:*const Reference,out:*mut bool)->*mut c_void;}
        let mut value=false;unsafe{result(native_view_sdk_has_focus(&self.0,&mut value))?;}Ok(value)
    }
    /// Original hasFocusable query without caching child or focusability state.
    pub fn has_focusable(&self)->Result<bool,CallbackFailure>{
        extern "C"{fn native_view_sdk_has_focusable(view:*const Reference,out:*mut bool)->*mut c_void;}
        let mut value=false;unsafe{result(native_view_sdk_has_focusable(&self.0,&mut value))?;}Ok(value)
    }
    /// Sets this View’s original scroll-container flag.
    pub fn set_scroll_container(&self,value:bool)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_set_scroll_container(view:*const Reference,value:bool)->*mut c_void;}
        unsafe {
            result(native_view_sdk_set_scroll_container(&self.0,value))
        }
    }
    /// Applies both original View focusability flags.
    pub fn set_focusable_in_touch_mode(&self,value:bool)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_set_focusable_in_touch_mode(view:*const Reference,value:bool)->*mut c_void;}
        unsafe {
            result(native_view_sdk_set_focusable_in_touch_mode(&self.0,value))
        }
    }
    /// Original getOverScrollMode value from this same View.
    pub fn over_scroll_mode(&self)->Result<i32,CallbackFailure>{
        extern "C"{fn native_view_sdk_over_scroll_mode(view:*const Reference,out:*mut i32)->*mut c_void;}
        let mut value=0;unsafe{result(native_view_sdk_over_scroll_mode(&self.0,&mut value))?;}Ok(value)
    }
    /// Original getImportantForAutofill mode on this same View.
    pub fn important_for_autofill(&self)->Result<i32,CallbackFailure>{
        extern "C"{fn native_view_sdk_important_for_autofill(view:*const Reference,out:*mut i32)->*mut c_void;}
        let mut value=0;unsafe{result(native_view_sdk_important_for_autofill(&self.0,&mut value))?;}Ok(value)
    }
    /// Original setImportantForAutofill call, retaining owner validation and effects.
    pub fn set_important_for_autofill(&self,value:i32)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_set_important_for_autofill(view:*const Reference,value:i32)->*mut c_void;}
        unsafe{result(native_view_sdk_set_important_for_autofill(&self.0,value))}
    }
    /// Original getImportantForAccessibility mode on this same View.
    pub fn important_for_accessibility(&self)->Result<i32,CallbackFailure>{
        extern "C"{fn native_view_sdk_important_for_accessibility(view:*const Reference,out:*mut i32)->*mut c_void;}
        let mut value=0;unsafe{result(native_view_sdk_important_for_accessibility(&self.0,&mut value))?;}Ok(value)
    }
    /// Saves the View’s attribute data under the original debug gate.
    pub fn save_attribute_data_for_styleable(&self)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_save_attribute_data_for_styleable(view:*const Reference)->*mut c_void;}
        unsafe {
            result(native_view_sdk_save_attribute_data_for_styleable(&self.0))
        }
    }
    /// Same original nullable background setter, not a client-side reset.
    pub fn set_background(&self,background:Option<&native_drawable_client::Drawable>)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_set_background(view:*const Reference,background:*const Reference)->*mut c_void;}
        unsafe {
            result(native_view_sdk_set_background(&self.0,background.map_or(std::ptr::null(),|value|value.as_reference())))
        }
    }
    /// Original outline invalidation, including same provider callback/rebuild.
    pub fn invalidate_outline(&self)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_invalidate_outline(view:*const Reference)->*mut c_void;}
        unsafe {
            result(native_view_sdk_invalidate_outline(&self.0))
        }
    }
    /// Same original provider, including its actual inward enclosing View.
    /// # Safety
    /// Real hierarchy/MAIN owner, truthful capture and independent declaring code.
    unsafe fn set_outline_provider(&self,provider:Option<&outline_provider_abi::Provider>)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_set_outline_provider(view:*const Reference,provider:*const outline_provider_abi::Provider)->*mut c_void;}
        result(native_view_sdk_set_outline_provider(&self.0,provider.map_or(std::ptr::null(),|value|value)))
    }
    /// Original setter retains the actual nullable listener, not a weak public
    /// substitute. Enclosing metadata is only its original field backedge.
    /// # Safety
    /// Same hierarchy/MAIN owner and independently resident declaring image.
    unsafe fn set_on_click_listener(&self,listener:Option<&item_listener_abi::Listener>)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_set_click_listener(view:*const Reference,listener:*const item_listener_abi::Listener)->*mut c_void;}
        result(native_view_sdk_set_click_listener(&self.0,listener.map_or(std::ptr::null(),|value|value)))
    }
    /// The independent original boolean-return OnLongClickListener field.
    /// # Safety
    /// Same MAIN receiver and complete declaring/capture/code source.
    unsafe fn set_on_long_click_listener(&self,listener:Option<&item_listener_abi::LongClickListener>)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_set_long_click_listener(view:*const Reference,
            listener:*const item_listener_abi::LongClickListener)->*mut c_void;}
        let failure=native_view_sdk_set_long_click_listener(&self.0,listener.map_or(std::ptr::null(),|value|value));
        if failure.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(failure))}
    }
    /// Same original strong ListenerInfo field, with its actual View backedge.
    /// # Safety
    /// Original MAIN receiver/descriptor and independent code until release.
    unsafe fn set_on_touch_listener(&self,listener:Option<&item_listener_abi::TouchListener>)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_set_touch_listener(view:*const Reference,listener:*const item_listener_abi::TouchListener)->*mut c_void;}
        result(native_view_sdk_set_touch_listener(&self.0,listener.map_or(std::ptr::null(),|value|value)))
    }
    /// Original ListenerInfo focus field; replacements retire the old capture
    /// only after the same atomic field/source publication.
    /// # Safety
    /// Descriptor operations and this View are on their original MAIN owner.
    unsafe fn set_on_focus_change_listener(&self,listener:Option<&item_listener_abi::Listener>)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_set_focus_listener(view:*const Reference,listener:*const item_listener_abi::Listener)->*mut c_void;}
        result(native_view_sdk_set_focus_listener(&self.0,listener.map_or(std::ptr::null(),|value|value)))
    }
    /// Original virtual requestLayout, including this same APP/RV override.
    pub fn request_layout(&self)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_request_layout(reference:*const Reference)->*mut c_void;}
        unsafe {
            result(native_view_sdk_request_layout(&self.0))
        }
    }
    /// Explicit original superclass call, not a second hierarchy request.
    pub fn request_layout_super(&self)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_super_request_layout(reference:*const Reference)->*mut c_void;}
        unsafe {
            result(native_view_sdk_super_request_layout(&self.0))
        }
    }
    /// Same original getContext result, including its themed/Activity subtype.
    /// Keep it outside inward View fields, so a temporary API use does not
    /// introduce View→Context→View or Activity→View→Activity strong rings.
    pub fn context(&self)->Result<ConstructorContext,CallbackFailure>{
        view_context(&self.0)
    }
    /// Posts the original owner-local Runnable on this View's attached or detached queue.
    pub(crate) fn post(&self, runnable: Option<&runnable_abi::Runnable<'_>>) -> Result<bool, CallbackFailure> {
        extern "C" {
            fn native_view_sdk_post(view: *const Reference, runnable: *const runnable_abi::Runnable<'_>,
                accepted: *mut bool) -> *mut c_void;
        }
        let mut accepted = false;
        let runnable = runnable.map_or(std::ptr::null(), std::ptr::from_ref);
        unsafe { result(native_view_sdk_post(&self.0, runnable, &mut accepted))?; }
        Ok(accepted)
    }
    /// Posts a shared Runnable with the original enclosing View kept through release.
    pub fn post_shared_in_source(&self, runnable: &native_handler_runtime::runnable_abi::SharedRunnable<'_>,
        enclosing: &ViewWeak) -> Result<bool, CallbackFailure> {
        let runnable = runnable.descriptor();
        let name = if runnable.class_name_length == 0 { &[] } else {
            unsafe { std::slice::from_raw_parts(runnable.class_name, runnable.class_name_length) }
        };
        let original = unsafe { runnable_abi::Runnable::from_owner(runnable.instance,
            Some(enclosing.as_metadata()), native_handler_runtime::CallbackToken::from_raw(runnable.callback_token),
            runnable.run, name) };
        self.post(Some(&original))
    }
    /// Queues the same local Runnable and retains its original enclosing View at acceptance.
    #[cfg(target_os = "android")]
    pub fn post_local_in_source<T: native_handler_runtime::RunnableAction>(&self, callback: std::rc::Rc<T>,
        token: native_handler_runtime::CallbackToken, enclosing: &ViewWeak<impl Sized>, name: &[u16]) -> Result<bool, CallbackFailure> {
        let runnable = native_handler_runtime::runnable_abi::Runnable::from_local(callback, token);
        let original = unsafe { runnable_abi::Runnable::from_owner(runnable.instance,
            Some(enclosing.as_metadata()), token, runnable.run, name) };
        self.post(Some(&original))
    }
    /// Original View run-queue/Handler/Choreographer cancellation by the same Runnable.
    /// # Safety
    /// Canonical Runnable on the original owner through release RETURN.
    pub(crate) unsafe fn remove_callbacks(&self,runnable:&native_handler_runtime::runnable_abi::Runnable)->Result<bool,CallbackFailure>{
        extern "C"{fn native_view_sdk_remove_callbacks(view:*const Reference,
            runnable:*const native_handler_runtime::runnable_abi::Runnable,accepted:*mut bool)->*mut c_void;}
        let mut accepted=false;result(native_view_sdk_remove_callbacks(&self.0,runnable,&mut accepted))?;Ok(accepted)
    }
    /// Actual next Choreographer animation phase, or original detached run queue.
    /// # Safety
    /// Same Runnable owner and complete enclosing source through release RETURN.
    pub(crate) unsafe fn post_on_animation(&self,runnable:&native_handler_runtime::runnable_abi::Runnable,source:&Reference)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_post_on_animation(view:*const Reference,
            runnable:*const native_handler_runtime::runnable_abi::Runnable,source:*const Reference)->*mut c_void;}
        result(native_view_sdk_post_on_animation(&self.0,runnable,source))
    }
    /// Posts this local Runnable on the View's original animation queue.
    #[cfg(target_os = "android")]
    pub fn post_local_on_animation<T: native_handler_runtime::RunnableAction>(&self, callback: std::rc::Rc<T>,
        token: native_handler_runtime::CallbackToken, source: &SharedReference, name: &[u16]) -> Result<(), CallbackFailure> {
        let mut runnable = native_handler_runtime::runnable_abi::Runnable::from_local(callback, token);
        runnable.class_name = name.as_ptr();
        runnable.class_name_length = name.len();
        unsafe { self.post_on_animation(&runnable, source.as_reference()) }
    }

    /// Cancels the same local Runnable across the View's original callback queues.
    #[cfg(target_os = "android")]
    pub fn remove_local_callbacks<T: native_handler_runtime::RunnableAction>(&self, callback: std::rc::Rc<T>,
        token: native_handler_runtime::CallbackToken) -> Result<bool, CallbackFailure> {
        let runnable = native_handler_runtime::runnable_abi::Runnable::from_local(callback, token);
        unsafe { self.remove_callbacks(&runnable) }
    }
    /// Same actual View.getRootView result, retaining its complete source.
    pub fn root_view(&self)->Result<ViewResult,CallbackFailure>{
        extern "C"{fn native_view_sdk_root_view(view:*const Reference,output:*mut object_abi::Object)->*mut c_void;}
        unsafe {
            let mut output=std::mem::MaybeUninit::uninit();
            result(native_view_sdk_root_view(&self.0,output.as_mut_ptr()))?;
            Ok(ViewResult::from_owned(output.assume_init()))
        }
    }
    /// Register the same original listener; captures use its actual View field metadata.
    /// # Safety
    /// Original hierarchy/main owner, real APP instance and independent code source.
    unsafe fn add_on_attach_state_change_listener(&self,
        listener:Option<&attach_listener_abi::Listener>)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_add_attach_listener(view:*const Reference,
            listener:*const attach_listener_abi::Listener)->*mut c_void;}
        result(native_view_sdk_add_attach_listener(&self.0,listener.map_or(std::ptr::null(),|v|v)))
    }
    /// Same addOnAttachStateChangeListener for a Send+Sync Arc-backed listener on any View thread.
    /// # Safety
    /// Listener instance operations must be thread-safe and live until final release.
    unsafe fn add_resident_on_attach_state_change_listener(&self,
        listener:Option<&attach_listener_abi::Listener>)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_add_resident_attach_listener(view:*const Reference,
            listener:*const attach_listener_abi::Listener)->*mut c_void;}
        result(native_view_sdk_add_resident_attach_listener(&self.0,listener.map_or(std::ptr::null(),|v|v)))
    }
    /// Remove the first identical original listener; an active COW snapshot survives.
    /// # Safety
    /// Same hierarchy/main owner and original listener object identity.
    unsafe fn remove_on_attach_state_change_listener(&self,listener:Option<&Reference>)
        ->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_remove_attach_listener(view:*const Reference,
            listener:*const Reference)->*mut c_void;}
        result(native_view_sdk_remove_attach_listener(&self.0,listener.map_or(std::ptr::null(),|v|v)))
    }
    /// Original shallow-copy list setter. Null list and null elements stay distinct;
    /// each nonnull Rect retains its same mutable shared-owner allocation.
    pub fn set_system_gesture_exclusion_rects(&self,
        rects:Option<&[Option<&native_rect_client::Rect>]>) ->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_set_system_gesture_exclusion_rects(input:*const Reference,
            elements:*const *const Reference,length:usize,present:bool)->*mut c_void;}
        unsafe {
            let values:Vec<_>=rects.unwrap_or(&[]).iter().map(|rect|
                rect.map_or(std::ptr::null(),|rect|rect.as_reference() as *const Reference)).collect();
            result(native_view_sdk_set_system_gesture_exclusion_rects(&self.0,values.as_ptr(),values.len(),rects.is_some()))
        }
    }
    /// Explicit inherited superclass callback, not a second virtual invocation.
    pub fn super_on_window_focus_changed(&self,focused:bool)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_super_on_window_focus_changed(view:*const Reference,focused:bool)->*mut c_void;}
        unsafe {
            result(native_view_sdk_super_on_window_focus_changed(&self.0,focused))
        }
    }
    /// Original protected superclass callback.
    pub fn super_on_window_visibility_changed(&self,visibility:i32)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_super_on_window_visibility_changed(view:*const Reference,visibility:i32)->*mut c_void;}
        unsafe {
            result(native_view_sdk_super_on_window_visibility_changed(&self.0,visibility))
        }
    }
    /// Original ViewGroup superclass draw with actual child virtuals.
    pub fn super_dispatch_draw(&self,canvas:&native_canvas_sdk::Canvas)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_group_sdk_super_dispatch_draw(view:*const Reference,canvas:*const Reference)->*mut c_void;}
        unsafe {
            result(native_view_group_sdk_super_dispatch_draw(&self.0,canvas.as_reference()))
        }
    }
    /// Actual same nullable background; this does not create/copy a Drawable.
    pub fn background(&self) -> Result<Option<native_drawable_client::Drawable>, CallbackFailure> {
        unsafe {
            let mut output = std::mem::MaybeUninit::uninit();
            let mut present = false;
            result(native_view_sdk_get_background(&self.0, &mut present, output.as_mut_ptr()))?;
            Ok(if present { Some(native_drawable_client::Drawable::from_value(output.assume_init())) } else { None })
        }
    }
    /// Explicit original superclass body, after this declaring class's prefix.
    pub fn super_set_background_color(&self, color: u32) -> Result<(), CallbackFailure> {
        unsafe {
            result(native_view_sdk_super_set_background_color(&self.0, color))
        }
    }
    /// Original boolean overload and its original setFlags side effects.
    pub fn set_focusable(&self, focusable: bool) -> Result<(), CallbackFailure> {
        unsafe { result(native_view_sdk_set_focusable(&self.0, focusable)) }
    }
    /// Same inherited View visibility field, not a cached APP value.
    pub fn visibility(&self) -> Result<i32, CallbackFailure> {
        let mut output = 0;
        unsafe { result(native_view_sdk_get_visibility(&self.0, &mut output))? };
        Ok(output)
    }
    /// Original invalidate of the same concrete View.
    pub fn invalidate(&self) -> Result<(), CallbackFailure> {
        unsafe { result(native_view_sdk_invalidate(&self.0)) }
    }
    /// Original explicit superclass visibility-aggregation callback.
    pub fn super_on_visibility_aggregated(&self, visible: bool) -> Result<(), CallbackFailure> {
        unsafe {
            result(native_view_sdk_super_on_visibility_aggregated(&self.0, visible))
        }
    }
    /// Original flags getter; no cached/snapshotted View state is kept in this SDK.
    pub fn system_ui_visibility(&self) -> Result<i32, CallbackFailure> {
        let mut value = 0;
        unsafe { result(native_view_sdk_get_system_ui_visibility(&self.0, &mut value))? };
        Ok(value)
    }
    /// Original setter, including its synchronous attached-parent callback.
    pub fn set_system_ui_visibility(&self, value: i32) -> Result<(), CallbackFailure> {
        unsafe { result(native_view_sdk_set_system_ui_visibility(&self.0, value)) }
    }
    /// Original alpha query at call time, without an SDK-side copied field.
    pub fn alpha(&self) -> Result<f32, CallbackFailure> {
        let mut value = 0.0;
        unsafe { result(native_view_sdk_get_alpha(&self.0, &mut value))? };
        Ok(value)
    }
    /// Same resident View's original virtual setter/invalidation sequence.
    pub fn set_alpha(&self, value: f32) -> Result<(), CallbackFailure> {
        unsafe { result(native_view_sdk_set_alpha(&self.0, value)) }
    }
    /// Updates the original View's X translation on its owning thread.
    pub fn set_translation_x(&self, value: f32) -> Result<(), CallbackFailure> {
        self.set_translation(true, value)
    }

    /// Updates the original View's Y translation on its owning thread.
    pub fn set_translation_y(&self, value: f32) -> Result<(), CallbackFailure> {
        self.set_translation(false, value)
    }

    fn set_translation(&self, horizontal: bool, value: f32) -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_view_sdk_set_translation(view: *const Reference, horizontal: bool, value: f32)
                -> *mut c_void;
        }
        unsafe { result(native_view_sdk_set_translation(&self.0, horizontal, value)) }
    }

    /// Original cached ViewPropertyAnimator with a new owned View and image lease.
    pub fn animate(&self) -> Result<ViewPropertyAnimator, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        unsafe {
            result(native_view_sdk_animate(&self.0, output.as_mut_ptr()))?;
            Ok(ViewPropertyAnimator(output.assume_init()))
        }
    }
}

/// A Runnable bound to the original view used by an animation end action.
pub struct ViewEndAction<'enclosing> {
    runnable: runnable_abi::Runnable<'enclosing>,
}

struct EndAction<F> {
    enclosing: ViewWeak,
    call: F,
}

impl<'enclosing> ViewEndAction<'enclosing> {
    /// Creates an owner-local callback that reacquires its enclosing View at delivery.
    pub fn new<F>(enclosing: &'enclosing ViewWeak, call: F) -> Self
    where
        F: Fn(&View<'_>) -> Result<(), CallbackFailure> + 'static,
    {
        use std::rc::Rc;

        // API: M:android.view.ViewPropertyAnimator#withEndAction(Runnable)
        unsafe extern "C" fn retain<F>(data: *const c_void) {
            unsafe { Rc::increment_strong_count(data.cast::<EndAction<F>>()) };
        }
        // API: M:android.view.ViewPropertyAnimator#withEndAction(Runnable)
        unsafe extern "C" fn release<F>(data: *const c_void) {
            drop(unsafe { Rc::from_raw(data.cast::<EndAction<F>>()) });
        }
        // API: M:java.lang.Runnable#run()
        unsafe extern "C" fn run<F>(data: *const c_void) -> *mut c_void
        where
            F: Fn(&View<'_>) -> Result<(), CallbackFailure>,
        {
            let action = unsafe { &*data.cast::<EndAction<F>>() };
            action.enclosing.with_rooted(|view| (action.call)(view.view()))
                .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
        }

        let action = Rc::new(EndAction { enclosing: enclosing.clone(), call });
        Self {
            runnable: unsafe { runnable_abi::Runnable::from_owner(
                Reference::from_raw_parts(Rc::into_raw(action).cast(), retain::<F>, release::<F>),
                Some(enclosing.as_metadata()), native_handler_runtime::CallbackToken::new(), run::<F>, &[],
            ) },
        }
    }
}

/// Stateless SDK transport of one original ViewPropertyAnimator and its View root.
#[derive(Clone)]
pub struct ViewPropertyAnimator(Reference);
impl ViewPropertyAnimator {
    /// Original alpha request; the Framework owner retains all timing/bundle state.
    pub fn alpha(&self, value: f32) -> Result<&Self, CallbackFailure> {
        unsafe { result(native_view_property_animator_alpha(&self.0, value)) }?;
        Ok(self)
    }
    /// Original validated duration, before any next animation starts.
    pub fn set_duration(&self, value: i64) -> Result<&Self, CallbackFailure> {
        unsafe { result(native_view_property_animator_set_duration(&self.0, value)) }?;
        Ok(self)
    }
    /// Sets the original animator's start delay on its owning Looper.
    pub fn set_start_delay(&self, delay: i64) -> Result<&Self, CallbackFailure> {
        unsafe { result(native_view_property_animator_start_delay(&self.0, delay)) }?;
        Ok(self)
    }
    /// Retains the original Runnable and its enclosing receiver through the end callback.
    pub fn with_end_action(&self, action: Option<&ViewEndAction<'_>>)
        -> Result<&Self, CallbackFailure> {
        unsafe {
            result(native_view_property_animator_end_action(&self.0,
                action.map_or(std::ptr::null(), |action| &action.runnable)))?;
        }
        Ok(self)
    }
    /// Borrows the same Interpolator API object; null uses original Linear behavior.
    pub fn set_interpolator(&self, value: Option<&native_interpolator_client::Interpolator>)
        -> Result<&Self, CallbackFailure> {
        unsafe {
            result(native_view_property_animator_set_interpolator(&self.0,
                value.map_or(std::ptr::null(), |value| value.as_native_handle())))?;
            Ok(self)
        }
    }
    /// Synchronous original start and Looper check, not a client-local worker.
    pub fn start(&self) -> Result<(), CallbackFailure> {
        unsafe { result(native_view_property_animator_start(&self.0)) }
    }
    /// Synchronous original cancellation/end ordering.
    pub fn cancel(&self) -> Result<(), CallbackFailure> {
        unsafe { result(native_view_property_animator_cancel(&self.0)) }
    }
}

unsafe fn result(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
}

impl View<'_> {
    /// Original View touch dispatch with this same borrowed event.
    pub fn dispatch_touch_event(&self, event: BorrowedMotionEvent<'_>) -> Result<bool, CallbackFailure> {
        extern "C" {
            fn native_view_sdk_dispatch_touch_event(value: *const Reference,
                event: *const c_void, output: *mut bool) -> *mut c_void;
        }
        let mut handled = false;
        unsafe { result(native_view_sdk_dispatch_touch_event(&self.0, event.as_raw(), &mut handled)) }?;
        Ok(handled)
    }
    /// Original View.onTouchEvent with this same borrowed event.
    pub fn on_touch_event(&self, event: BorrowedMotionEvent<'_>) -> Result<bool, CallbackFailure> {
        extern "C" {
            fn native_view_sdk_on_touch_event(value: *const Reference,
                event: *const c_void, output: *mut bool) -> *mut c_void;
        }
        let mut handled = false;
        unsafe { result(native_view_sdk_on_touch_event(&self.0, event.as_raw(), &mut handled)) }?;
        Ok(handled)
    }
    /// Original superclass onTouchEvent without virtual redispatch.
    pub fn super_on_touch_event(&self, event: BorrowedMotionEvent<'_>) -> Result<bool, CallbackFailure> {
        extern "C" {
            fn native_view_sdk_super_on_touch_event(value: *const Reference,
                event: *const c_void, output: *mut bool) -> *mut c_void;
        }
        let mut handled = false;
        unsafe { result(native_view_sdk_super_on_touch_event(&self.0, event.as_raw(), &mut handled)) }?;
        Ok(handled)
    }
    /// Original superclass onKeyPreIme with this same borrowed event.
    pub fn super_on_key_pre_ime(&self, code: i32, event: BorrowedKeyEvent<'_>) -> Result<bool, CallbackFailure> {
        extern "C" {
            fn native_view_sdk_super_on_key_pre_ime(value: *const Reference, code: i32,
                event: *const c_void, output: *mut bool) -> *mut c_void;
        }
        let mut handled = false;
        unsafe { result(native_view_sdk_super_on_key_pre_ime(&self.0, code, event.as_raw(), &mut handled)) }?;
        Ok(handled)
    }
}

impl View<'_> {
    /// Original public superclass draw; onDraw/dispatchDraw remain virtual and distinct.
    pub fn super_draw(&self,canvas:&native_canvas_sdk::Canvas)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_super_draw(view:*const Reference,canvas:*const Reference)->*mut c_void;}
        unsafe {
            result(native_view_sdk_super_draw(&self.0,canvas.as_reference()))
        }
    }
}

impl View<'_> {
    /// Original postInvalidateOnAnimation using this View's actual Root/queue.
    pub fn post_invalidate_on_animation(&self)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_post_invalidate_on_animation(view:*const Reference)->*mut c_void;}
        unsafe {
            result(native_view_sdk_post_invalidate_on_animation(&self.0))
        }
    }
}

impl View<'_> {
    /// Original layer type and nullable same-object Paint retention.
    pub fn set_layer_type(&self,kind:i32,paint:Option<&native_graphics_paint_client::Paint>)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_set_layer_type(view:*const Reference,kind:i32,paint:*const native_graphics_paint_client::PaintApiReference)->*mut c_void;}
        unsafe {
            let paint=paint.map(|paint|paint.as_api_reference());
            result(native_view_sdk_set_layer_type(&self.0,kind,paint.as_ref().map_or(std::ptr::null(),|value|value)))
        }
    }
    /// Original explicit same-Paint update; no implicit field copy.
    pub fn set_layer_paint(&self,paint:Option<&native_graphics_paint_client::Paint>)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_set_layer_paint(view:*const Reference,paint:*const native_graphics_paint_client::PaintApiReference)->*mut c_void;}
        unsafe {
            let paint=paint.map(|paint|paint.as_api_reference());
            result(native_view_sdk_set_layer_paint(&self.0,paint.as_ref().map_or(std::ptr::null(),|value|value)))
        }
    }
    /// Original same View's layer type field.
    pub fn layer_type(&self)->Result<i32,CallbackFailure>{
        extern "C"{fn native_view_sdk_layer_type(view:*const Reference,out:*mut i32)->*mut c_void;}
        let mut out=0;unsafe{result(native_view_sdk_layer_type(&self.0,&mut out))}?;Ok(out)
    }
}

mod touch_client;
