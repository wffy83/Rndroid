// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/ScrollView.java
// Copyright (C) 2006 The Android Open Source Project

//! Safe APP access to the Framework ScrollView.
#![deny(unsafe_op_in_unsafe_fn)]

use crate::{ConstructorContext, View, ViewObjectResult, ViewResult};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlParserSdkView;
use std::{ffi::c_void, mem::MaybeUninit, ptr};

/// The original ScrollView with its Looper-local View and source retained.
pub struct ScrollView(ViewResult);

impl ScrollView {
    /// Original ScrollView(Context).
    pub fn new(context: &ConstructorContext) -> Result<Self, CallbackFailure> {
        Self::construct(context, None, None, 0)
    }

    /// Original ScrollView(Context, AttributeSet); null attributes are valid.
    pub fn from_attributes(
        context: &ConstructorContext,
        attributes: Option<&XmlParserSdkView>,
    ) -> Result<Self, CallbackFailure> {
        Self::construct(context, attributes, None, 0)
    }

    /// Original ScrollView(Context, AttributeSet, defStyleAttr).
    pub fn with_style_attribute(
        context: &ConstructorContext,
        attributes: Option<&XmlParserSdkView>,
        style_attribute: u32,
    ) -> Result<Self, CallbackFailure> {
        Self::with_style(context, attributes, style_attribute, 0)
    }

    /// Original ScrollView(Context, AttributeSet, defStyleAttr, defStyleRes).
    pub fn with_style(
        context: &ConstructorContext,
        attributes: Option<&XmlParserSdkView>,
        style_attribute: u32,
        style_resource: u32,
    ) -> Result<Self, CallbackFailure> {
        Self::construct(context, attributes, Some(style_attribute), style_resource)
    }

