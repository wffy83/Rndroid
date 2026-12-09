// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/AbsListView.java
//   Copyright (C) 2006 The Android Open Source Project

//! Row metadata owned by the original AbsListView.LayoutParams object.

use super::Result;
use crate::native_view::{
    LayoutParams, LayoutParamsObject, MarginLayoutParams, ViewContext, ViewLayoutParamsReference,
};
use native_system_resources_client::XmlResourceParser;
use std::sync::{atomic::Ordering, Mutex, MutexGuard, PoisonError};

pub(super) const MATCH_PARENT: i32 = -1;
pub(super) const WRAP_CONTENT: i32 = -2;

/// Same mutable inherited LayoutParams object, plus metadata from this row's
/// most recent bind/scrap. No adapter, parent, or View is retained here.
pub struct ListLayoutParams {
    base: LayoutParams,
    fields: Mutex<RowFields>,
}

#[derive(Clone, Copy)]
pub(super) struct RowFields {
    pub(super) view_type: i32,
    pub(super) recycled_header_footer: bool,
    pub(super) force_add: bool,
    pub(super) scrapped_from_position: i32,
    pub(super) item_id: i64,
    pub(super) is_enabled: bool,
}

impl ListLayoutParams {
    pub(super) fn new(width: i32, height: i32) -> Self {
        Self::with_view_type(width, height, 0)
    }

    pub(super) fn with_view_type(width: i32, height: i32, view_type: i32) -> Self {
        Self::with_base(LayoutParams::new(width, height), view_type)
    }

    pub(super) fn copy_of(source: &ViewLayoutParamsReference) -> Self {
        let base = match source {
            ViewLayoutParamsReference::Group(params) => LayoutParams::copy_of(params.base()),
            ViewLayoutParamsReference::Window(params) => {
                let fields = params.attributes();
                LayoutParams::new(
                    fields.width.load(Ordering::Relaxed),
                    fields.height.load(Ordering::Relaxed),
                )
            }
        };
        Self::with_base(base, 0)
    }

    /// The row's real XML Context and cursor stay live on their owner.
    pub(super) unsafe fn new_xml(
        context: &dyn ViewContext,
        parser: &mut XmlResourceParser,
    ) -> Result<Self> {
        Ok(Self::with_base(
            unsafe { LayoutParams::read_xml(context, parser)? },
            0,
        ))
    }

    fn with_base(base: LayoutParams, view_type: i32) -> Self {
        Self {
            base,
            fields: Mutex::new(RowFields {
                view_type,
                recycled_header_footer: false,
                force_add: false,
                scrapped_from_position: 0,
                item_id: -1,
                is_enabled: false,
            }),
        }
    }

    pub(super) fn fields(&self) -> MutexGuard<'_, RowFields> {
        self.fields.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn checked(params: &ViewLayoutParamsReference) -> Result<&Self> {
        let class_name = match params {
            ViewLayoutParamsReference::Group(params) => {
                if let Some(list) = params.list_layout() {
                    return Ok(list);
                }
                params.class_name()
            }
            ViewLayoutParamsReference::Window(_) => "android.view.WindowManager$LayoutParams",
        };
        let message: Vec<u16> =
            format!("{class_name} cannot be cast to android.widget.AbsListView$LayoutParams")
                .encode_utf16()
                .collect();
        Err(native_throwable_sdk::class_cast_message(Some(&message)))
    }
}

impl LayoutParamsObject for ListLayoutParams {
    fn class_name(&self) -> &'static str {
        "android.widget.AbsListView$LayoutParams"
    }
    fn base(&self) -> &LayoutParams {
        &self.base
    }
    fn is_frame_layout(&self) -> bool {
        false
    }
    fn is_linear_layout(&self) -> bool {
        false
    }
    fn margin_fields(&self) -> Option<&MarginLayoutParams> {
        None
    }
    fn frame_gravity(&self) -> Option<i32> {
        None
    }
    fn linear_values(&self) -> Option<(f32, i32)> {
        None
    }
    fn resolve_layout_direction(&self, direction: i32) {
        self.base.resolve_layout_direction(direction);
    }
    fn list_layout(&self) -> Option<&ListLayoutParams> {
        Some(self)
    }
}
