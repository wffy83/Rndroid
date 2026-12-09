// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/ActionMenuView.java
//   Copyright (C) 2010 The Android Open Source Project

//! ActionMenuView's cell measurement and layout over the original ViewGroup.
use super::{ActionMenuView, Result};
use crate::native_view::{
    LayoutParamsObject, MeasureSpec, View, ViewGroup, ViewLayoutParamsReference,
    ViewReference,
};

pub(super) fn params(child: &View) -> Result<ViewLayoutParamsReference> {
    child
        .layout_params()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)
}

pub(super) fn action_params(
    params: &ViewLayoutParamsReference,
) -> Result<&super::ActionMenuLayoutParams> {
    match params {
        ViewLayoutParamsReference::Group(params) => params.action_menu_layout(),
        _ => None,
    }
    .ok_or_else(|| native_throwable_sdk::class_cast_message(None))
}

// Java's 1 << index is an int before promotion to the long mask.
fn child_bit(index: usize) -> i64 {
    i64::from(1i32.wrapping_shl(index as u32))
}

pub(super) fn cell_count(width: i32, cell_size: i32) -> Result<i32> {
    if cell_size == 0 {
        return Err(native_throwable_sdk::arithmetic_message(Some(
            crate::native_view::declaration_name!("/ by zero"),
        )));
    }
    Ok(width.wrapping_div(cell_size))
}

pub(super) unsafe fn measure_child_for_cells(
    child: &ViewReference,
    cell_size: i32,
    cells_remaining: i32,
    parent_height_spec: i32,
    parent_height_padding: i32,
) -> Result<i32> {
    let params = params(child.view())?;
    let params = action_params(&params)?;
    let child_height_spec = MeasureSpec::make(
        MeasureSpec::size(parent_height_spec).wrapping_sub(parent_height_padding),
        MeasureSpec::mode(parent_height_spec),
    );
    let has_text = child
        .allocation()?
        .action_menu_item_view()
        .map_or(Ok(false), |item| item.has_text())?;
    let mut used = 0;
    if cells_remaining > 0 && (!has_text || cells_remaining >= 2) {
        let width_spec = MeasureSpec::make(
            cell_size.wrapping_mul(cells_remaining),
            MeasureSpec::AT_MOST,
        );
        unsafe { child.measure(width_spec, child_height_spec)? };
        let width = child.view().measured_width();
        used = cell_count(width, cell_size)?.wrapping_add(i32::from(width.wrapping_rem(cell_size) != 0));
        if has_text {
            used = used.max(2);
        }
    }
    {
        let mut fields = params.cells();
        fields.expandable = !params.overflow && has_text;
        fields.used = used;
    }
    unsafe {
        child.measure(
            MeasureSpec::make(used.wrapping_mul(cell_size), MeasureSpec::EXACTLY),
            child_height_spec,
        )?;
    }
    Ok(used)
}

