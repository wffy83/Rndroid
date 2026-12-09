// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/PopupWindow.java
//   Copyright (C) 2007 The Android Open Source Project

//! Public PopupWindow C SDK. Internal consumers use the same PopupWindow owner directly.
use super::{
    abi::{OnDismiss, Property},
    DismissListener, PopupWindow, Result,
};
use crate::{
    native_handler_runtime_owner::OwnerLocalValue,
    native_view::{
        acquire_view_reference, bind_touch_listener, constructor_attributes, constructor_context,
        item_listener_abi::TouchListener,
        object_abi::{ConstructorContext, Object},
        object_owner::result as view_result,
        ViewReference,
    },
};
use native_application_abi::{DeclaredReferenceClass, Reference};
use native_drawable_client::class_abi::DrawableValue;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlParserSdkView;
use std::{ffi::c_void, ptr, sync::Arc};

static POPUP_WINDOW: DeclaredReferenceClass = DeclaredReferenceClass::new();

/// # Safety
/// The original PopupWindow and nullable callback stay live on the installing Looper.
// API: M:android.widget.PopupWindow#setTouchInterceptor(android.view.View.OnTouchListener)
#[no_mangle]
pub unsafe extern "C" fn native_popup_window_sdk_set_touch_interceptor(
    popup: *const Reference,
    listener: Option<&TouchListener>,
) -> *mut c_void {
    finish((|| {
        let popup = unsafe { receiver(popup)? };
        let listener = unsafe { bind_touch_listener(listener)? };
        popup.set_touch_interceptor(listener);
        Ok(())
    })())
}

/// # Safety
/// The original PopupWindow and writable nullable result stay live on their owner.
// API: M:android.widget.PopupWindow#getContentView()
#[no_mangle]
pub unsafe extern "C" fn native_popup_window_sdk_content(
    popup: *const Reference,
    present: *mut bool,
    output: *mut Object,
) -> *mut c_void {
    finish((|| {
        let popup = unsafe { receiver(popup)? };
        let content = popup.state().content.clone();
        unsafe {
            present.write(content.is_some());
            if let Some(content) = content {
                output.write(view_result(content));
            }
        }
        Ok(())
    })())
}

/// # Safety
/// The original PopupWindow and writable nullable result stay live on their owner.
// API: M:android.widget.PopupWindow#getBackground()
#[no_mangle]
pub unsafe extern "C" fn native_popup_window_sdk_background(
    popup: *const Reference,
    present: *mut bool,
    output: *mut DrawableValue,
) -> *mut c_void {
    finish((|| {
        let popup = unsafe { receiver(popup)? };
        let background = popup.state().background.clone();
        unsafe {
            present.write(background.is_some());
            if let Some(background) = background {
                output.write(DrawableValue::from_owner(
                    crate::native_graphics_drawable::sdk::reference(&background),
                ));
            }
        }
        Ok(())
    })())
}

/// # Safety
/// The original PopupWindow and result stay live on the original owner.
// API: M:android.widget.PopupWindow#getWidth(), M:android.widget.PopupWindow#getHeight(), M:android.widget.PopupWindow#isFocusable(), M:android.widget.PopupWindow#isTouchable(), M:android.widget.PopupWindow#isOutsideTouchable(), M:android.widget.PopupWindow#isClippingEnabled(), M:android.widget.PopupWindow#isClippedToScreen(), M:android.widget.PopupWindow#isLaidOutInScreen(), M:android.widget.PopupWindow#isAttachedInDecor(), M:android.widget.PopupWindow#isTouchModal(), M:android.widget.PopupWindow#getOverlapAnchor(), M:android.widget.PopupWindow#getInputMethodMode(), M:android.widget.PopupWindow#getSoftInputMode(), M:android.widget.PopupWindow#getAnimationStyle(), M:android.widget.PopupWindow#getWindowLayoutType(), M:android.widget.PopupWindow#getElevation(), M:android.widget.PopupWindow#isSplitTouchEnabled()
#[no_mangle]
pub unsafe extern "C" fn native_popup_window_sdk_property(
    popup: *const Reference,
    property: u32,
    output: *mut i32,
) -> *mut c_void {
    finish((|| {
        let popup = unsafe { receiver(popup)? };
        let property = Property::from_raw(property)
            .ok_or_else(|| native_throwable_sdk::illegal_argument_message(None))?;
        let (options, context) = {
            let state = popup.state();
            let context = if matches!(property, Property::SplitTouch)
                && state.options.split_touch.is_none()
            {
                state.context.clone()
            } else {
                None
            };
            (state.options, context)
        };
        let value = match property {
            Property::Width => options.dimensions[0],
            Property::Height => options.dimensions[1],
            Property::Focusable => i32::from(options.focusable),
            Property::Touchable => i32::from(options.touchable),
            Property::OutsideTouchable => i32::from(options.outside_touchable),
            Property::Clipping => i32::from(options.clipping_enabled),
            Property::ClipToScreen => i32::from(options.clip_to_screen),
            Property::InScreen => i32::from(options.layout_in_screen),
            Property::AttachedInDecor => i32::from(options.attached_in_decor),
            Property::TouchModal => i32::from(!options.not_touch_modal),
            Property::OverlapAnchor => i32::from(options.overlap_anchor),
            Property::InputMethodMode => options.input_method_mode,
            Property::SoftInputMode => options.soft_input_mode,
            Property::AnimationStyle => options.animation_style,
            Property::WindowType => options.window_type,
            Property::Elevation => options.elevation.to_bits() as i32,
            Property::SplitTouch => i32::from(match options.split_touch {
                Some(enabled) => enabled,
                None => context
                    .map(|context| context.context.application_target_sdk())
                    .transpose()?
                    .is_some_and(|target| target >= 11),
            }),
        };
        unsafe {
            output.write(value);
        }
        Ok(())
    })())
}