    fn construct(
        context: &ConstructorContext,
        attributes: Option<&XmlParserSdkView>,
        style_attribute: Option<u32>,
        style_resource: u32,
    ) -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        // SAFETY: the SDK owns all constructor loans through the call. The
        // provider initializes the owned result only on success.
        unsafe {
            check(native_scroll_view_sdk_new(
                context,
                attributes.map_or(ptr::null(), ptr::from_ref),
                style_attribute.is_none(),
                style_attribute.unwrap_or_default(),
                style_resource,
                output.as_mut_ptr(),
            ))?;
            Ok(Self(ViewResult::from_owned(output.assume_init())))
        }
    }

    /// Borrows the original View for inherited operations.
    pub fn view(&self) -> &View<'static> {
        self.0.view()
    }

    /// Transfers the same owned View to an inherited container operation.
    pub fn into_view_result(self) -> ViewResult {
        self.0
    }

    /// Reads the original fillViewport property.
    pub fn is_fill_viewport(&self) -> Result<bool, CallbackFailure> {
        let mut fill = false;
        // SAFETY: the receiver and result slot live through the synchronous call.
        check(unsafe {
            native_scroll_view_sdk_is_fill_viewport(self.view().as_reference(), &mut fill)
        })?;
        Ok(fill)
    }

    /// Changes the original fillViewport property and requests layout as needed.
    pub fn set_fill_viewport(&self, fill: bool) -> Result<(), CallbackFailure> {
        // SAFETY: the receiver lives through the synchronous call.
        check(unsafe { native_scroll_view_sdk_set_fill_viewport(self.view().as_reference(), fill) })
    }

    /// Reads the original arrow-scroll animation setting.
    pub fn is_smooth_scrolling_enabled(&self) -> Result<bool, CallbackFailure> {
        let mut output = false;
        check(unsafe {
            native_scroll_view_sdk_is_smooth_scrolling_enabled(
                self.view().as_reference(),
                &mut output,
            )
        })?;
        Ok(output)
    }

    /// Controls whether arrow navigation animates its scrolling.
    pub fn set_smooth_scrolling_enabled(&self, value: bool) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_scroll_view_sdk_set_smooth_scrolling_enabled(self.view().as_reference(), value)
        })
    }

    /// Sets both original edge-effect colors in ARGB.
    pub fn set_edge_effect_color(&self, value: u32) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_scroll_view_sdk_set_edge_effect_color(self.view().as_reference(), value)
        })
    }

    /// Sets the original top edge-effect color in ARGB.
    pub fn set_top_edge_effect_color(&self, value: u32) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_scroll_view_sdk_set_top_edge_effect_color(self.view().as_reference(), value)
        })
    }

    /// Sets the original bottom edge-effect color in ARGB.
    pub fn set_bottom_edge_effect_color(&self, value: u32) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_scroll_view_sdk_set_bottom_edge_effect_color(self.view().as_reference(), value)
        })
    }

    /// Reads the original top edge-effect color in ARGB.
    pub fn top_edge_effect_color(&self) -> Result<u32, CallbackFailure> {
        let mut output = 0;
        check(unsafe {
            native_scroll_view_sdk_top_edge_effect_color(self.view().as_reference(), &mut output)
        })?;
        Ok(output)
    }

    /// Reads the original bottom edge-effect color in ARGB.
    pub fn bottom_edge_effect_color(&self) -> Result<u32, CallbackFailure> {
        let mut output = 0;
        check(unsafe {
            native_scroll_view_sdk_bottom_edge_effect_color(self.view().as_reference(), &mut output)
        })?;
        Ok(output)
    }

    /// Reads the original maximum arrow-scroll distance in pixels.
    pub fn max_scroll_amount(&self) -> Result<i32, CallbackFailure> {
        let mut output = 0;
        check(unsafe {
            native_scroll_view_sdk_max_scroll_amount(self.view().as_reference(), &mut output)
        })?;
        Ok(output)
    }

    /// Moves the original ScrollView by the supplied pixel deltas.
    pub fn smooth_scroll_by(&self, x: i32, y: i32) -> Result<(), CallbackFailure> {
        check(unsafe { native_scroll_view_sdk_smooth_scroll_by(self.view().as_reference(), x, y) })
    }

    /// Moves the original ScrollView to the supplied pixel position.
    pub fn smooth_scroll_to(&self, x: i32, y: i32) -> Result<(), CallbackFailure> {
        check(unsafe { native_scroll_view_sdk_smooth_scroll_to(self.view().as_reference(), x, y) })
    }

    /// Calls Android ScrollView.pageScroll and returns whether it scrolled.
    pub fn page_scroll(&self, direction: i32) -> Result<bool, CallbackFailure> {
        let mut handled = false;
        check(unsafe {
            native_scroll_view_sdk_page_scroll(self.view().as_reference(), direction, &mut handled)
        })?;
        Ok(handled)
    }

    /// Calls Android ScrollView.fullScroll and returns whether it scrolled.
    pub fn full_scroll(&self, direction: i32) -> Result<bool, CallbackFailure> {
        let mut handled = false;
        check(unsafe {
            native_scroll_view_sdk_full_scroll(self.view().as_reference(), direction, &mut handled)
        })?;
        Ok(handled)
    }

    /// Calls Android ScrollView.arrowScroll and returns whether it scrolled.
    pub fn arrow_scroll(&self, direction: i32) -> Result<bool, CallbackFailure> {
        let mut handled = false;
        check(unsafe {
            native_scroll_view_sdk_arrow_scroll(self.view().as_reference(), direction, &mut handled)
        })?;
        Ok(handled)
    }

    /// Dispatches the original keyboard action against this ScrollView.
    pub fn execute_key_event(
        &self,
        event: &native_key_event_client::KeyEvent,
    ) -> Result<bool, CallbackFailure> {
        let mut handled = false;
        check(unsafe {
            native_scroll_view_sdk_execute_key_event(
                self.view().as_reference(),
                event.as_reference(),
                &mut handled,
            )
        })?;
        Ok(handled)
    }

    /// Reveals the same descendant, after layout if its geometry is dirty.
    pub fn scroll_to_descendant(&self, descendant: &View<'_>) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_scroll_view_sdk_scroll_to_descendant(
                self.view().as_reference(),
                descendant.as_reference(),
            )
        })
    }

    /// Computes the vertical movement to reveal a rectangle in this ScrollView's coordinates.
    /// The bounds are ordered left, top, right, bottom.
    pub fn scroll_delta_to_reveal(&self, bounds: [i32; 4]) -> Result<i32, CallbackFailure> {
        let mut output = 0;
        check(unsafe {
            native_scroll_view_sdk_scroll_delta_to_reveal(
                self.view().as_reference(),
                &bounds,
                &mut output,
            )
        })?;
        Ok(output)
    }

    /// Offsets the same Rect into ScrollView coordinates and reveals it if needed.
    pub fn request_child_rectangle_on_screen(
        &self,
        child: &View<'_>,
        bounds: Option<&native_rect_client::Rect>,
        immediate: bool,
    ) -> Result<bool, CallbackFailure> {
        let mut changed = false;
        check(unsafe {
            native_scroll_view_sdk_request_child_rectangle(
                self.view().as_reference(),
                child.as_reference(),
                bounds.map_or(ptr::null(), |bounds| bounds.as_reference()),
                immediate,
                &mut changed,
            )
        })?;
        Ok(changed)
    }

    /// Advances the original scroller and dispatches its frame callbacks on this Looper.
    pub fn compute_scroll(&self) -> Result<(), CallbackFailure> {
        check(unsafe { native_scroll_view_sdk_compute_scroll(self.view().as_reference()) })
    }

    /// Starts the original vertical fling on the View's owner Looper.
    pub fn fling(&self, velocity_y: i32) -> Result<(), CallbackFailure> {
        check(unsafe { native_scroll_view_sdk_fling(self.view().as_reference(), velocity_y) })
    }
}

