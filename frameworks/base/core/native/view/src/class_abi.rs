// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! View's existing Android virtual methods for a declared APP subclass.
//!
//! This is a same-cohort SDK operation table, not a class registry or an object
//! layout shared with an APP. The resident View retains the original subclass
//! allocation and its image through the final callback/release RETURN.
use native_application_abi::Reference;
use super::object_abi::LayoutParams;
#[cfg(native_framework_libcore)]
use crate::{native_key_event_client, native_motion_event_client};
pub(super) use native_key_event_client::BorrowedKeyEvent;
pub(super) use native_motion_event_client::BorrowedMotionEvent;
pub(super) use super::object_abi::View;
use std::ffi::c_void;

/// Touch virtual borrowing the actual Frame event through callback RETURN.
pub type Motion = unsafe extern "C" fn(*const c_void, &View<'_>, BorrowedMotionEvent<'_>,
    *mut bool) -> *mut c_void;
/// Key input virtual borrowing the actual Framework KeyEvent through callback RETURN.
pub type Key = unsafe extern "C" fn(*const c_void, &View<'_>, BorrowedKeyEvent<'_>,
    *mut bool) -> *mut c_void;
/// Original no-argument void virtual callback.
pub type Void = unsafe extern "C" fn(*const c_void, &View<'_>) -> *mut c_void;
/// Original protected context-menu creator, borrowing the same active menu.
pub type CreateContextMenu = unsafe extern "C" fn(*const c_void, &View<'_>, &Reference) -> *mut c_void;
pub type ShowChildContextMenu = unsafe extern "C" fn(
    *const c_void, &View<'_>, Option<&super::object_abi::Object>, f32, f32, *mut bool,
) -> *mut c_void;
/// Original no-argument scrollbar metric, writing its integer result separately from CF.
pub type ScrollMetric = unsafe extern "C" fn(*const c_void, &View<'_>, *mut i32) -> *mut c_void;
/// Original onMeasure callback with the two unchanged measure specifications.
pub type Measure = unsafe extern "C" fn(*const c_void, &View<'_>, i32, i32) -> *mut c_void;
/// Original onLayout callback with changed and the four original bounds.
pub type Layout = unsafe extern "C" fn(*const c_void, &View<'_>, bool,
    i32, i32, i32, i32) -> *mut c_void;
/// Virtual callback carrying four unchanged integer arguments, such as size or padding.
pub type Size = unsafe extern "C" fn(*const c_void, &View<'_>,
    i32, i32, i32, i32) -> *mut c_void;
/// Virtual callback carrying the original boolean argument.
pub type Boolean = unsafe extern "C" fn(*const c_void, &View<'_>, bool) -> *mut c_void;
/// Original no-argument boolean getter on the View's declaring owner.
pub type BooleanResult = unsafe extern "C" fn(*const c_void, &View<'_>, *mut bool) -> *mut c_void;
/// Virtual callback carrying the original integer argument.
pub type Integer = unsafe extern "C" fn(*const c_void, &View<'_>, i32) -> *mut c_void;
/// Original onSetAlpha callback, writing its handled result separately from owned CF.
pub type Alpha = unsafe extern "C" fn(*const c_void, &View<'_>, i32,
    *mut bool) -> *mut c_void;
/// Original color-setting callback carrying the unchanged packed color.
pub type Color = unsafe extern "C" fn(*const c_void, &View<'_>, u32) -> *mut c_void;
/// Original setter borrowing the actual AccessibilityDelegate API reference.
pub type AccessibilityDelegate = unsafe extern "C" fn(*const c_void,&View<'_>,*const Reference)->*mut c_void;
/// Original text-change callback with the same CharSequence and start/before/count.
pub type TextChanged=unsafe extern "C" fn(*const c_void,&View<'_>,*const Reference,i32,i32,i32)->*mut c_void;
/// Original visibility callback carrying the actual changed View and visibility value.
pub type Visibility = unsafe extern "C" fn(*const c_void, &View<'_>,
    &View<'_>, i32) -> *mut c_void;
/// Original requestChildRectangleOnScreen: child, in/out [l,t,r,b] rectangle, immediate.
pub type ChildRectangle=unsafe extern "C" fn(*const c_void,&View<'_>,
    &super::object_abi::Object,*mut i32,bool,*mut bool)->*mut c_void;
/// Original child-added/removed callback over the same complete child allocation.
pub type ViewChild=unsafe extern "C" fn(*const c_void,&View<'_>,
    &super::object_abi::Object)->*mut c_void;
/// Original XML layout-parameter callback with the same Context and parser cursor.
pub type ParamsXml=unsafe extern "C" fn(*const c_void,&View<'_>,
    *const super::object_abi::ConstructorContext,
    *const native_system_resources_client::XmlParserSdkView,*mut LayoutParams)->*mut c_void;
/// Virtual check over the original API argument, writing its boolean result.
pub type ParamsCheck = unsafe extern "C" fn(*const c_void, &View<'_>, &LayoutParams,
    *mut bool) -> *mut c_void;
/// Original Drawable receiver check and its boolean result.
pub type DrawableCheck = unsafe extern "C" fn(*const c_void, &View<'_>, &native_drawable_client::class_abi::DrawableValue,
    *mut bool) -> *mut c_void;
/// Original child drawing-order callback with count, position and result index.
pub type DrawingOrder=unsafe extern "C" fn(*const c_void,&View<'_>,i32,i32,*mut i32)->*mut c_void;
/// Original layout-parameter copy callback returning the actual generated reference.
pub type ParamsCopy = unsafe extern "C" fn(*const c_void, &View<'_>, &LayoutParams,
    *mut LayoutParams) -> *mut c_void;
/// Actual nullable WindowInsets argument/result, issued by the shared owner.
pub type ApplyInsets=unsafe extern "C" fn(*const c_void,&View<'_>,Option<&super::object_abi::WindowInsetsValue>,
    *mut bool,*mut super::object_abi::WindowInsetsValue)->*mut c_void;
/// Original default-layout-parameter callback with a distinct nullable-result flag.
pub type DefaultParams = unsafe extern "C" fn(*const c_void, &View<'_>, *mut bool,
    *mut LayoutParams) -> *mut c_void;

/// The borrowing drawing callback receives the actual Canvas SDK object, never
/// an APP copy of DrawingCanvas's Rust enum or a retained naked SkCanvas pointer.
pub type Draw = unsafe extern "C" fn(*const c_void, &View<'_>,
    &native_canvas_sdk_abi::Canvas) -> *mut c_void;
/// Original drawable-state creation callback with extra space and nullable array result.
pub type CreateDrawableState=unsafe extern "C" fn(*const c_void,&View<'_>,i32,
    *mut bool,*mut Reference)->*mut c_void;
/// Original text-color-list setter borrowing its paired opaque ColorStateList value.
pub type TextColorList=unsafe extern "C" fn(*const c_void,&View<'_>,*const c_void)->*mut c_void;
/// Original View configuration override, borrowing the nullable Configuration.
pub type ConfigurationChanged = unsafe extern "C" fn(*const c_void, &View<'_>,
    *const native_configuration_client::Configuration) -> *mut c_void;

/// Actual diagnostic name borrowed only during this native constructor call.
/// This input carries no Class object, definition identity or lifetime callbacks.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct DeclarationName {
    /// UTF-8 binary name from the actual declaring implementation.
    pub data: *const u8,
    /// Byte length of that constructor-time span.
    pub length: usize,
    /// Explicit simple name for named nested, local and anonymous classes.
    pub simple_data: *const u8,
    /// Byte length of the constructor-time simple-name span.
    pub simple_length: usize,
}
pub(super) fn owner_reference<T: 'static>(fields: T) -> Reference {
    unsafe { Reference::from_raw_parts(std::sync::Arc::into_raw(std::sync::Arc::new(fields)).cast(),
        retain_local::<T>, release_local::<T>) }
}

// API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
unsafe extern "C" fn retain_local<T: 'static>(data: *const c_void) {
    unsafe { std::sync::Arc::increment_strong_count(data.cast::<T>()) };
}

// API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
unsafe extern "C" fn release_local<T: 'static>(data: *const c_void) {
    drop(unsafe { std::sync::Arc::from_raw(data.cast::<T>()) });
}

// API: M:android.view.LayoutInflater#inflate(int,android.view.ViewGroup,boolean)
pub(super) unsafe extern "C" fn can_move<T: Send + 'static>(data: *const c_void) -> bool {
    let fields = std::mem::ManuallyDrop::new(unsafe { std::sync::Arc::from_raw(data.cast::<T>()) });
    std::sync::Arc::strong_count(&fields) == 1
}
// The input itself has no safe dereference. The enclosing unsafe constructor
// requires a valid immutable span on its calling thread and copies it there.
unsafe impl Send for DeclarationName {}
unsafe impl Sync for DeclarationName {}
impl DeclarationName {
    /// No diagnostic name supplied by this declaration.
    pub const fn absent() -> Self {
        Self { data: std::ptr::null(), length: 0, simple_data: std::ptr::null(), simple_length: 0 }
    }
    /// The actual implementation's literal name, never an XML lookup request.
    pub const fn from_static_name(name: &'static str) -> Self {
        Self { data: name.as_ptr(), length: name.len(), ..Self::absent() }
    }
}

/// The existing Class.getName behavior folded to its actual native text value.
pub type DeclarationNameApi = unsafe extern "C" fn(
    *const Reference, *mut native_java_lang_string_sdk::Utf16String,
) -> *mut c_void;

/// Only actual overrides are present; null selects the original superclass body.
/// The instance is the declaring image's opaque payload, not a Framework Arc.
#[repr(C)]
#[derive(Clone)]
pub struct ClassOperations {
    /// Byte size of this paired same-cohort operation layout.
    pub struct_size: u32,
    /// Version shared by the constructor issuer and every actual reader.
    pub version: u32,
    /// Same actual opaque declaring payload, with its original lifetime callbacks.
    pub instance: Reference,
    /// Actual onMeasure override, or inherited body when absent.
    pub on_measure: Option<Measure>,
    /// Actual onLayout override.
    pub on_layout: Option<Layout>,
    /// Actual onSizeChanged override.
    pub on_size_changed: Option<Size>,
    /// Actual onDraw override borrowing the original Canvas.
    pub on_draw: Option<Draw>,
    /// Actual dispatchDraw override over that original Canvas.
    pub dispatch_draw: Option<Draw>,
    /// Actual onFinishInflate override.
    pub on_finish_inflate: Option<Void>,
    /// Actual onCreateContextMenu override.
    pub on_create_context_menu: Option<CreateContextMenu>,
    /// Original ViewGroup overloads are independently overridable.
    pub show_context_menu_for_child: Option<ShowChildContextMenu>,
    pub show_context_menu_for_child_at: Option<ShowChildContextMenu>,
    /// Actual onAttachedToWindow override.
    pub on_attached_to_window: Option<Void>,
    /// Actual onDetachedFromWindow override.
    pub on_detached_from_window: Option<Void>,
    /// Actual onWindowFocusChanged override.
    pub on_window_focus_changed: Option<Boolean>,
    /// Actual onWindowVisibilityChanged override.
    pub on_window_visibility_changed: Option<Integer>,
    /// Actual onVisibilityAggregated override.
    pub on_visibility_aggregated: Option<Boolean>,
    /// Actual onSetAlpha override with its original handled result.
    pub on_set_alpha: Option<Alpha>,
    /// Actual setBackgroundColor override.
    pub set_background_color: Option<Color>,
    /// Actual onVisibilityChanged override with the unchanged changed View.
    pub on_visibility_changed: Option<Visibility>,
    /// Actual onViewAdded override.
    pub on_view_added:Option<ViewChild>,
    /// Actual onViewRemoved override.
    pub on_view_removed:Option<ViewChild>,
    /// Actual generateLayoutParams(AttributeSet) override.
    pub generate_layout_params:Option<ParamsXml>,
    /// Actual checkLayoutParams override.
    pub check_layout_params:Option<ParamsCheck>,
    /// Actual generateLayoutParams(LayoutParams) override.
    pub copy_layout_params:Option<ParamsCopy>,
    /// Actual onApplyWindowInsets override with the same nullable API value.
    pub on_apply_window_insets:Option<ApplyInsets>,
    /// Only a constant original hasOverlappingRendering override is projected here:
    /// -1 inherits, 0 returns false, 1 returns true. Dynamic methods are not cached.
    pub constant_has_overlapping_rendering: i32,
    /// Actual onCreateDrawableState override.
    pub on_create_drawable_state:Option<CreateDrawableState>,
    /// Actual setTextColor(int) override.
    pub set_text_color:Option<Color>,
    /// Actual setTextColor(ColorStateList) override.
    pub set_text_color_list:Option<TextColorList>,
    /// Actual synchronous requestLayout override. Its same receiver is an
    /// already accepted Full or an explicitly selected functional field read;
    /// retain that input through super/CF without storing or exporting it.
    pub request_layout:Option<Void>,
    /// Actual setAccessibilityDelegate override.
    pub set_accessibility_delegate:Option<AccessibilityDelegate>,
    /// Actual onTextChanged override.
    pub on_text_changed:Option<TextChanged>,
    /// Actual verifyDrawable override.
    pub verify_drawable:Option<DrawableCheck>,
    /// Actual onScrollChanged override.
    pub on_scroll_changed:Option<Size>,
    /// Actual computeScroll override.
    pub compute_scroll:Option<Void>,
    /// Actual computeHorizontalScrollRange override.
    pub compute_horizontal_scroll_range:Option<ScrollMetric>,
    /// Actual computeHorizontalScrollOffset override.
    pub compute_horizontal_scroll_offset:Option<ScrollMetric>,
    /// Actual computeHorizontalScrollExtent override.
    pub compute_horizontal_scroll_extent:Option<ScrollMetric>,
    /// Actual computeVerticalScrollRange override.
    pub compute_vertical_scroll_range:Option<ScrollMetric>,
    /// Actual computeVerticalScrollOffset override.
    pub compute_vertical_scroll_offset:Option<ScrollMetric>,
    /// Actual computeVerticalScrollExtent override.
    pub compute_vertical_scroll_extent:Option<ScrollMetric>,
    /// Actual getChildDrawingOrder override.
    pub get_child_drawing_order:Option<DrawingOrder>,
    /// Actual dispatchApplyWindowInsets override.
    pub dispatch_apply_window_insets:Option<ApplyInsets>,
    /// Actual generateDefaultLayoutParams override, including its nullable result.
    pub generate_default_layout_params:Option<DefaultParams>,
    /// Actual setPadding override with the unchanged four arguments.
    pub set_padding:Option<Size>,
    /// Actual onRtlPropertiesChanged override.
    pub on_rtl_properties_changed:Option<Integer>,
    /// Actual declaring implementation name, borrowed until constructor return.
    pub declaration_name:DeclarationName,
    /// Actual dispatchTouchEvent override; event borrows the same Frame MotionEvent.
    pub dispatch_touch_event:Option<Motion>,
    /// Actual onTouchEvent override.
    pub on_touch_event:Option<Motion>,
    /// Actual original ViewGroup.onInterceptTouchEvent override.
    pub intercept_touch_event:Option<Motion>,
    /// Actual original ViewGroup.requestDisallowInterceptTouchEvent override.
    pub request_disallow_intercept:Option<Boolean>,
    /// Actual onFilterTouchEventForSecurity override.
    pub filter_touch_event:Option<Motion>,
    /// Constant original shouldDelayChildPressedState: -1 inherits, 0 false, 1 true.
    pub constant_delay_child_pressed_state:i32,
    /// Actual public draw override, separate from protected onDraw/dispatchDraw.
    pub draw:Option<Draw>,
    /// Actual cancelLongPress override.
    pub cancel_long_press:Option<Void>,
    /// Original onConfigurationChanged, with the same nullable Configuration.
    pub on_configuration_changed: Option<ConfigurationChanged>,
    /// Original focused receiver's key-shortcut callback.
    pub on_key_shortcut: Option<Key>,
    /// Notification for a declared CollapsibleActionView after it expands.
    pub on_action_view_expanded: Option<Void>,
    /// Notification for a declared CollapsibleActionView before it collapses.
    pub on_action_view_collapsed: Option<Void>,
    /// Original Checkable methods for a class that implements the interface.
    pub set_checked: Option<Boolean>,
    /// Original Checkable.isChecked on the declaring instance.
    pub is_checked: Option<BooleanResult>,
    /// Original Checkable.toggle on the declaring instance.
    pub toggle_checked: Option<Void>,
    /// Original setVisibility override, before mutation of the actual View flags.
    pub set_visibility: Option<Integer>,
    /// Original dispatchKeyEvent, with the same input before/after focused-child dispatch.
    pub dispatch_key_event: Option<Key>,
    /// Original dispatchKeyEventPreIme on this same View.
    pub dispatch_key_event_pre_ime: Option<Key>,
    /// Constant original pointer eligibility override: -1 inherits, 0 false, 1 true.
    pub constant_can_receive_pointer_events: i32,
    /// 1 declares that the class overrides none of onKeyDown/onKeyUp/onKeyLongPress/
    /// onKeyMultiple, so View.dispatchKeyEvent may run the native superclass callbacks.
    /// -1 is undeclared; such an APP class still rejects that superclass dispatch.
    pub constant_inherits_key_callbacks: i32,
    /// Original ViewGroup.requestChildRectangleOnScreen override; absent inherits false.
    pub request_child_rectangle_on_screen: Option<ChildRectangle>,
    pub(super) nested_scroll_parent: Option<super::nested_scroll_callback_abi::ParentCallback>,
    /// Identity of the SDK declaration that paired its type with this instance.
    pub(super) sdk_class_identity: usize,
    pub(super) interfaces: super::object_abi::InterfaceFacet,
    /// Issued only for a value that can move before publication and has no active loans.
    pub(super) can_move: Option<unsafe extern "C" fn(*const c_void) -> bool>,
}

impl ClassOperations {
    pub(super) const VERSION: u32 = 31;

    /// One actual declaring payload; absent slots select the native superclass.
    /// Producers install every admitted original override before its consumer runs.
    #[inline(never)]
    pub fn inherited(instance: Reference) -> Self {
        Self { struct_size: std::mem::size_of::<Self>() as u32, version: Self::VERSION, instance,
            on_measure: None, on_layout: None, on_size_changed: None, on_draw: None,
            dispatch_draw: None, on_finish_inflate: None, on_create_context_menu: None,
            show_context_menu_for_child: None, show_context_menu_for_child_at: None, on_attached_to_window: None,
            on_detached_from_window: None, on_window_focus_changed: None,
            on_window_visibility_changed: None, on_visibility_aggregated: None,
            on_set_alpha: None, set_background_color: None, on_visibility_changed: None,
            on_view_added:None,on_view_removed:None,generate_layout_params:None,
            check_layout_params:None,copy_layout_params:None,on_apply_window_insets:None,
            constant_has_overlapping_rendering: -1,on_create_drawable_state:None,
            set_text_color:None,set_text_color_list:None,request_layout:None,set_accessibility_delegate:None,on_text_changed:None,
            verify_drawable:None,on_scroll_changed:None,compute_scroll:None,get_child_drawing_order:None,
            compute_horizontal_scroll_range:None,
            compute_horizontal_scroll_offset:None,
            compute_horizontal_scroll_extent:None,
            compute_vertical_scroll_range:None,
            compute_vertical_scroll_offset:None,
            compute_vertical_scroll_extent:None,
            dispatch_apply_window_insets:None,generate_default_layout_params:None,set_padding:None,on_rtl_properties_changed:None,
            declaration_name:DeclarationName::absent(),dispatch_touch_event:None,on_touch_event:None,intercept_touch_event:None,request_disallow_intercept:None,filter_touch_event:None,constant_delay_child_pressed_state:-1,draw:None,cancel_long_press:None,
            on_configuration_changed: None, set_visibility: None,
            on_key_shortcut: None, on_action_view_expanded: None, on_action_view_collapsed: None,
            set_checked: None, is_checked: None, toggle_checked: None,
            dispatch_key_event: None, dispatch_key_event_pre_ime: None, constant_can_receive_pointer_events: -1,
            constant_inherits_key_callbacks: -1, request_child_rectangle_on_screen: None,
            nested_scroll_parent: None,
            sdk_class_identity: 0, interfaces: super::object_abi::InterfaceFacet::EMPTY,
            can_move: None }
    }
}