impl ActionMenuView {
    pub(super) unsafe fn measure_exact(&self, width: i32, height: i32, count: usize) -> Result<()> {
        let view = self.view();
        let [left, top, right, bottom] = view.padding();
        let vertical_padding = top.wrapping_add(bottom);
        let width_size = MeasureSpec::size(width)
            .wrapping_sub(left)
            .wrapping_sub(right);
        let height_spec = ViewGroup::child_measure_spec(height, vertical_padding, -2);
        let cells = cell_count(width_size, self.min_cell)?;
        if cells == 0 {
            view.set_measured_dimension(self, width_size, 0)?;
            return Ok(());
        }
        let cell_size = self.min_cell.wrapping_add(width_size.wrapping_rem(self.min_cell).wrapping_div(cells));
        let mut remaining = cells;
        let mut max_height = 0;
        let mut max_cells = 0;
        let mut expandable_count = 0;
        let mut visible_count = 0;
        let mut overflow = false;
        let mut smallest = 0;
        for index in 0..count {
            let child = self.child(index)?;
            if child.view().visibility() == 8 {
                continue;
            }
            visible_count += 1;
            let allocation = child.allocation()?;
            let item = allocation.action_menu_item_view();
            if let Some(item) = item {
                unsafe { item.set_item_padding([self.item_padding, 0, self.item_padding, 0])? };
            }
            let params = params(child.view())?;
            let params = action_params(&params)?;
            params.reset_margins();
            *params.cells() = super::Cells {
                prevent_edge_offset: item.map_or(Ok(false), |item| item.has_text())?,
                ..super::Cells::default()
            };
            let available = if params.overflow { 1 } else { remaining };
            let used = unsafe {
                measure_child_for_cells(
                    &child,
                    cell_size,
                    available,
                    height_spec,
                    vertical_padding,
                )?
            };
            max_cells = max_cells.max(used);
            expandable_count += i32::from(params.cells().expandable);
            overflow |= params.overflow;
            remaining = remaining.wrapping_sub(used);
            max_height = max_height.max(child.view().measured_height());
            if used == 1 {
                smallest |= child_bit(index);
            }
        }

        let center_item = overflow && visible_count == 2;
        let mut needs_expansion = false;
        while expandable_count > 0 && remaining > 0 {
            let mut min_cells = i32::MAX;
            let mut min_mask = 0;
            let mut min_count = 0;
            for index in 0..count {
                let child = self.child(index)?;
                let params = params(child.view())?;
                let cells = *action_params(&params)?.cells();
                if !cells.expandable {
                    continue;
                }
                if cells.used < min_cells {
                    min_cells = cells.used;
                    min_mask = child_bit(index);
                    min_count = 1;
                } else if cells.used == min_cells {
                    min_mask |= child_bit(index);
                    min_count += 1;
                }
            }
            smallest |= min_mask;
            if min_count == 0 || min_count > remaining {
                break;
            }
            min_cells = min_cells.wrapping_add(1);
            for index in 0..count {
                let child = self.child(index)?;
                let params = params(child.view())?;
                let params = action_params(&params)?;
                let cells = *params.cells();
                if min_mask & child_bit(index) == 0 {
                    if cells.used == min_cells {
                        smallest |= child_bit(index);
                    }
                    continue;
                }
                if center_item && cells.prevent_edge_offset && remaining == 1 {
                    let left = self.item_padding.wrapping_add(cell_size);
                    unsafe { child.view().set_padding([left, 0, self.item_padding, 0])? };
                }
                let mut cells = params.cells();
                cells.used = cells.used.wrapping_add(1);
                cells.expanded = true;
                remaining -= 1;
            }
            needs_expansion = true;
        }

        let single_item = !overflow && visible_count == 1;
        if remaining > 0
            && smallest != 0
            && (remaining < visible_count - 1 || single_item || max_cells > 1)
        {
            let mut expand_count = smallest.count_ones() as f32;
            if !single_item {
                for index in [0, count - 1] {
                    if smallest & child_bit(index) != 0 {
                        let child = self.child(index)?;
                        if !action_params(&params(child.view())?)?
                            .cells()
                            .prevent_edge_offset
                        {
                            expand_count -= 0.5;
                        }
                    }
                }
            }
            let extra = if expand_count > 0.0 {
                (remaining.wrapping_mul(cell_size) as f32 / expand_count) as i32
            } else {
                0
            };
            for index in (0..count).filter(|&index| smallest & child_bit(index) != 0) {
                let child = self.child(index)?;
                let params = params(child.view())?;
                let params = action_params(&params)?;
                let margins = params.linear.margin_fields().expect("LinearLayout margins");
                let [mut left, top, mut right, bottom] = margins.margins();
                let is_item = child.allocation()?.action_menu_item_view().is_some();
                let mut cells = params.cells();
                if is_item {
                    cells.extra = extra;
                    cells.expanded = true;
                    if index == 0 && !cells.prevent_edge_offset {
                        left = extra.wrapping_neg() / 2;
                    }
                    needs_expansion = true;
                } else if params.overflow {
                    cells.extra = extra;
                    cells.expanded = true;
                    right = extra.wrapping_neg() / 2;
                    needs_expansion = true;
                } else {
                    if index != 0 {
                        left = extra / 2;
                    }
                    if index != count - 1 {
                        right = extra / 2;
                    }
                }
                drop(cells);
                margins.set_absolute_margin_fields([left, top, right, bottom]);
            }
        }
        if needs_expansion {
            for index in 0..count {
                let child = self.child(index)?;
                let cells = *action_params(&params(child.view())?)?.cells();
                if cells.expanded {
                    let width = cells.used.wrapping_mul(cell_size).wrapping_add(cells.extra);
                    unsafe {
                        child
                            .measure(MeasureSpec::make(width, MeasureSpec::EXACTLY), height_spec)?
                    };
                }
            }
        }
        let height_size = if MeasureSpec::mode(height) == MeasureSpec::EXACTLY {
            MeasureSpec::size(height)
        } else {
            max_height
        };
        view.set_measured_dimension(self, width_size, height_size)?;
        Ok(())
    }

