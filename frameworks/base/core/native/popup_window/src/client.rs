// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/PopupWindow.java
//   Copyright (C) 2007 The Android Open Source Project

//! Safe APP access to the Framework's PopupWindow on the creating UI thread.
#![deny(unsafe_op_in_unsafe_fn)]

#[path = "abi.rs"]
mod abi;

use crate::transition::Transition;
use crate::{
    item_listener_abi, ConstructorContext, TouchListener, View, ViewObjectResult, ViewResult,
};
pub(crate) use abi::OnDismiss;
use abi::Property;
use native_application_abi::Reference;
use native_drawable_client::{class_abi::DrawableValue, Drawable};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlParserSdkView;
use std::{
    ffi::c_void,
    mem::MaybeUninit,
    panic::{catch_unwind, AssertUnwindSafe},
    ptr,
    rc::Rc,
};

/// An owned PopupWindow on its original UI thread.
pub struct PopupWindow(Reference);

macro_rules! set_options {
    ($($(#[$doc:meta])* $method:ident($property:ident): $value:ty),* $(,)?) => {
        $(
            $(#[$doc])*
            pub fn $method(&self, value: $value) -> Result<(), CallbackFailure> {
                self.set(Property::$property, i32::from(value))
            }
        )*
    };
}

macro_rules! get_options {
    ($($(#[$doc:meta])* $method:ident($property:ident): $kind:ty => $decode:expr,)*) => {
        $(
            $(#[$doc])*
            pub fn $method(&self) -> Result<$kind, CallbackFailure> {
                self.property(Property::$property).map($decode)
            }
        )*
    };
}

impl PopupWindow {
    /// Sets or clears the listener invoked before the popup dispatches touch to its content.
    pub fn set_touch_interceptor(
        &self,
        listener: Option<&TouchListener>,
    ) -> Result<(), CallbackFailure> {
        let listener = listener.map(TouchListener::descriptor);
        check(unsafe { native_popup_window_sdk_set_touch_interceptor(&self.0, listener.as_ref()) })
    }

    /// Creates a popup with the Context's default theme style and optional XML attributes.
    pub fn from_attributes(
        context: &ConstructorContext,
        attributes: Option<&XmlParserSdkView>,
    ) -> Result<Self, CallbackFailure> {
        Self::styled(context, attributes, None, 0)
    }

    /// Creates a popup with an explicit style attribute and fallback resource.
    pub fn with_style(
        context: &ConstructorContext,
        attributes: Option<&XmlParserSdkView>,
        attribute: u32,
        resource: u32,
    ) -> Result<Self, CallbackFailure> {
        Self::styled(context, attributes, Some(attribute), resource)
    }

    fn styled(
        context: &ConstructorContext,
        attributes: Option<&XmlParserSdkView>,
        attribute: Option<u32>,
        resource: u32,
    ) -> Result<Self, CallbackFailure> {
        receive(|output| unsafe {
            native_popup_window_sdk_styled(
                context,
                attributes.map_or(ptr::null(), ptr::from_ref),
                attribute.is_none(),
                attribute.unwrap_or_default(),
                resource,
                output,
            )
        })
        .map(Self)
    }

    /// Creates an empty, nonfocusable popup with zero requested width and height.
    pub fn new() -> Result<Self, CallbackFailure> {
        Self::with_content(None, 0, 0, false)
    }

    /// Creates a popup with the same content View and given layout dimensions.
    pub fn with_content(
        content: Option<&View<'_>>,
        width: i32,
        height: i32,
        focusable: bool,
    ) -> Result<Self, CallbackFailure> {
        receive(|output| unsafe {
            native_popup_window_sdk_new(view_pointer(content), width, height, focusable, output)
        })
        .map(Self)
    }

    /// Replaces the content while the popup is hidden.
    pub fn set_content_view(&self, content: Option<&View<'_>>) -> Result<(), CallbackFailure> {
        check(unsafe { native_popup_window_sdk_set_content(&self.0, view_pointer(content)) })
    }

    /// Returns the same original content View independently of window attachment.
    pub fn content_view(&self) -> Result<Option<ViewResult>, CallbackFailure> {
        receive_optional(|present, output| unsafe {
            native_popup_window_sdk_content(&self.0, present, output)
        })
        .map(|view| view.map(ViewResult::from_owned))
    }

    /// Sets the drawable used when preparing the popup's background View.
    pub fn set_background_drawable(
        &self,
        drawable: Option<&native_drawable_client::Drawable>,
    ) -> Result<(), CallbackFailure> {
        let drawable = drawable.map_or(ptr::null(), |drawable| drawable.as_reference());
        check(unsafe { native_popup_window_sdk_set_background(&self.0, drawable) })
    }

    /// Returns the original drawable used when preparing the popup's background.
    pub fn background(&self) -> Result<Option<Drawable>, CallbackFailure> {
        receive_optional(|present, output| unsafe {
            native_popup_window_sdk_background(&self.0, present, output)
        })
        .map(|drawable| drawable.map(Drawable::from_value))
    }

    /// Returns a copy of the rectangle used as enter and exit transition epicenter.
    pub fn epicenter_bounds(&self) -> Result<Option<[i32; 4]>, CallbackFailure> {
        receive_optional(|present, output| unsafe {
            native_popup_window_sdk_epicenter(&self.0, present, output)
        })
    }

    /// Sets or clears the epicenter. Bounds are left, top, right, bottom.
    pub fn set_epicenter_bounds(&self, bounds: Option<[i32; 4]>) -> Result<(), CallbackFailure> {
        check(unsafe { native_popup_window_sdk_set_epicenter(&self.0, bounds.as_ref()) })
    }

    /// Returns the original transition used when this popup enters.
    pub fn enter_transition(&self) -> Result<Option<Transition>, CallbackFailure> {
        self.transition(false)
    }

    /// Sets or clears the enter transition on this popup.
    pub fn set_enter_transition(
        &self,
        transition: Option<&Transition>,
    ) -> Result<(), CallbackFailure> {
        self.set_transition(false, transition)
    }

    /// Returns the original transition used when this popup exits.
    pub fn exit_transition(&self) -> Result<Option<Transition>, CallbackFailure> {
        self.transition(true)
    }

    /// Sets or clears the exit transition on this popup.
    pub fn set_exit_transition(
        &self,
        transition: Option<&Transition>,
    ) -> Result<(), CallbackFailure> {
        self.set_transition(true, transition)
    }

    fn transition(&self, exiting: bool) -> Result<Option<Transition>, CallbackFailure> {
        receive_optional(|present, output| unsafe {
            native_popup_window_sdk_transition(&self.0, exiting, present, output)
        })
        .map(|result| result.map(Transition::from_owned))
    }

    fn set_transition(
        &self,
        exiting: bool,
        transition: Option<&Transition>,
    ) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_popup_window_sdk_set_transition(
                &self.0,
                exiting,
                transition.map(Transition::as_reference),
            )
        })
    }

    /// Requests that accidental cheek touches be ignored by the window.
    pub fn set_ignore_cheek_press(&self) -> Result<(), CallbackFailure> {
        check(unsafe { native_popup_window_sdk_ignore_cheek_press(&self.0) })
    }

    /// Sets the original deprecated width and height layout overrides.
    pub fn set_window_layout_mode(&self, width: i32, height: i32) -> Result<(), CallbackFailure> {
        check(unsafe { native_popup_window_sdk_set_layout_mode(&self.0, width, height) })
    }

    /// Attaches a window to the parent's token at the requested gravity and coordinates.
    pub fn show_at_location(
        &self,
        parent: &View<'_>,
        gravity: i32,
        x: i32,
        y: i32,
    ) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_popup_window_sdk_show(&self.0, parent.as_reference(), false, gravity, x, y)
        })
    }

    /// Attaches a dropdown to the anchor, with offsets and horizontal gravity.
    pub fn show_as_drop_down(
        &self,
        anchor: &View<'_>,
        x_offset: i32,
        y_offset: i32,
        gravity: i32,
    ) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_popup_window_sdk_show(
                &self.0,
                anchor.as_reference(),
                true,
                gravity,
                x_offset,
                y_offset,
            )
        })
    }

    /// Removes the current window and releases the content's popup parent.
    pub fn dismiss(&self) -> Result<(), CallbackFailure> {
        check(unsafe { native_popup_window_sdk_dismiss(&self.0) })
    }

    /// Reads this popup's current showing state.
    pub fn is_showing(&self) -> Result<bool, CallbackFailure> {
        receive(|output| unsafe { native_popup_window_sdk_state(&self.0, false, output) })
    }

    /// Reports whether placement put the popup above the anchor.
    pub fn is_above_anchor(&self) -> Result<bool, CallbackFailure> {
        receive(|output| unsafe { native_popup_window_sdk_state(&self.0, true, output) })
    }

    /// Applies the current popup flags to the attached window.
    pub fn update(&self) -> Result<(), CallbackFailure> {
        self.update_window(None, None, [-1; 2], false)
    }

    /// Updates the dimensions using the current decor position. Missing decor is an error.
    pub fn update_size(&self, width: i32, height: i32) -> Result<(), CallbackFailure> {
        check(unsafe { native_popup_window_sdk_update_size(&self.0, width, height) })
    }

    /// Updates position and dimensions. Use -1 to retain an existing dimension.
    pub fn update_at(
        &self,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        force: bool,
    ) -> Result<(), CallbackFailure> {
        self.update_window(None, Some([x, y]), [width, height], force)
    }

    /// Updates a dropdown at its original anchor offsets or at new offsets.
    pub fn update_anchor(
        &self,
        anchor: &View<'_>,
        offsets: Option<[i32; 2]>,
        width: i32,
        height: i32,
    ) -> Result<(), CallbackFailure> {
        self.update_window(Some(anchor), offsets, [width, height], false)
    }

    fn update_window(
        &self,
        anchor: Option<&View<'_>>,
        position: Option<[i32; 2]>,
        size: [i32; 2],
        force: bool,
    ) -> Result<(), CallbackFailure> {
        let [x, y] = position.unwrap_or([0; 2]);
        check(unsafe {
            native_popup_window_sdk_update(
                &self.0,
                view_pointer(anchor),
                position.is_some(),
                x,
                y,
                size[0],
                size[1],
                force,
            )
        })
    }

    /// Measures the room available above or below the anchor, excluding background padding.
    pub fn max_available_height(
        &self,
        anchor: &View<'_>,
        y_offset: i32,
        ignore_bottom_decorations: bool,
    ) -> Result<i32, CallbackFailure> {
        receive(|output| unsafe {
            native_popup_window_sdk_maximum_height(
                &self.0,
                anchor.as_reference(),
                y_offset,
                ignore_bottom_decorations,
                output,
            )
        })
    }

    /// Registers the original dismissal callback on the popup's UI thread.
    pub fn set_on_dismiss<F>(&self, callback: Option<Rc<F>>) -> Result<(), CallbackFailure>
    where
        F: Fn() -> Result<(), CallbackFailure> + 'static,
    {
        install_dismiss_callback(callback, |raw| unsafe {
            native_popup_window_sdk_set_on_dismiss(&self.0, raw)
        })
    }

    set_options! {
        /// Sets the requested window width, in pixels or an Android layout dimension.
        set_width(Width): i32,
        /// Sets the requested window height, in pixels or an Android layout dimension.
        set_height(Height): i32,
        /// Sets whether this window can receive focus.
        set_focusable(Focusable): bool,
        /// Sets whether the popup receives touch input.
        set_touchable(Touchable): bool,
        /// Sets whether the popup receives an outside-touch notification.
        set_outside_touchable(OutsideTouchable): bool,
        /// Sets whether the popup is clipped to the display.
        set_clipping_enabled(Clipping): bool,
        /// Clips the popup to the screen instead of its containing window.
        set_is_clipped_to_screen(ClipToScreen): bool,
        /// Requests placement in absolute screen coordinates.
        set_is_laid_out_in_screen(InScreen): bool,
        /// Sets whether placement should use the parent decor frame.
        set_attached_in_decor(AttachedInDecor): bool,
        /// Sets whether touches outside the popup can go to another window.
        set_touch_modal(TouchModal): bool,
        /// Lets a dropdown overlap its anchor.
        set_overlap_anchor(OverlapAnchor): bool,
        /// Sets the popup's `INPUT_METHOD_*` mode.
        set_input_method_mode(InputMethodMode): i32,
        /// Sets the original WindowManager soft-input flags.
        set_soft_input_mode(SoftInputMode): i32,
        /// Sets the window animation style resource.
        set_animation_style(AnimationStyle): i32,
        /// Sets the original WindowManager layout type.
        set_window_layout_type(WindowType): i32,
        /// Sets whether multiple pointers may target different windows.
        set_split_touch_enabled(SplitTouch): bool,
    }

    /// Sets the popup background elevation in pixels.
    pub fn set_elevation(&self, elevation: f32) -> Result<(), CallbackFailure> {
        self.set(Property::Elevation, elevation.to_bits() as i32)
    }

    get_options! {
        /// Returns the requested width rather than a measured window size.
        width(Width): i32 => std::convert::identity,
        /// Returns the requested height rather than a measured window size.
        height(Height): i32 => std::convert::identity,
        /// Returns whether the popup is configured to take focus.
        is_focusable(Focusable): bool => |value| value != 0,
        /// Returns whether the popup receives touches.
        is_touchable(Touchable): bool => |value| value != 0,
        /// Returns whether the popup receives touches outside the window.
        is_outside_touchable(OutsideTouchable): bool => |value| value != 0,
        /// Returns whether clipping is enabled.
        is_clipping_enabled(Clipping): bool => |value| value != 0,
        /// Returns whether clipping uses the screen.
        is_clipped_to_screen(ClipToScreen): bool => |value| value != 0,
        /// Returns whether placement uses screen coordinates.
        is_laid_out_in_screen(InScreen): bool => |value| value != 0,
        /// Returns whether placement uses the original parent decor frame.
        is_attached_in_decor(AttachedInDecor): bool => |value| value != 0,
        /// Returns whether touches are modal to this popup.
        is_touch_modal(TouchModal): bool => |value| value != 0,
        /// Returns whether this popup overlaps its anchor.
        overlap_anchor(OverlapAnchor): bool => |value| value != 0,
        /// Returns the requested input-method mode.
        input_method_mode(InputMethodMode): i32 => std::convert::identity,
        /// Returns the original soft-input flags.
        soft_input_mode(SoftInputMode): i32 => std::convert::identity,
        /// Returns the animation resource ID assigned to this popup.
        animation_style(AnimationStyle): i32 => std::convert::identity,
        /// Returns the WindowManager type assigned to this popup.
        window_layout_type(WindowType): i32 => std::convert::identity,
        /// Returns the original background elevation in pixels.
        elevation(Elevation): f32 => |value| f32::from_bits(value as u32),
        /// Returns the split-touch setting with the original target-SDK default.
        is_split_touch_enabled(SplitTouch): bool => |value| value != 0,
    }

    fn property(&self, property: Property) -> Result<i32, CallbackFailure> {
        receive(|output| unsafe {
            native_popup_window_sdk_property(&self.0, property as u32, output)
        })
    }

    fn set(&self, property: Property, value: i32) -> Result<(), CallbackFailure> {
        check(unsafe { native_popup_window_sdk_set_property(&self.0, property as u32, value) })
    }
}

