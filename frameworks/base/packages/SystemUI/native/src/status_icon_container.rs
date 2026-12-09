// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The collapsed status area's original LinearLayout subclass. Measurement,
//! placement, and drawing state operate on the same attached icon Views.
use crate::{
    status_bar_content_insets_provider::ids::STATUS_BAR_SYSTEM_ICON_SPACING,
    status_bar_icon_view::{StatusBarIconView, VisibleState},
    status_bar_window_controller::ids::STATUS_BAR_ICON_SIZE,
};
use native_handler_runtime::CallbackFailure;
use native_linear_layout_client::LinearLayout;
use native_system_resources_client::{ResourceReadError, XmlParserSdkView};
use native_throwable_sdk::null_pointer_failure;
use native_view_client::{
    ConstructorContext, OwnedView, View, ViewCallbacks, ViewClass, ViewOverrides, ViewResult,
};
use std::cell::Cell;

pub(super) const NAME: &str = "com.android.systemui.statusbar.phone.StatusIconContainer";
static CLASS: ViewClass<StatusIconContainer> = ViewClass::new();
const MAX_ICONS: usize = 7;
const SIZE_MASK: i32 = 0x3fff_ffff;
const EXACTLY: i32 = 0x4000_0000;
const AT_MOST: i32 = i32::MIN;

pub(super) struct StatusIconContainer {
    icon_spacing: Cell<i32>,
    // The status area has one overflow dot, so its reserved width is one icon frame.
    underflow_width: Cell<i32>,
    needs_underflow: Cell<bool>,
}

struct Placement {
    child: OwnedView<StatusBarIconView>,
    width: i32,
    state: VisibleState,
    x: f32,
}