    pub(crate) fn divider_before(group: &ViewGroup, index: usize) -> Result<bool> {
        if index == 0 {
            return Ok(false);
        }
        group.with_child_at(index - 1, |previous| {
            group.with_child_at(index, |next| {
                let after_previous = previous
                    .filter(|_| index < group.child_count())
                    .and_then(|child| child.action_menu_item_view())
                    .map_or(Ok(false), |item| item.has_text())?;
                let before_next = next
                    .and_then(|child| child.action_menu_item_view())
                    .map_or(Ok(false), |item| item.needs_divider_before())?;
                Ok(after_previous || before_next)
            })
        })
    }

    pub(super) unsafe fn layout_exact(&self, [left, top, right, bottom]: [i32; 4]) -> Result<()> {
        let group = self.group();
        let count = group.child_count();
        let middle = bottom.wrapping_sub(top) / 2;
        let divider_width = self.linear.divider_width();
        let width = right.wrapping_sub(left);
        let [padding_left, _, padding_right, _] = self.view().padding();
        let mut remaining = width.wrapping_sub(padding_left).wrapping_sub(padding_right);
        let mut has_overflow = false;
        let mut action_count = 0;
        let rtl = self.view().layout_direction()? == 1;
        for index in 0..count {
            let child = self.child(index)?;
            if child.view().visibility() == 8 {
                continue;
            }
            let params = params(child.view())?;
            let params = action_params(&params)?;
            let mut child_width = child.view().measured_width();
            if params.overflow {
                if Self::divider_before(&group, index)? {
                    child_width = child_width.wrapping_add(divider_width);
                }
                let [left_margin, _, right_margin, _] = params.margins();
                let [padding_left, _, padding_right, _] = self.view().padding();
                let left = if rtl {
                    padding_left.wrapping_add(left_margin)
                } else {
                    self.view().width()
                        .wrapping_sub(padding_right)
                        .wrapping_sub(right_margin)
                        .wrapping_sub(child_width)
                };
                unsafe { layout_centered(&child, left, middle, child_width)? };
                has_overflow = true;
            } else {
                let [left_margin, _, right_margin, _] = params.margins();
                child_width = child_width
                    .wrapping_add(left_margin)
                    .wrapping_add(right_margin);
                // The original probe may resolve the item's lazy icon for the divider.
                Self::divider_before(&group, index)?;
                action_count += 1;
            }
            remaining = remaining.wrapping_sub(child_width);
        }
        if count == 1 && !has_overflow {
            let child = self.child(0)?;
            let child_width = child.view().measured_width();
            return unsafe {
                layout_centered(&child, (width / 2).wrapping_sub(child_width / 2), middle, child_width)
            };
        }
        let spaces = action_count - i32::from(!has_overflow);
        let spacing = if spaces > 0 {
            (remaining / spaces).max(0)
        } else {
            0
        };
        let [padding_left, _, padding_right, _] = self.view().padding();
        let mut position = if rtl {
            self.view().width().wrapping_sub(padding_right)
        } else {
            padding_left
        };
        for index in 0..count {
            let child = self.child(index)?;
            let params = params(child.view())?;
            let params = action_params(&params)?;
            if child.view().visibility() == 8 || params.overflow {
                continue;
            }
            let [left_margin, _, right_margin, _] = params.margins();
            let width = child.view().measured_width();
            if rtl {
                let left = position.wrapping_sub(right_margin).wrapping_sub(width);
                unsafe { layout_centered(&child, left, middle, width)? };
                let [left_margin, _, _, _] = params.margins();
                position = left.wrapping_sub(left_margin).wrapping_sub(spacing);
            } else {
                let left = position.wrapping_add(left_margin);
                unsafe { layout_centered(&child, left, middle, width)? };
                let [_, _, right_margin, _] = params.margins();
                position = left
                    .wrapping_add(width)
                    .wrapping_add(right_margin)
                    .wrapping_add(spacing);
            }
        }
        Ok(())
    }
}

unsafe fn layout_centered(child: &ViewReference, left: i32, middle: i32, width: i32) -> Result<()> {
    let height = child.view().measured_height();
    let top = middle.wrapping_sub(height / 2);
    unsafe {
        child.layout(
            left,
            top,
            left.wrapping_add(width),
            top.wrapping_add(height),
        )
    }
}
