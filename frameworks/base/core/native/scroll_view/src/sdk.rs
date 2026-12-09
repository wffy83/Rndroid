// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/ScrollView.java
// Copyright (C) 2006 The Android Open Source Project

//! ScrollView's public constructors and viewport property on the original owner.

use super::{r, ScrollView};
use crate::native_view::{
    acquire_view_reference, constructor_attributes, constructor_context,
    object_abi::{ConstructorContext, Object},
    object_owner::{check_ui_owner, result as view_result},
    ConstructorResources, ViewObject,
};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlParserSdkView;
use std::{ffi::c_void, ptr, sync::PoisonError};

/// # Safety
/// The original ScrollView stays live on its UI owner through frame callbacks.
// API: M:android.view.View#computeScroll()
#[no_mangle]
pub unsafe extern "C" fn native_scroll_view_sdk_compute_scroll(view: *const Reference) -> *mut c_void {
    finish(unsafe { with_scroll_view(view, |scroll| scroll.compute_scroll()) })
}

/// # Safety
/// The original views and writable Rect stay live through layout and scroll callbacks.
// API: M:android.view.ViewGroup#requestChildRectangleOnScreen(android.view.View,android.graphics.Rect,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_scroll_view_sdk_request_child_rectangle(
    view: *const Reference,
    child: *const Reference,
    rect: *const Reference,
    immediate: bool,
    output: *mut bool,
) -> *mut c_void {
    finish(unsafe {
        with_scroll_view(view, |scroll| {
            let child = acquire_view_reference(child)?;
            check_ui_owner(child.view())?;
            let rect = rect.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let rect = crate::native_rect_sdk_owner::acquire(rect)?;
            let bounds = {
                let mut rect = rect.lock().unwrap_or_else(PoisonError::into_inner);
                let mut bounds = [rect.left, rect.top, rect.right, rect.bottom];
                child.view().offset_content_rect_into_parent(&mut bounds);
                let [left, top, right, bottom] = bounds;
                *rect = crate::native_rect::Rect { left, top, right, bottom };
                bounds
            };
            // The caller's Rect already carries the parent coordinates when
            // onScrollChanged or another app callback observes it.
            output.write(scroll.scroll_to_child_rect(bounds, immediate)?);
            Ok(())
        })
    })
}

/// # Safety
/// The original ScrollView and rectangle are live on their owner and output is writable.
// API: M:android.widget.ScrollView#computeScrollDeltaToGetChildRectOnScreen(android.graphics.Rect)
#[no_mangle]
pub unsafe extern "C" fn native_scroll_view_sdk_scroll_delta_to_reveal(
    view: *const Reference,
    rect: &[i32; 4],
    output: *mut i32,
) -> *mut c_void {
    finish(unsafe {
        with_scroll_view(view, |scroll| {
            output.write(scroll.scroll_delta_to_reveal(*rect)?);
            Ok(())
        })
    })
}

/// # Safety
/// Context and attributes are live constructor loans. Output is one writable
/// owned View result slot, initialized only on success.
// API: C:android.widget.ScrollView#<init>(android.content.Context), C:android.widget.ScrollView#<init>(android.content.Context,android.util.AttributeSet), C:android.widget.ScrollView#<init>(android.content.Context,android.util.AttributeSet,int), C:android.widget.ScrollView#<init>(android.content.Context,android.util.AttributeSet,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_scroll_view_sdk_new(
    context: *const ConstructorContext,
    attributes: *const XmlParserSdkView,
    default_style_attribute: bool,
    style_attribute: u32,
    style_resource: u32,
    output: *mut Object,
) -> *mut c_void {
    let result = (|| {
        let arguments = constructor_context::arguments(&*context)?;
        let mut parser = constructor_attributes(attributes)?;
        let layout = parser
            .as_ref()
            .map_or(0, |parser| parser.source_resource_id());
        let ids = ConstructorResources::framework();
        let attribute = if default_style_attribute {
            r::SCROLL_VIEW_STYLE
        } else {
            style_attribute
        };
        let scroll = ScrollView::new_styled(
            arguments.context,
            &ids,
            parser.as_mut(),
            layout,
            [attribute, style_resource],
        )?;
        output.write(view_result(scroll.frame.view().reference()?));
        Ok(())
    })();
    finish(result)
}

