// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/src/com/android/systemui/statusbar/window/StatusBarWindowView.java
// Copyright (C) 2019 The Android Open Source Project

//! Original StatusBarWindowView: same FrameLayout and children, root Insets and
//! MotionEvent. Its four MAIN-confined fields do not retain a View, Context or
//! Application back-edge. Frame's declared-view issuer roots code/callbacks.
use native_context_sdk::WindowInsets;
use native_frame_layout_client::FrameLayout;
use native_handler_runtime::CallbackFailure;
use native_motion_event_client::BorrowedMotionEvent;
use native_system_resources_client::XmlParserSdkView;
use native_view_client::object_abi::WindowInsetsValue;
use native_view_client::{ConstructorContext, View, ViewCallback, ViewCallbacks, ViewClass, ViewOverrides, ViewResult};
use std::cell::Cell;

const NAME: &str = "com.android.systemui.statusbar.window.StatusBarWindowView";

static CLASS: ViewClass<StatusBarWindowView> = ViewClass::new();

pub struct StatusBarWindowView {
    left: Cell<i32>, right: Cell<i32>, top: Cell<i32>, touch_down_y: Cell<f32>,
}
impl StatusBarWindowView {
    /// Original two-argument superclass call and explicit field initializers.
    pub fn construct(context: &ConstructorContext, attributes: Option<&XmlParserSdkView>)
        -> Result<ViewResult, CallbackFailure> {
        let declaration = CLASS.declare::<StatusWindowCallbacks>(Self { left: Cell::new(0),
            right: Cell::new(0), top: Cell::new(0), touch_down_y: Cell::new(0.0) }, NAME);
        let view = FrameLayout::new_subclass(context, attributes, &NAME.encode_utf16().collect::<Vec<_>>(), declaration)?;
        let declared = CLASS.borrow(&view)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let fields = declared.fields();
        fields.left.set(0); fields.right.set(0); fields.top.set(0); fields.touch_down_y.set(0.0);
        Ok(view)
    }

    fn apply_margins(&self, original: &View) -> Result<(), CallbackFailure> {
        let count = original.child_count()?;
        for index in 0..count {
            let child = original.child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let Some(params) = child.view().layout_params()? else { continue; };
            if let Some(mut margins) = FrameLayout::layout_params_margins_if_frame(&params)? {
                if margins[2] != self.right.get() || margins[0] != self.left.get() || margins[1] != self.top.get() {
                    margins[2] = self.right.get(); margins[0] = self.left.get(); margins[1] = self.top.get();
                    params.set_margin_fields(margins)?;
                    child.view().request_layout()?;
                }
            }
        }
        Ok(())
    }
}

struct StatusWindowCallbacks;

impl ViewOverrides<StatusBarWindowView> for StatusWindowCallbacks {
    const CALLBACKS: ViewCallbacks<StatusBarWindowView> = ViewCallbacks {
        on_apply_window_insets: Some(apply_insets),
        dispatch_touch_event: Some(dispatch_touch),
        ..ViewCallbacks::INHERITED
    };
}

fn apply_insets(entry: ViewCallback<'_, StatusBarWindowView>, insets: Option<&WindowInsetsValue>)
    -> Result<Option<WindowInsetsValue>, CallbackFailure> {
    let fields = entry.fields();
    let view = entry.view();
    let insets = WindowInsets::borrowed(insets.ok_or_else(native_throwable_sdk::null_pointer_failure)?);
    let values = insets.insets_ignoring_visibility(1 | 2 | 4)
        .map_err(native_context_sdk::Error::into_callback_failure)?.values();
    fields.left.set(values[0]);
    fields.right.set(values[2]);
    fields.top.set(0);
    let root = WindowInsets::from_root_view(view)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if let Some(cutout) = root.display_cutout().map_err(native_context_sdk::Error::into_callback_failure)? {
        fields.top.set(cutout.waterfall_insets()[1]);
    }
    fields.apply_margins(view)?;
    Ok(Some(insets.clone().into_value()))
}

fn dispatch_touch(entry: ViewCallback<'_, StatusBarWindowView>, motion: BorrowedMotionEvent<'_>)
    -> Result<bool, CallbackFailure> {
    let fields = entry.fields();
    let view = entry.view();
    if motion.action()? == 0 && motion.raw_y()? > view.geometry()?[1] as f32 {
        fields.touch_down_y.set(motion.raw_y()?);
        motion.set_location(motion.raw_x()?, fields.top.get() as f32)?;
    } else if motion.action()? == 2 && fields.touch_down_y.get() != 0.0 {
        motion.set_location(motion.raw_x()?, fields.top.get() as f32 + motion.raw_y()? - fields.touch_down_y.get())?;
    } else if motion.action()? == 1 {
        fields.touch_down_y.set(0.0);
    }
    view.super_dispatch_touch_event(motion)
}