impl StatusIconContainer {
    pub(super) fn admit(view: ViewResult) -> Result<OwnedView<Self>, CallbackFailure> {
        CLASS.own(view)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))
    }

    /// Constructs the status icon area's original LinearLayout subclass.
    pub(super) fn construct(context: &ConstructorContext, attributes: Option<&XmlParserSdkView>)
        -> Result<ViewResult, CallbackFailure> {
        let fields = Self {
            icon_spacing: Cell::new(0),
            underflow_width: Cell::new(0),
            needs_underflow: Cell::new(false),
        };
        let declaration = CLASS.declare::<StatusIconCallbacks>(fields, NAME).with_overlapping_rendering(false);
        let view = Self::admit(LinearLayout::new_subclass(
            context, attributes, &NAME.encode_utf16().collect::<Vec<_>>(), declaration)?)?;
        let fields = view.fields();
        let resources = view.view().resources()?.ok_or_else(null_pointer_failure)?;
        fields.icon_spacing.set(resources.dimension(STATUS_BAR_SYSTEM_ICON_SPACING)
            .map_err(ResourceReadError::into_callback_failure)?);
        fields.underflow_width.set(resources.dimension(STATUS_BAR_ICON_SIZE)
            .map_err(ResourceReadError::into_callback_failure)?);
        view.view().set_will_not_draw(true)?;
        Ok(view.into_result())
    }

    fn measure(&self, parent: &View, width_spec: i32, height_spec: i32)
        -> Result<(), CallbackFailure> {
        let mut visible = Vec::new();
        for index in 0..parent.child_count()? {
            let child = parent.child_at(index)?.ok_or_else(null_pointer_failure)?;
            let child = StatusBarIconView::admit(child)?;
            if child.fields().participates_in_layout()? {
                visible.push(child);
            }
        }

        let count = visible.len();
        let limit = icon_limit(count);
        let width = width_spec & SIZE_MASK;
        let [left, _, right, _] = parent.padding()?;
        let mut total = left.wrapping_add(right);
        for (index, child) in visible.iter().rev().enumerate() {
            let child = child.view();
            parent.measure_child(child, width, height_spec)?;
            if index < limit {
                total = total.wrapping_add(padded_width(child, child.measured_size()?[0])?);
                if index + 1 < count {
                    total = total.wrapping_add(self.icon_spacing.get());
                }
            } else if index == limit {
                total = total.wrapping_add(self.underflow_width.get());
            }
        }

        let mode = width_spec & !SIZE_MASK;
        let constrained = (mode == EXACTLY || mode == AT_MOST) && total > width;
        self.needs_underflow.set(count > MAX_ICONS || constrained);
        let measured_width = if mode == EXACTLY || constrained { width } else { total };
        parent.set_measured_dimension(measured_width, height_spec & SIZE_MASK)
    }

    fn layout(&self, parent: &View, width: i32, height: i32) -> Result<(), CallbackFailure> {
        let count = parent.child_count()?;
        let mut positions = Vec::with_capacity(count as usize);
        for index in 0..count {
            let child = parent.child_at(index)?.ok_or_else(null_pointer_failure)?;
            let [w, h] = child.view().measured_size()?;
            let top = (height as f32 / 2.0 - h as f32 / 2.0) as i32;
            child.view().layout([0, top, w, top.wrapping_add(h)])?;
            let x = child.view().translation_x()?;
            positions.push((child, w, x));
        }

        let rtl = parent.layout_direction()? == 1;
        let [left, _, right, _] = parent.padding()?;
        let (start, end) = if rtl { (right, left) } else { (left, right) };
        let mut x = width as f32 - end as f32;
        let mut placements = Vec::with_capacity(positions.len());
        let mut visible = 0;
        for (child, measured_width, previous_x) in positions.into_iter().rev() {
            let child = StatusBarIconView::admit(child)?;
            let (state, position) = if child.fields().participates_in_layout()? {
                x -= padded_width(child.view(), measured_width)? as f32;
                let position = x;
                visible += 1;
                x -= self.icon_spacing.get() as f32;
                (VisibleState::Icon, position)
            } else {
                (VisibleState::Hidden, previous_x)
            };
            placements.push(Placement { child, width: measured_width, state, x: position });
        }

        let limit = icon_limit(visible);
        let underflow_width = self.underflow_width.get();
        let mut underflow_start = 0;
        let mut has_dot = false;
        for (index, placement) in placements.iter_mut()
            .filter(|placement| placement.state == VisibleState::Icon).enumerate() {
            if has_dot {
                placement.state = VisibleState::Hidden;
            } else if index >= limit
                || (self.needs_underflow.get() && placement.x < start.wrapping_add(underflow_width) as f32) {
                placement.x = underflow_start as f32;
                placement.state = VisibleState::Dot;
                has_dot = true;
            } else {
                underflow_start = (start as f32).max(
                    placement.x - underflow_width as f32 - self.icon_spacing.get() as f32,
                ) as i32;
            }
        }

        for placement in placements.into_iter().rev() {
            let child = placement.child.view();
            let x = if rtl { width as f32 - placement.x - placement.width as f32 } else { placement.x };
            StatusBarIconView::set_visible_state(&placement.child, placement.state)?;
            child.set_translation_x(x)?;
            child.set_alpha(1.0)?;
        }
        Ok(())
    }
}

fn icon_limit(count: usize) -> usize {
    if count <= MAX_ICONS { MAX_ICONS } else { MAX_ICONS - 1 }
}

fn padded_width(child: &View, width: i32) -> Result<i32, CallbackFailure> {
    let [left, _, right, _] = child.padding()?;
    Ok(width.wrapping_add(left).wrapping_add(right))
}

struct StatusIconCallbacks;

impl ViewOverrides<StatusIconContainer> for StatusIconCallbacks {
    const CALLBACKS: ViewCallbacks<StatusIconContainer> = ViewCallbacks {
        on_measure: Some(|entry, width, height| entry.fields().measure(entry.view(), width, height)),
        on_layout: Some(|entry, _, left, top, right, bottom| {
            entry.fields().layout(entry.view(), right.wrapping_sub(left), bottom.wrapping_sub(top))
        }),
        ..ViewCallbacks::INHERITED
    };
}