/// # Safety
/// The reference is a live View loan from the SDK. Output is writable.
// API: M:android.widget.ScrollView#isFillViewport()
#[no_mangle]
pub unsafe extern "C" fn native_scroll_view_sdk_is_fill_viewport(
    view: *const Reference,
    output: *mut bool,
) -> *mut c_void {
    finish(with_scroll_view(view, |scroll| {
        output.write(scroll.is_fill_viewport());
        Ok(())
    }))
}

/// # Safety
/// The reference is a live View loan from the SDK.
// API: M:android.widget.ScrollView#setFillViewport(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_scroll_view_sdk_set_fill_viewport(
    view: *const Reference,
    fill: bool,
) -> *mut c_void {
    finish(with_scroll_view(view, |scroll| {
        scroll.set_fill_viewport(fill)
    }))
}

/// # Safety
/// Live ScrollView on its original UI owner through animation scheduling.
// API: M:android.widget.ScrollView#fling(int)
#[no_mangle]
pub unsafe extern "C" fn native_scroll_view_sdk_fling(
    view: *const Reference,
    velocity_y: i32,
) -> *mut c_void {
    finish(unsafe { with_scroll_view(view, |scroll| scroll.fling(velocity_y)) })
}

/// # Safety
/// The receiver is live and the result slot is writable.
// API: M:android.widget.ScrollView#isSmoothScrollingEnabled()
#[no_mangle]
pub unsafe extern "C" fn native_scroll_view_sdk_is_smooth_scrolling_enabled(
    view: *const Reference,
    output: *mut bool,
) -> *mut c_void {
    finish(with_scroll_view(view, |scroll| {
        output.write(scroll.is_smooth_scrolling_enabled());
        Ok(())
    }))
}

/// # Safety
/// The receiver stays rooted on its UI owner through the call.
// API: M:android.widget.ScrollView#setSmoothScrollingEnabled(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_scroll_view_sdk_set_smooth_scrolling_enabled(
    view: *const Reference,
    value: bool,
) -> *mut c_void {
    finish(with_scroll_view(view, |scroll| {
        scroll.set_smooth_scrolling_enabled(value);
        Ok(())
    }))
}

/// # Safety
/// The receiver stays rooted on its UI owner through the call.
// API: M:android.widget.ScrollView#setEdgeEffectColor(int)
#[no_mangle]
pub unsafe extern "C" fn native_scroll_view_sdk_set_edge_effect_color(
    view: *const Reference,
    value: u32,
) -> *mut c_void {
    finish(with_scroll_view(view, |scroll| {
        scroll.set_edge_effect_color(value);
        Ok(())
    }))
}

/// # Safety
/// The receiver stays rooted on its UI owner through the call.
// API: M:android.widget.ScrollView#setTopEdgeEffectColor(int)
#[no_mangle]
pub unsafe extern "C" fn native_scroll_view_sdk_set_top_edge_effect_color(
    view: *const Reference,
    value: u32,
) -> *mut c_void {
    finish(with_scroll_view(view, |scroll| {
        scroll.set_top_edge_effect_color(value);
        Ok(())
    }))
}

/// # Safety
/// The receiver stays rooted on its UI owner through the call.
// API: M:android.widget.ScrollView#setBottomEdgeEffectColor(int)
#[no_mangle]
pub unsafe extern "C" fn native_scroll_view_sdk_set_bottom_edge_effect_color(
    view: *const Reference,
    value: u32,
) -> *mut c_void {
    finish(with_scroll_view(view, |scroll| {
        scroll.set_bottom_edge_effect_color(value);
        Ok(())
    }))
}

/// # Safety
/// The receiver is live and the result slot is writable.
// API: M:android.widget.ScrollView#getTopEdgeEffectColor()
#[no_mangle]
pub unsafe extern "C" fn native_scroll_view_sdk_top_edge_effect_color(
    view: *const Reference,
    output: *mut u32,
) -> *mut c_void {
    finish(with_scroll_view(view, |scroll| {
        output.write(scroll.top_edge_effect_color());
        Ok(())
    }))
}

/// # Safety
/// The receiver is live and the result slot is writable.
// API: M:android.widget.ScrollView#getBottomEdgeEffectColor()
#[no_mangle]
pub unsafe extern "C" fn native_scroll_view_sdk_bottom_edge_effect_color(
    view: *const Reference,
    output: *mut u32,
) -> *mut c_void {
    finish(with_scroll_view(view, |scroll| {
        output.write(scroll.bottom_edge_effect_color());
        Ok(())
    }))
}