/// # Safety
/// The original PopupWindow and writable nullable result stay live on their owner.
// API: M:android.widget.PopupWindow#getEpicenterBounds()
#[no_mangle]
pub unsafe extern "C" fn native_popup_window_sdk_epicenter(
    popup: *const Reference,
    present: *mut bool,
    output: *mut [i32; 4],
) -> *mut c_void {
    finish(unsafe {
        receiver(popup).map(|popup| {
            let rect = popup.state().epicenter;
            present.write(rect.is_some());
            if let Some(rect) = rect {
                output.write([rect.left, rect.top, rect.right, rect.bottom]);
            }
        })
    })
}

/// # Safety
/// The original PopupWindow and nullable rectangle are live on their owner.
// API: M:android.widget.PopupWindow#setEpicenterBounds(android.graphics.Rect)
#[no_mangle]
pub unsafe extern "C" fn native_popup_window_sdk_set_epicenter(
    popup: *const Reference,
    rect: Option<&[i32; 4]>,
) -> *mut c_void {
    finish(unsafe {
        receiver(popup).map(|popup| {
            popup.state().epicenter =
                rect.map(|[left, top, right, bottom]| crate::native_rect::Rect {
                    left: *left,
                    top: *top,
                    right: *right,
                    bottom: *bottom,
                });
        })
    })
}

/// # Safety
/// The original PopupWindow remains live on its owner.
// API: M:android.widget.PopupWindow#setIgnoreCheekPress()
#[no_mangle]
pub unsafe extern "C" fn native_popup_window_sdk_ignore_cheek_press(
    popup: *const Reference,
) -> *mut c_void {
    finish(unsafe { receiver(popup).map(|popup| popup.state().options.ignore_cheek_press = true) })
}

/// # Safety
/// The original PopupWindow remains live on its owner.
// API: M:android.widget.PopupWindow#setWindowLayoutMode(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_popup_window_sdk_set_layout_mode(
    popup: *const Reference,
    width: i32,
    height: i32,
) -> *mut c_void {
    finish(unsafe {
        receiver(popup).map(|popup| popup.state().options.dimension_modes = [width, height])
    })
}

/// # Safety
/// The original PopupWindow and optional Transition stay live on their owner.
// API: M:android.widget.PopupWindow#setEnterTransition(android.transition.Transition), M:android.widget.PopupWindow#setExitTransition(android.transition.Transition)
#[no_mangle]
pub unsafe extern "C" fn native_popup_window_sdk_set_transition(
    popup: *const Reference,
    exiting: bool,
    transition: Option<&Reference>,
) -> *mut c_void {
    finish((|| {
        let popup = unsafe { receiver(popup)? };
        let transition = transition
            .map(|value| unsafe { crate::native_transition::sdk::acquire(value) })
            .transpose()?;
        let retired = {
            let mut state = popup.state();
            let slot = if exiting {
                &mut state.exit_transition
            } else {
                &mut state.enter_transition
            };
            std::mem::replace(slot, transition)
        };
        drop(retired);
        Ok(())
    })())
}

