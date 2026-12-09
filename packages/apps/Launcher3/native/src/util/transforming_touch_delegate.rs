// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TransformingTouchDelegate cold constructor and coordinate fields.
//! Its true TouchDelegate superclass/configuration work stays in Frame.
use native_handler_runtime::CallbackFailure;
use native_view_client::{ViewMember, ViewResult};
use std::cell::RefCell;

pub struct TransformingTouchDelegateClassFields {
    temp_rect: once_cell::sync::OnceCell<native_rect_client::Rect>,
}
impl TransformingTouchDelegateClassFields {
    pub fn new() -> Self {
        Self {
            temp_rect: once_cell::sync::OnceCell::new(),
        }
    }
    fn temp_rect(&self) -> Result<native_rect_client::Rect, CallbackFailure> {
        self.temp_rect
            .get_or_try_init(native_rect_client::Rect::new)
            .cloned()
    }
}
pub struct TransformingTouchDelegate {
    _inherited: native_touch_delegate_client::TouchDelegate,
    delegate_view: ViewMember,
    coordinates: RefCell<Coordinates>,
}
struct Coordinates {
    bounds: native_geometry_client::RectF,
    touch_check_bounds: native_geometry_client::RectF,
    touch_extension: f32,
    was_touch_outside_bounds: bool,
    delegate_targeted: bool,
}
impl TransformingTouchDelegate {
    pub fn new(
        delegate_view: Option<&ViewResult>,
    ) -> Result<Self, CallbackFailure> {
        let rect = crate::image::class_fields()?
            .transforming_touch_delegate_fields
            .temp_rect()?;
        let inherited = native_touch_delegate_client::TouchDelegate::new(
            &rect,
            delegate_view.map(ViewResult::view),
        )?;
        let delegate_view = delegate_view.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let member = delegate_view.member().clone();
        Ok(Self {
            _inherited: inherited,
            delegate_view: member,
            coordinates: RefCell::new(Coordinates {
                bounds: native_geometry_client::RectF::new()?,
                touch_check_bounds: native_geometry_client::RectF::new()?,
                touch_extension: 0.0,
                was_touch_outside_bounds: false,
                delegate_targeted: false,
            }),
        })
    }
}