pub(crate) fn install_dismiss_callback<F>(
    callback: Option<Rc<F>>,
    register: impl FnOnce(*const OnDismiss) -> *mut c_void,
) -> Result<(), CallbackFailure>
where
    F: Fn() -> Result<(), CallbackFailure> + 'static,
{
    let callback = callback.map(|callback| OnDismiss {
        receiver: unsafe {
            Reference::from_raw_parts(Rc::into_raw(callback).cast(), retain::<F>, release::<F>)
        },
        invoke: dismiss::<F>,
    });
    check(register(
        callback.as_ref().map_or(ptr::null(), ptr::from_ref),
    ))
}

fn view_pointer(view: Option<&View<'_>>) -> *const Reference {
    view.map_or(ptr::null(), |view| view.as_reference())
}

// API: M:android.widget.PopupWindow#setOnDismissListener(android.widget.PopupWindow.OnDismissListener)
unsafe extern "C" fn retain<F>(data: *const c_void) {
    unsafe { Rc::increment_strong_count(data.cast::<F>()) };
}

// API: M:android.widget.PopupWindow#setOnDismissListener(android.widget.PopupWindow.OnDismissListener)
unsafe extern "C" fn release<F>(data: *const c_void) {
    drop(unsafe { Rc::from_raw(data.cast::<F>()) });
}