/// # Safety
/// The original window and both nullable output slots stay live on the current owner.
// API: M:android.widget.PopupWindow#getEnterTransition(), M:android.widget.PopupWindow#getExitTransition()
#[no_mangle]
pub unsafe extern "C" fn native_popup_window_sdk_transition(
    popup: *const Reference,
    exiting: bool,
    present: *mut bool,
    output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let popup = unsafe { receiver(popup)? };
        let transition = {
            let state = popup.state();
            if exiting {
                state.exit_transition.clone()
            } else {
                state.enter_transition.clone()
            }
        };
        unsafe {
            present.write(transition.is_some());
            if let Some(transition) = transition {
                output.write(crate::native_transition::sdk::reference(transition));
            }
        }
        Ok(())
    })())
}

// API: C:android.widget.PopupWindow#<init>()
unsafe extern "C" fn retain(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<PopupWindow>()) };
}

// API: C:android.widget.PopupWindow#<init>()
unsafe extern "C" fn release(data: *const c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<PopupWindow>()) });
}

fn popup_reference(popup: Arc<PopupWindow>) -> Reference {
    let raw = Arc::into_raw(popup).cast();
    unsafe { Reference::from_class_parts(raw, retain, release, POPUP_WINDOW.identity()) }
}

/// # Safety
/// The constructor loans remain live and the writable output receives one owned PopupWindow.
// API: C:android.widget.PopupWindow#<init>(android.content.Context), C:android.widget.PopupWindow#<init>(android.content.Context,android.util.AttributeSet), C:android.widget.PopupWindow#<init>(android.content.Context,android.util.AttributeSet,int), C:android.widget.PopupWindow#<init>(android.content.Context,android.util.AttributeSet,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_popup_window_sdk_styled(
    context: *const ConstructorContext,
    attributes: *const XmlParserSdkView,
    default_style: bool,
    style_attribute: u32,
    style_resource: u32,
    output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let context =
            unsafe { context.as_ref() }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let arguments = unsafe { constructor_context::arguments(context)? };
        let mut parser = unsafe { constructor_attributes(attributes)? };
        let attr = if default_style {
            super::r::POPUP_WINDOW_STYLE
        } else {
            style_attribute
        };
        let popup = unsafe {
            PopupWindow::new_styled(arguments.context, parser.as_mut(), [attr, style_resource], super::ContextOwnership::Standalone)?
        };
        unsafe {
            output.write(popup_reference(popup));
        }
        Ok(())
    })())
}

unsafe fn receiver<'a>(popup: *const Reference) -> Result<&'a PopupWindow> {
    let popup = unsafe { popup.as_ref() }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !popup.has_class(POPUP_WINDOW.identity()) {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    let popup = unsafe { &*popup.as_ptr().cast::<PopupWindow>() };
    popup.check_owner()?;
    Ok(popup)
}

/// # Safety
/// Keep the original popup and optional drawable alive on the popup owner.
// API: M:android.widget.PopupWindow#setBackgroundDrawable(android.graphics.drawable.Drawable)
#[no_mangle]
pub unsafe extern "C" fn native_popup_window_sdk_set_background(
    popup: *const Reference,
    drawable: *const Reference,
) -> *mut c_void {
    finish((|| {
        let popup = unsafe { receiver(popup)? };
        let drawable = unsafe {
            drawable
                .as_ref()
                .map(|value| crate::native_graphics_drawable::sdk::acquire(value))
                .transpose()?
        };
        unsafe { popup.set_background(drawable) }
    })())
}

unsafe fn optional_view(view: *const Reference) -> Result<Option<ViewReference>> {
    if view.is_null() {
        Ok(None)
    } else {
        unsafe { acquire_view_reference(view).map(Some) }
    }
}

fn finish(result: Result<()>) -> *mut c_void {
    result
        .err()
        .map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// The nullable content loan is live on its View owner and the output is writable.
// API: C:android.widget.PopupWindow#<init>(), C:android.widget.PopupWindow#<init>(int,int), C:android.widget.PopupWindow#<init>(android.view.View), C:android.widget.PopupWindow#<init>(android.view.View,int,int), C:android.widget.PopupWindow#<init>(android.view.View,int,int,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_popup_window_sdk_new(
    content: *const Reference,
    width: i32,
    height: i32,
    focusable: bool,
    output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let popup =
            unsafe { PopupWindow::new(optional_view(content)?, [width, height], focusable)? };
        unsafe { output.write(popup_reference(popup)) };
        Ok(())
    })())
}

