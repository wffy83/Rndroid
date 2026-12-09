// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/inputmethods/LatinIME/java/src/com/android/inputmethod/latin/InputView.java
// Copyright (C) 2011 The Android Open Source Project

//! The original InputView FrameLayout and keyboard top-padding touch forwarding.
use super::resource_ids as r;
use native_frame_layout_client::FrameLayout;
use native_handler_runtime::CallbackFailure;
use native_motion_event_client::BorrowedMotionEvent;
use native_system_resources_client::XmlParserSdkView;
use native_throwable_sdk::{class_cast_message, null_pointer_failure};
use native_view_client::{
    ConstructorContext, View, ViewCallback, ViewCallbacks, ViewClass, ViewMember,
    ViewOverrides, ViewResult,
};
use std::{cell::{Cell, RefCell}, rc::Rc};

pub(super) const NAME: &str = "com.android.inputmethod.latin.InputView";

struct KeyboardTopPaddingForwarder {
    keyboard: ViewMember,
    suggestion_strip: ViewMember,
    sending_rect: Cell<[i32; 4]>,
    receiving_rect: Cell<[i32; 4]>,
}

struct InputView {
    input_rect: Cell<[i32; 4]>,
    top_padding: Cell<i32>,
    forwarding: Cell<bool>,
    keyboard_forwarder: RefCell<Option<Rc<KeyboardTopPaddingForwarder>>>,
}

static CLASS: ViewClass<InputView> = ViewClass::new();

pub(super) fn construct(
    context: &ConstructorContext,
    attrs: &XmlParserSdkView,
    name: &[u16],
) -> Result<ViewResult, CallbackFailure> {
    let fields = InputView {
        input_rect: Cell::new([0; 4]),
        top_padding: Cell::new(0),
        forwarding: Cell::new(false),
        keyboard_forwarder: RefCell::new(None),
    };
    let declaration = CLASS.declare::<InputViewCallbacks>(fields, NAME);
    FrameLayout::new_subclass(context, Some(attrs), name, declaration)
}

pub(super) fn set_keyboard_top_padding(view: &ViewResult, padding: i32)
    -> Result<(), CallbackFailure> {
    let view = CLASS.borrow(view)?.ok_or_else(|| class_cast_message(None))?;
    view.fields().top_padding.set(padding);
    Ok(())
}

impl InputView {
    fn global_event_position(&self, view: &View, event: BorrowedMotionEvent<'_>)
        -> Result<[i32; 2], CallbackFailure> {
        let [left, top, ..] = global_rect(view, &self.input_rect)?;
        let index = event.action_index()?;
        Ok([(event.x(index)? as i32).wrapping_add(left), (event.y(index)? as i32).wrapping_add(top)])
    }

    fn intercept_touch(&self, view: &View, event: BorrowedMotionEvent<'_>)
        -> Result<bool, CallbackFailure> {
        let [x, y] = self.global_event_position(view, event)?;
        let forwarder = self.keyboard_forwarder.borrow().clone().ok_or_else(null_pointer_failure)?;
        let keyboard = forwarder.keyboard.rooted()?;
        let suggestion_strip = forwarder.suggestion_strip.rooted()?;
        let intercept = if keyboard.view().visibility()? == 0 && suggestion_strip.view().visibility()? == 0 {
            let [left, top, right, bottom] = global_rect(keyboard.view(), &forwarder.sending_rect)?;
            if event.action_masked()? == 0 && (left..right).contains(&x) && (top..bottom).contains(&y) {
                let parent = keyboard.view().parent()?.ok_or_else(null_pointer_failure)?;
                let parent = parent.as_view()?.ok_or_else(|| class_cast_message(None))?;
                parent.view().visibility()? == 0 && y < top.wrapping_add(self.top_padding.get())
            } else {
                false
            }
        } else {
            false
        };
        self.forwarding.set(intercept);
        Ok(intercept)
    }

    fn on_touch(&self, view: &View, event: BorrowedMotionEvent<'_>) -> Result<bool, CallbackFailure> {
        if !self.forwarding.get() {
            return view.super_on_touch_event(event);
        }
        let [x, y] = self.global_event_position(view, event)?;
        let forwarder = self.keyboard_forwarder.borrow().clone().ok_or_else(null_pointer_failure)?;
        let strip = forwarder.suggestion_strip.rooted()?;
        let [left, top, _, bottom] = global_rect(strip.view(), &forwarder.receiving_rect)?;
        let mut local_y = y.wrapping_sub(top);
        if y < forwarder.sending_rect.get()[1].wrapping_add(self.top_padding.get()) {
            local_y = local_y.min(bottom.wrapping_sub(top).wrapping_sub(1));
        }
        event.set_location(x.wrapping_sub(left) as f32, local_y as f32)?;
        strip.view().dispatch_touch_event(event)?;
        Ok(true)
    }
}

fn global_rect(view: &View, slot: &Cell<[i32; 4]>) -> Result<[i32; 4], CallbackFailure> {
    let mut rect = slot.get();
    let result = view.global_visible_rect(&mut rect);
    slot.set(rect);
    result.map(|_| rect)
}

struct InputViewCallbacks;

impl ViewOverrides<InputView> for InputViewCallbacks {
    const CALLBACKS: ViewCallbacks<InputView> = ViewCallbacks {
        on_finish_inflate: Some(finish_inflate),
        intercept_touch_event: Some(|callback, event| {
            callback.fields().intercept_touch(callback.view(), event)
        }),
        on_touch_event: Some(|callback, event| {
            callback.fields().on_touch(callback.view(), event)
        }),
        ..ViewCallbacks::INHERITED
    };
}

fn finish_inflate(callback: ViewCallback<'_, InputView>) -> Result<(), CallbackFailure> {
    let view = callback.view();
    let keyboard = view.find_view_by_id(r::KEYBOARD_VIEW as i32)?
        .ok_or_else(null_pointer_failure)?;
    let suggestion_strip = view.find_view_by_id(r::SUGGESTION_STRIP_VIEW as i32)?
        .ok_or_else(null_pointer_failure)?;
    callback.fields().keyboard_forwarder.replace(Some(Rc::new(KeyboardTopPaddingForwarder {
        keyboard: keyboard.into_member(),
        suggestion_strip: suggestion_strip.into_member(),
        sending_rect: Cell::new([0; 4]),
        receiving_rect: Cell::new([0; 4]),
    })));
    Ok(())
}