/// # Safety
/// The receiver is live and the result slot is writable.
// API: M:android.widget.ScrollView#getMaxScrollAmount()
#[no_mangle]
pub unsafe extern "C" fn native_scroll_view_sdk_max_scroll_amount(
    view: *const Reference,
    output: *mut i32,
) -> *mut c_void {
    finish(with_scroll_view(view, |scroll| {
        output.write(scroll.max_scroll_amount());
        Ok(())
    }))
}

/// # Safety
/// The receiver stays rooted on its UI owner through the call.
// API: M:android.widget.ScrollView#smoothScrollBy(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_scroll_view_sdk_smooth_scroll_by(
    view: *const Reference,
    x: i32,
    y: i32,
) -> *mut c_void {
    finish(with_scroll_view(view, |scroll| {
        scroll.smooth_scroll_by(x, y)
    }))
}

/// # Safety
/// The receiver stays rooted on its UI owner through the call.
// API: M:android.widget.ScrollView#smoothScrollTo(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_scroll_view_sdk_smooth_scroll_to(
    view: *const Reference,
    x: i32,
    y: i32,
) -> *mut c_void {
    finish(with_scroll_view(view, |scroll| {
        scroll.smooth_scroll_to(x, y)
    }))
}

/// # Safety
/// Both original View references remain rooted on their UI owner through callbacks.
// API: M:android.widget.ScrollView#scrollToDescendant(android.view.View)
#[no_mangle]
pub unsafe extern "C" fn native_scroll_view_sdk_scroll_to_descendant(
    view: *const Reference,
    descendant: *const Reference,
) -> *mut c_void {
    finish(unsafe {
        with_scroll_view(view, |scroll| {
            let descendant = acquire_view_reference(descendant)?;
            check_ui_owner(descendant.view())?;
            scroll.reveal_descendant(&descendant)
        })
    })
}

/// # Safety
/// The receiver remains rooted on its UI owner through focus callbacks. Output is writable.
// API: M:android.widget.ScrollView#pageScroll(int)
#[no_mangle]
pub unsafe extern "C" fn native_scroll_view_sdk_page_scroll(
    view: *const Reference,
    direction: i32,
    output: *mut bool,
) -> *mut c_void {
    finish(unsafe {
        with_scroll_view(view, |scroll| {
            output.write(scroll.scroll_page(direction)?);
            Ok(())
        })
    })
}

/// # Safety
/// The receiver remains rooted on its UI owner through focus callbacks. Output is writable.
// API: M:android.widget.ScrollView#fullScroll(int)
#[no_mangle]
pub unsafe extern "C" fn native_scroll_view_sdk_full_scroll(
    view: *const Reference,
    direction: i32,
    output: *mut bool,
) -> *mut c_void {
    finish(unsafe {
        with_scroll_view(view, |scroll| {
            output.write(scroll.scroll_full(direction)?);
            Ok(())
        })
    })
}

/// # Safety
/// The receiver remains rooted on its UI owner through focus callbacks. Output is writable.
// API: M:android.widget.ScrollView#arrowScroll(int)
#[no_mangle]
pub unsafe extern "C" fn native_scroll_view_sdk_arrow_scroll(
    view: *const Reference,
    direction: i32,
    output: *mut bool,
) -> *mut c_void {
    finish(unsafe {
        with_scroll_view(view, |scroll| {
            output.write(scroll.scroll_arrow(direction)?);
            Ok(())
        })
    })
}

/// # Safety
/// The original View and KeyEvent are live. Output remains writable through focus callbacks.
// API: M:android.widget.ScrollView#executeKeyEvent(android.view.KeyEvent)
#[no_mangle]
pub unsafe extern "C" fn native_scroll_view_sdk_execute_key_event(
    view: *const Reference,
    event: *const Reference,
    output: *mut bool,
) -> *mut c_void {
    finish(unsafe {
        with_scroll_view(view, |scroll| {
            let event = event
                .as_ref()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let event = crate::native_key_event::key_event_from_reference(event)?;
            output.write(scroll.execute_key_event(event)?);
            Ok(())
        })
    })
}

unsafe fn with_scroll_view(
    view: *const Reference,
    operation: impl FnOnce(&ScrollView) -> Result<(), CallbackFailure>,
) -> Result<(), CallbackFailure> {
    let view = acquire_view_reference(view)?;
    check_ui_owner(view.view())?;
    let receiver = view.allocation()?;
    let scroll = receiver
        .scroll_view_superclass()
        .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
    operation(scroll)
}

fn finish(result: Result<(), CallbackFailure>) -> *mut c_void {
    result
        .err()
        .map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}
