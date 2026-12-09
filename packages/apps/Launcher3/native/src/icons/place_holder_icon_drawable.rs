// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original placeholder constructor and its FastBitmapDrawable drawInternal.
use super::{bitmap_info::BitmapInfo, fast_bitmap_drawable::{FastBitmapDrawable, composite_colors}};

use native_handler_runtime::CallbackFailure;
use native_view_client::ConstructorContext;
use std::sync::Arc;

/// Original UI constructor, preserving its superclass before resource reads.
pub fn new(info: &BitmapInfo, context: &ConstructorContext)
    -> Result<Arc<FastBitmapDrawable>, CallbackFailure> {
    let drawable = FastBitmapDrawable::new_placeholder_base(info)?;
    let resources = context.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let path = crate::graphics::graphics_utils::shape_path(&resources, 100)?;
    drawable.initialize_placeholder_path(path);
    let theme = context.theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let color = crate::graphics::graphics_utils::attr_color(&theme, crate::r::LOADINGICONCOLOR)?;
    drawable.initialize_placeholder_color(composite_colors(color, info.color));
    Ok(drawable)
}