/// # Safety
/// Keep this popup and its nullable content live on the popup owner.
// API: M:android.widget.PopupWindow#setContentView(android.view.View)
#[no_mangle]
pub unsafe extern "C" fn native_popup_window_sdk_set_content(
    popup: *const Reference,
    view: *const Reference,
) -> *mut c_void {
    finish(unsafe { receiver(popup).and_then(|popup| popup.set_content(optional_view(view)?)) })
}

/// # Safety
/// Receiver and View remain live on their original owner during the actual window add.
// API: M:android.widget.PopupWindow#showAtLocation(android.view.View,int,int,int), M:android.widget.PopupWindow#showAsDropDown(android.view.View), M:android.widget.PopupWindow#showAsDropDown(android.view.View,int,int), M:android.widget.PopupWindow#showAsDropDown(android.view.View,int,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_popup_window_sdk_show(
    popup: *const Reference,
    view: *const Reference,
    dropdown: bool,
    gravity: i32,
    x: i32,
    y: i32,
) -> *mut c_void {
    finish((|| {
        let popup = unsafe { receiver(popup)? };
        let view = unsafe { acquire_view_reference(view)? };
        if dropdown {
            unsafe { popup.show_as_dropdown(&view, gravity, [x, y]) }
        } else {
            unsafe { popup.show_at_location(&view, gravity, [x, y]) }
        }
    })())
}

/// # Safety
/// The receiver stays live on its original window owner through the removal and callbacks.
// API: M:android.widget.PopupWindow#dismiss()
#[no_mangle]
pub unsafe extern "C" fn native_popup_window_sdk_dismiss(popup: *const Reference) -> *mut c_void {
    finish(unsafe { receiver(popup).and_then(|popup| popup.dismiss()) })
}

/// # Safety
/// The original receiver stays live and the output is writable.
// API: M:android.widget.PopupWindow#isShowing(), M:android.widget.PopupWindow#isAboveAnchor()
#[no_mangle]
pub unsafe extern "C" fn native_popup_window_sdk_state(
    popup: *const Reference,
    above: bool,
    output: *mut bool,
) -> *mut c_void {
    finish(unsafe {
        receiver(popup).map(|popup| {
            output.write(if above {
                popup.is_above_anchor()
            } else {
                popup.is_showing()
            })
        })
    })
}

/// # Safety
/// Receiver and nullable anchor are live on their original owner through the update.
// API: M:android.widget.PopupWindow#update(), M:android.widget.PopupWindow#update(int,int,int,int), M:android.widget.PopupWindow#update(int,int,int,int,boolean), M:android.widget.PopupWindow#update(android.view.View,int,int), M:android.widget.PopupWindow#update(android.view.View,int,int,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_popup_window_sdk_update(
    popup: *const Reference,
    anchor: *const Reference,
    update_position: bool,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    force: bool,
) -> *mut c_void {
    finish((|| {
        let popup = unsafe { receiver(popup)? };
        let position = update_position.then_some([x, y]);
        if let Some(anchor) = unsafe { optional_view(anchor)? } {
            unsafe { popup.update_anchor(&anchor, position, [width, height]) }
        } else {
            unsafe { popup.update_position(position, [width, height], force) }
        }
    })())
}

/// # Safety
/// The receiver remains live on the original popup owner through the update.
// API: M:android.widget.PopupWindow#update(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_popup_window_sdk_update_size(
    popup: *const Reference,
    width: i32,
    height: i32,
) -> *mut c_void {
    finish(unsafe { receiver(popup).and_then(|popup| popup.update_dimensions([width, height])) })
}

/// # Safety
/// Receiver and anchor remain live on their owner, and the output is writable.
// API: M:android.widget.PopupWindow#getMaxAvailableHeight(android.view.View), M:android.widget.PopupWindow#getMaxAvailableHeight(android.view.View,int), M:android.widget.PopupWindow#getMaxAvailableHeight(android.view.View,int,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_popup_window_sdk_maximum_height(
    popup: *const Reference,
    anchor: *const Reference,
    y: i32,
    ignore_bottom: bool,
    output: *mut i32,
) -> *mut c_void {
    finish((|| {
        let popup = unsafe { receiver(popup)? };
        let anchor = unsafe { acquire_view_reference(anchor)? };
        let height = unsafe { popup.maximum_height(&anchor, y, ignore_bottom)? };
        unsafe { output.write(height) };
        Ok(())
    })())
}

