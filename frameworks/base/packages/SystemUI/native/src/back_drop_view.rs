// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/src/com/android/systemui/statusbar/BackDropView.java
// Copyright (C) 2014 The Android Open Source Project

//! Original BackDropView used by the Shade wallpaper and media-artwork path.
use native_frame_layout_client::FrameLayout;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlParserSdkView;
use native_throwable_sdk::class_cast_message;
use native_view_client::{ConstructorContext, View, ViewCallback, ViewCallbacks, ViewClass, ViewOverrides, ViewResult};
use std::{cell::RefCell, rc::{Rc, Weak}};

pub(crate) const NAME: &str = "com.android.systemui.statusbar.BackDropView";
pub(crate) type VisibilityChanged = dyn Fn() -> Result<(), CallbackFailure>;

static CLASS: ViewClass<Fields> = ViewClass::new();

struct Fields {
    changed: RefCell<Option<Weak<VisibilityChanged>>>,
}

pub(crate) fn construct(context: &ConstructorContext, attrs: &XmlParserSdkView)
    -> Result<ViewResult, CallbackFailure> {
    let fields = Fields { changed: RefCell::new(None) };
    let declaration = CLASS.declare::<BackDropCallbacks>(fields, NAME).with_overlapping_rendering(false);
    FrameLayout::new_subclass(context, Some(attrs), &NAME.encode_utf16().collect::<Vec<_>>(), declaration)
}

pub(crate) fn set_visibility_changed(view: &ViewResult, callback: Option<&Rc<VisibilityChanged>>)
    -> Result<(), CallbackFailure> {
    let original = CLASS.borrow(view)?.ok_or_else(|| class_cast_message(None))?;
    let retired = original.fields().changed.replace(callback.map(Rc::downgrade));
    drop(retired);
    Ok(())
}

struct BackDropCallbacks;

impl ViewOverrides<Fields> for BackDropCallbacks {
    const CALLBACKS: ViewCallbacks<Fields> = ViewCallbacks {
        on_visibility_changed: Some(on_visibility_changed),
        ..ViewCallbacks::INHERITED
    };
}

fn on_visibility_changed(entry: ViewCallback<'_, Fields>, changed: &View<'_>, _visibility: i32)
    -> Result<(), CallbackFailure> {
    if changed.as_reference().as_ptr() != entry.view().as_reference().as_ptr() {
        return Ok(());
    }
    let callback = entry.fields().changed.borrow().as_ref().and_then(Weak::upgrade);
    match callback {
        Some(callback) => callback(),
        None => Ok(()),
    }
}