// API: M:android.widget.PopupWindow.OnDismissListener#onDismiss()
unsafe extern "C" fn dismiss<F>(data: *const c_void) -> *mut c_void
where
    F: Fn() -> Result<(), CallbackFailure> + 'static,
{
    let callback = unsafe { &*data.cast::<F>() };
    let result = catch_unwind(AssertUnwindSafe(callback)).unwrap_or_else(|_| {
        Err(CallbackFailure::new(std::io::Error::other(
            "popup dismissal listener panicked",
        )))
    });
    result
        .err()
        .map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

fn receive<T>(invoke: impl FnOnce(*mut T) -> *mut c_void) -> Result<T, CallbackFailure> {
    let mut result = MaybeUninit::uninit();
    check(invoke(result.as_mut_ptr()))?;
    Ok(unsafe { result.assume_init() })
}

fn receive_optional<T>(
    invoke: impl FnOnce(*mut bool, *mut T) -> *mut c_void,
) -> Result<Option<T>, CallbackFailure> {
    let mut output = MaybeUninit::uninit();
    let present = receive(|present| invoke(present, output.as_mut_ptr()))?;
    Ok(present.then(|| unsafe { output.assume_init() }))
}

fn check(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() {
        Ok(())
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(error) })
    }
}

extern "C" {
    fn native_popup_window_sdk_set_touch_interceptor(
        popup: *const Reference,
        listener: Option<&item_listener_abi::TouchListener>,
    ) -> *mut c_void;
    fn native_popup_window_sdk_content(
        popup: *const Reference,
        present: *mut bool,
        output: *mut ViewObjectResult,
    ) -> *mut c_void;
    fn native_popup_window_sdk_background(
        popup: *const Reference,
        present: *mut bool,
        output: *mut DrawableValue,
    ) -> *mut c_void;
    fn native_popup_window_sdk_property(
        popup: *const Reference,
        property: u32,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_popup_window_sdk_epicenter(
        popup: *const Reference,
        present: *mut bool,
        output: *mut [i32; 4],
    ) -> *mut c_void;
    fn native_popup_window_sdk_set_epicenter(
        popup: *const Reference,
        rect: Option<&[i32; 4]>,
    ) -> *mut c_void;
    fn native_popup_window_sdk_ignore_cheek_press(popup: *const Reference) -> *mut c_void;
    fn native_popup_window_sdk_set_layout_mode(
        popup: *const Reference,
        width: i32,
        height: i32,
    ) -> *mut c_void;
    fn native_popup_window_sdk_set_transition(
        popup: *const Reference,
        exiting: bool,
        transition: Option<&Reference>,
    ) -> *mut c_void;
    fn native_popup_window_sdk_transition(
        popup: *const Reference,
        exiting: bool,
        present: *mut bool,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_popup_window_sdk_styled(
        context: *const ConstructorContext,
        attributes: *const XmlParserSdkView,
        default_style: bool,
        style_attribute: u32,
        style_resource: u32,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_popup_window_sdk_set_background(
        popup: *const Reference,
        drawable: *const Reference,
    ) -> *mut c_void;
    fn native_popup_window_sdk_new(
        content: *const Reference,
        width: i32,
        height: i32,
        focusable: bool,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_popup_window_sdk_set_content(
        popup: *const Reference,
        view: *const Reference,
    ) -> *mut c_void;
    fn native_popup_window_sdk_show(
        popup: *const Reference,
        view: *const Reference,
        dropdown: bool,
        gravity: i32,
        x: i32,
        y: i32,
    ) -> *mut c_void;
    fn native_popup_window_sdk_dismiss(popup: *const Reference) -> *mut c_void;
    fn native_popup_window_sdk_state(
        popup: *const Reference,
        above: bool,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_popup_window_sdk_update(
        popup: *const Reference,
        anchor: *const Reference,
        update_position: bool,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        force: bool,
    ) -> *mut c_void;
    fn native_popup_window_sdk_update_size(
        popup: *const Reference,
        width: i32,
        height: i32,
    ) -> *mut c_void;
    fn native_popup_window_sdk_maximum_height(
        popup: *const Reference,
        anchor: *const Reference,
        y: i32,
        ignore_bottom: bool,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_popup_window_sdk_set_property(
        popup: *const Reference,
        property: u32,
        value: i32,
    ) -> *mut c_void;
    fn native_popup_window_sdk_set_on_dismiss(
        popup: *const Reference,
        listener: *const OnDismiss,
    ) -> *mut c_void;
}