/// # Safety
/// Receiver is live on the same popup owner and property is one of the public setters.
// API: M:android.widget.PopupWindow#setWidth(int), M:android.widget.PopupWindow#setHeight(int), M:android.widget.PopupWindow#setFocusable(boolean), M:android.widget.PopupWindow#setTouchable(boolean), M:android.widget.PopupWindow#setOutsideTouchable(boolean), M:android.widget.PopupWindow#setClippingEnabled(boolean), M:android.widget.PopupWindow#setIsClippedToScreen(boolean), M:android.widget.PopupWindow#setIsLaidOutInScreen(boolean), M:android.widget.PopupWindow#setAttachedInDecor(boolean), M:android.widget.PopupWindow#setTouchModal(boolean), M:android.widget.PopupWindow#setOverlapAnchor(boolean), M:android.widget.PopupWindow#setInputMethodMode(int), M:android.widget.PopupWindow#setSoftInputMode(int), M:android.widget.PopupWindow#setAnimationStyle(int), M:android.widget.PopupWindow#setWindowLayoutType(int), M:android.widget.PopupWindow#setElevation(float), M:android.widget.PopupWindow#setSplitTouchEnabled(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_popup_window_sdk_set_property(
    popup: *const Reference,
    property: u32,
    value: i32,
) -> *mut c_void {
    finish((|| {
        let popup = unsafe { receiver(popup)? };
        let property = Property::from_raw(property)
            .ok_or_else(|| native_throwable_sdk::illegal_argument_message(None))?;
        let mut state = popup.state();
        let options = &mut state.options;
        let enabled = value != 0;
        match property {
            Property::Width => options.dimensions[0] = value,
            Property::Height => options.dimensions[1] = value,
            Property::Focusable => options.focusable = enabled,
            Property::Touchable => options.touchable = enabled,
            Property::OutsideTouchable => options.outside_touchable = enabled,
            Property::Clipping => options.clipping_enabled = enabled,
            Property::ClipToScreen => options.clip_to_screen = enabled,
            Property::InScreen => options.layout_in_screen = enabled,
            Property::AttachedInDecor => {
                options.attached_in_decor = enabled;
                options.attached_in_decor_set = true;
            }
            Property::TouchModal => options.not_touch_modal = !enabled,
            Property::OverlapAnchor => options.overlap_anchor = enabled,
            Property::InputMethodMode => options.input_method_mode = value,
            Property::SoftInputMode => options.soft_input_mode = value,
            Property::AnimationStyle => options.animation_style = value,
            Property::WindowType => options.window_type = value,
            Property::Elevation => options.elevation = f32::from_bits(value as u32),
            Property::SplitTouch => options.split_touch = Some(enabled),
        }
        Ok(())
    })())
}

/// # Safety
/// Receiver and nullable same-owner callback descriptor are live on this Looper.
// API: M:android.widget.PopupWindow#setOnDismissListener(android.widget.PopupWindow.OnDismissListener)
#[no_mangle]
pub unsafe extern "C" fn native_popup_window_sdk_set_on_dismiss(
    popup: *const Reference,
    listener: *const OnDismiss,
) -> *mut c_void {
    finish((|| {
        let popup = unsafe { receiver(popup)? };
        set_dismiss_listener(popup, unsafe { listener.as_ref() })
    })())
}

pub(super) fn set_dismiss_listener(
    popup: &PopupWindow,
    listener: Option<&OnDismiss>,
) -> Result<()> {
    let next = if let Some(listener) = listener {
        let listener = OwnerLocalValue::bind(listener.clone(), None)
            .map_err(|_| CallbackFailure::new(native_handler_runtime::LooperError::WrongThread))?;
        let call = move || {
            let error = listener
                .with(|listener| unsafe { (listener.invoke)(listener.receiver.as_ptr()) })
                .map_err(CallbackFailure::new)?;
            if error.is_null() {
                Ok(())
            } else {
                Err(unsafe { CallbackFailure::from_owned_handle(error) })
            }
        };
        Some(Arc::new(call) as Arc<DismissListener>)
    } else {
        None
    };
    let retired = std::mem::replace(&mut popup.state().dismiss_listener, next);
    drop(retired);
    Ok(())
}