impl TryFrom<ViewResult> for ScrollView {
    type Error = CallbackFailure;

    fn try_from(view: ViewResult) -> Result<Self, Self::Error> {
        let scroll = Self(view);
        scroll.is_fill_viewport()?;
        Ok(scroll)
    }
}

extern "C" {
    fn native_scroll_view_sdk_new(
        context: *const ConstructorContext,
        attributes: *const XmlParserSdkView,
        default_style_attribute: bool,
        style_attribute: u32,
        style_resource: u32,
        output: *mut ViewObjectResult,
    ) -> *mut c_void;
    fn native_scroll_view_sdk_is_fill_viewport(
        view: *const Reference,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_scroll_view_sdk_set_fill_viewport(view: *const Reference, fill: bool) -> *mut c_void;
    fn native_scroll_view_sdk_fling(view: *const Reference, velocity_y: i32) -> *mut c_void;
    fn native_scroll_view_sdk_page_scroll(
        view: *const Reference,
        direction: i32,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_scroll_view_sdk_full_scroll(
        view: *const Reference,
        direction: i32,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_scroll_view_sdk_arrow_scroll(
        view: *const Reference,
        direction: i32,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_scroll_view_sdk_execute_key_event(
        view: *const Reference,
        event: *const Reference,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_scroll_view_sdk_scroll_to_descendant(
        view: *const Reference,
        descendant: *const Reference,
    ) -> *mut c_void;
    fn native_scroll_view_sdk_scroll_delta_to_reveal(
        view: *const Reference,
        bounds: &[i32; 4],
        output: *mut i32,
    ) -> *mut c_void;
    fn native_scroll_view_sdk_request_child_rectangle(
        view: *const Reference,
        child: *const Reference,
        bounds: *const Reference,
        immediate: bool,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_scroll_view_sdk_compute_scroll(view: *const Reference) -> *mut c_void;
    fn native_scroll_view_sdk_is_smooth_scrolling_enabled(
        view: *const Reference,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_scroll_view_sdk_set_smooth_scrolling_enabled(
        view: *const Reference,
        value: bool,
    ) -> *mut c_void;
    fn native_scroll_view_sdk_set_edge_effect_color(
        view: *const Reference,
        value: u32,
    ) -> *mut c_void;
    fn native_scroll_view_sdk_set_top_edge_effect_color(
        view: *const Reference,
        value: u32,
    ) -> *mut c_void;
    fn native_scroll_view_sdk_set_bottom_edge_effect_color(
        view: *const Reference,
        value: u32,
    ) -> *mut c_void;
    fn native_scroll_view_sdk_top_edge_effect_color(
        view: *const Reference,
        output: *mut u32,
    ) -> *mut c_void;
    fn native_scroll_view_sdk_bottom_edge_effect_color(
        view: *const Reference,
        output: *mut u32,
    ) -> *mut c_void;
    fn native_scroll_view_sdk_max_scroll_amount(
        view: *const Reference,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_scroll_view_sdk_smooth_scroll_by(
        view: *const Reference,
        x: i32,
        y: i32,
    ) -> *mut c_void;
    fn native_scroll_view_sdk_smooth_scroll_to(
        view: *const Reference,
        x: i32,
        y: i32,
    ) -> *mut c_void;
}

fn check(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() {
        Ok(())
    } else {
        // SAFETY: a non-null provider result transfers one owned CallbackFailure.
        Err(unsafe { CallbackFailure::from_owned_handle(error) })
    }
}
