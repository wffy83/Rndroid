// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BaseIconFactory.NoopDrawable: real ColorDrawable superclass,
//! with only its two intrinsic-size overrides.
use native_drawable_client::{Drawable, DrawableCallbacks, DrawableClass, DrawableOverrides};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

static CLASS: DrawableClass<()> =
    DrawableClass::new("com.android.launcher3.icons.BaseIconFactory$NoopDrawable");

struct Overrides;
impl DrawableOverrides<()> for Overrides {
    const CALLBACKS: DrawableCallbacks<()> = DrawableCallbacks {
        intrinsic_width: Some(|_, _| Ok(1)),
        intrinsic_height: Some(|_, _| Ok(1)),
        ..DrawableCallbacks::INHERITED
    };
}

pub fn new() -> Result<Drawable, CallbackFailure> {
    Drawable::new_color_subclass(CLASS.shared::<Overrides>(Arc::new(())))
}
