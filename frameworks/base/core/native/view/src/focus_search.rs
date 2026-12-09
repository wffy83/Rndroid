// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/view/FocusFinder.java
//   Copyright (C) 2007 The Android Open Source Project

//! FocusFinder navigation within the original ViewGroup hierarchy.

use super::{View, ViewGroup, ViewReference};
use crate::native_rect::Rect;
use native_handler_runtime::CallbackFailure;
use std::{collections::HashSet, sync::Arc};

const BACKWARD: i32 = 1;
const FORWARD: i32 = 2;
const LEFT: i32 = 17;
const UP: i32 = 33;
const RIGHT: i32 = 66;
const DOWN: i32 = 130;
const BEFORE_DESCENDANTS: i32 = 0x20000;
const AFTER_DESCENDANTS: i32 = 0x40000;
const BLOCK_DESCENDANTS: i32 = 0x60000;

type Result<T> = std::result::Result<T, CallbackFailure>;

impl View {
    pub(super) fn is_navigation_cluster(&self) -> bool {
        self.fields
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .private_flags3
            & 0x8000
            != 0
    }

    pub(super) fn has_touchscreen(&self) -> Result<bool> {
        let context = self
            .context()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let manager = context
            .package_manager()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        crate::native_package_manager_context::has_system_feature_from_reference(
            &manager,
            Some("android.hardware.touchscreen"),
            0,
        )
        .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }

    fn next_focus_id(&self, slot: usize) -> i32 {
        self.fields
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .next_focus_ids[slot]
    }
}

impl ViewGroup {
    /// Original focusable order, including the per-group visual order and local touch policy.
    /// # Safety
    /// The original hierarchy remains on its UI owner throughout the search and callbacks.
    pub(crate) unsafe fn ordered_focusables(&self) -> Result<Vec<ViewReference>> {
        let root = self.view().reference()?;
        let touch_mode = self.view().is_in_touch_mode()?;
        let mut focusables = Vec::new();
        unsafe { add_focusables(&root, touch_mode, &mut focusables)? };
        Ok(focusables)
    }

    /// Finds the next original focus candidate inside this group or its active cluster.
    /// # Safety
    /// The group, current focus, and optional rectangle name the same live hierarchy owner.
    pub(crate) unsafe fn find_next_focus(
        &self,
        focused: Option<&ViewReference>,
        previous: Option<&Rect>,
        direction: i32,
    ) -> Result<Option<ViewReference>> {
        let receiver = self.view().reference()?;
        let root = self.effective_focus_root(focused)?;
        let effective_view = match &root {
            Some(group) => group.view().reference()?,
            None => receiver,
        };
        let group = root.as_deref().unwrap_or(self);
        let effective_root = &effective_view;
        if let Some(focused) = focused {
            let mut visited = HashSet::new();
            let mut next = unsafe { user_next(effective_root, focused, direction)? };
            while let Some(target) = next {
                if !visited.insert(Arc::as_ptr(target.view())) {
                    break;
                }
                let view = target.view();
                if view.is_focusable()
                    && view.visibility() == 0
                    && (!view.is_in_touch_mode()? || view.is_focusable_in_touch_mode())
                {
                    return Ok(Some(target));
                }
                next = unsafe { user_next(effective_root, &target, direction)? };
            }
        }

        let focusables = unsafe { group.ordered_focusables()? };
        if focusables.is_empty() {
            return Ok(None);
        }
        match direction {
            FORWARD | BACKWARD => unsafe {
                relative_focus(effective_root, &focusables, focused, direction)
            },
            LEFT | UP | RIGHT | DOWN => unsafe {
                absolute_focus(group, &focusables, focused, previous, direction)
            },
            _ => Err(native_throwable_sdk::illegal_argument_message(Some(
                &format!("Unknown direction: {direction}")
                    .encode_utf16()
                    .collect::<Vec<_>>(),
            ))),
        }
    }

    fn effective_focus_root(
        &self,
        focused: Option<&ViewReference>,
    ) -> Result<Option<Arc<ViewGroup>>> {
        let Some(focused) = focused else {
            return Ok(None);
        };
        if Arc::ptr_eq(focused.view(), self.view()) {
            return Ok(None);
        }
        let mut parent = focused.view().parent()?;
        let mut effective = None;
        while let Some(group) = parent.and_then(|parent| parent.inherited_group()) {
            if Arc::ptr_eq(group.view(), self.view()) {
                return Ok(effective);
            }
            if group.boolean_flag(0x04000000)
                && focused.view().has_touchscreen()?
                && group.view().is_navigation_cluster()
            {
                effective = Some(group.clone());
            }
            parent = group.view().parent()?;
        }
        Ok(None)
    }
}

pub(super) unsafe fn add_focusables(
    view: &ViewReference,
    touch_mode: bool,
    output: &mut Vec<ViewReference>,
) -> Result<()> {
    let eligible = |touch: bool| {
        view.view().can_take_focus() && (!touch || view.view().is_focusable_in_touch_mode())
    };
    let Some(group) = view.allocation()?.inherited_group() else {
        if eligible(touch_mode) {
            output.push(view.clone());
        }
        return Ok(());
    };
    let initial = output.len();
    let focusability = group.descendant_focusability();
    let touchscreen_block = group.should_block_touchscreen_focus()?;
    let focus_self = view.view().is_focusable_in_touch_mode() || !touchscreen_block;
    let touch_mode = touch_mode || touchscreen_block;
    if focusability == BEFORE_DESCENDANTS || focusability == BLOCK_DESCENDANTS {
        if focus_self && eligible(touch_mode) {
            output.push(view.clone());
        }
        if focusability == BLOCK_DESCENDANTS {
            return Ok(());
        }
    }
    for child in sorted_children(&group)? {
        unsafe { add_focusables(&child, touch_mode, output)? };
    }
    if focusability == AFTER_DESCENDANTS
        && focus_self
        && output.len() == initial
        && eligible(touch_mode)
    {
        output.push(view.clone());
    }
    Ok(())
}

fn sorted_children(group: &ViewGroup) -> Result<Vec<ViewReference>> {
    let mut children = Vec::with_capacity(group.child_count());
    for index in 0..group.child_count() {
        group.with_child_at_rooted(index, |_, child| {
            if let Some(child) = child.filter(|child| child.view().visibility() == 0) {
                let mut rect = child.view().drawing_rect();
                child.view().offset_content_rect_into_parent(&mut rect);
                children.push((child.clone(), rect));
            }
            Ok(())
        })?;
    }
    if children.len() >= 2 {
        let rtl = group.view().layout_direction()? == 1;
        children.sort_by_key(|(_, rect)| (rect[1], rect[3]));
        let mut row_start = 0;
        let mut row_bottom = children[0].1[3];
        let sort_row = |row: &mut [(ViewReference, [i32; 4])]| {
            row.sort_by(|(_, a), (_, b)| {
                let order = (a[0], a[2]).cmp(&(b[0], b[2]));
                if rtl {
                    order.reverse()
                } else {
                    order
                }
            });
        };
        for index in 1..children.len() {
            let [_, top, _, bottom] = children[index].1;
            if top >= row_bottom {
                sort_row(&mut children[row_start..index]);
                row_start = index;
                row_bottom = bottom;
            } else {
                row_bottom = row_bottom.max(bottom);
            }
        }
        sort_row(&mut children[row_start..]);
    }
    Ok(children.into_iter().map(|(child, _)| child).collect())
}

fn find_inside_out(
    root: &ViewReference,
    start: &ViewReference,
    predicate: &mut dyn FnMut(&ViewReference) -> Result<bool>,
) -> Result<Option<ViewReference>> {
    let mut view = start.clone();
    let mut skip = None;
    loop {
        let found = find_in_subtree(&view, skip.as_ref(), predicate)?;
        if found.is_some() || view.same_instance(root) {
            return Ok(found);
        }
        let Some(parent) = view.view().parent()?.and_then(|parent| parent.field_view()) else {
            return Ok(None);
        };
        skip = Some(view);
        view = parent.reference()?;
    }
}

fn find_in_subtree(
    view: &ViewReference,
    skip: Option<&ViewReference>,
    predicate: &mut dyn FnMut(&ViewReference) -> Result<bool>,
) -> Result<Option<ViewReference>> {
    if predicate(view)? {
        return Ok(Some(view.clone()));
    }
    let allocation = view.allocation()?;
    let Some(group) = allocation.inherited_group() else {
        return Ok(None);
    };
    for index in 0..group.child_count() {
        let found = group.with_child_at_rooted(index, |_, child| {
            let Some(child) = child.filter(|child| {
                !child.view().is_root_namespace()
                    && skip.is_none_or(|skip| !child.same_instance(skip))
            }) else {
                return Ok(None);
            };
            find_in_subtree(&child, None, predicate)
        })?;
        if found.is_some() {
            return Ok(found);
        }
    }
    match allocation.list_view_superclass() {
        Some(list) => list.find_in_fixed_rows(skip, |row| find_in_subtree(row, None, predicate)),
        None => Ok(None),
    }
}

fn focus_link(
    root: &ViewReference,
    view: &ViewReference,
    slot: usize,
) -> Result<Option<ViewReference>> {
    let id = view.view().next_focus_id(slot);
    if id == -1 {
        return Ok(None);
    }
    find_inside_out(root, view, &mut |candidate| Ok(candidate.view().id() == id))
}

unsafe fn user_next(
    root: &ViewReference,
    view: &ViewReference,
    direction: i32,
) -> Result<Option<ViewReference>> {
    let slot = match direction {
        LEFT => 0,
        RIGHT => 1,
        UP => 2,
        DOWN => 3,
        FORWARD => 4,
        BACKWARD if view.view().id() != -1 => {
            return find_inside_out(root, view, &mut |candidate| {
                Ok(focus_link(root, candidate, 4)?.is_some_and(|next| next.same_instance(view)))
            });
        }
        _ => return Ok(None),
    };
    focus_link(root, view, slot)
}

unsafe fn relative_focus(
    root: &ViewReference,
    focusables: &[ViewReference],
    focused: Option<&ViewReference>,
    direction: i32,
) -> Result<Option<ViewReference>> {
    if focusables.len() < 2 {
        return Ok(None);
    }
    let ordinal = |target: &ViewReference| {
        focusables
            .iter()
            .position(|view| view.same_instance(target))
    };
    let next: Vec<_> = focusables
        .iter()
        .map(|view| focus_link(root, view, 4).map(|next| next.as_ref().and_then(ordinal)))
        .collect::<Result<_>>()?;
    let linked: HashSet<_> = next.iter().flatten().copied().collect();
    let mut chains: Vec<Option<usize>> = vec![None; focusables.len()];
    for head in (0..focusables.len())
        .rev()
        .filter(|&index| next[index].is_some() && !linked.contains(&index))
    {
        let mut path = Vec::new();
        let mut index = head;
        let mut joint = head;
        loop {
            if let Some(other) = chains[index] {
                joint = other;
                break;
            }
            chains[index] = Some(head);
            path.push(index);
            if let Some(next) = next[index] {
                index = next;
            } else {
                break;
            }
        }
        for index in path {
            chains[index] = Some(joint);
        }
    }
    let mut order: Vec<_> = (0..focusables.len()).collect();
    let chain_order = |index: usize| {
        (
            chains[index].unwrap_or(index),
            if chains[index] == Some(index) {
                0
            } else if next[index].is_some() {
                1
            } else {
                2
            },
        )
    };
    crate::native_arrays::sort_indices_by(&mut order, &mut |left, right| {
        chain_order(left).cmp(&chain_order(right))
    });
    let position = focused.and_then(|focused| {
        order
            .iter()
            .position(|&index| focusables[index].same_instance(focused))
    });
    let selected = if direction == FORWARD {
        position.map_or(0, |position| (position + 1) % order.len())
    } else {
        position
            .unwrap_or(0)
            .checked_sub(1)
            .unwrap_or(order.len() - 1)
    };
    Ok(Some(focusables[order[selected]].clone()))
}

unsafe fn absolute_focus(
    group: &ViewGroup,
    focusables: &[ViewReference],
    focused: Option<&ViewReference>,
    previous: Option<&Rect>,
    direction: i32,
) -> Result<Option<ViewReference>> {
    let root = group.view();
    let source = if let Some(focused) = focused {
        unsafe { focused_in_group(group, focused)? }
    } else if let Some(previous) = previous {
        [previous.left, previous.top, previous.right, previous.bottom]
    } else {
        let [mut x, mut y] = root.scroll();
        if matches!(direction, LEFT | UP) {
            x = x.wrapping_add(root.width());
            y = y.wrapping_add(root.height());
        }
        [x, y, x, y]
    };
    let project = |rect: [i32; 4]| {
        let [left, top, right, bottom] = rect.map(i64::from);
        match direction {
            LEFT => [top, -right, bottom, -left],
            RIGHT => [top, left, bottom, right],
            UP => [left, -bottom, right, -top],
            _ => [left, top, right, bottom],
        }
    };
    let source = project(source);
    let mut best = None;
    for candidate in focusables {
        if Arc::ptr_eq(candidate.view(), root)
            || focused.is_some_and(|focused| focused.same_instance(candidate))
        {
            continue;
        }
        let rect = project(unsafe { focused_in_group(group, candidate)? });
        if (source[1] < rect[1] || source[3] <= rect[1])
            && source[3] < rect[3]
            && best.as_ref().is_none_or(|(other, _)| {
                better_candidate(source, rect, *other, matches!(direction, LEFT | RIGHT))
            })
        {
            best = Some((rect, candidate.clone()));
        }
    }
    Ok(best.map(|(_, view)| view))
}

unsafe fn focused_in_group(group: &ViewGroup, view: &ViewReference) -> Result<[i32; 4]> {
    let receiver = view.allocation()?;
    let mut rect = view.with_read(|read| unsafe { receiver.focused_rectangle(read) })?;
    group.offset_descendant_rect_to_my_coords(view.view(), &mut rect)?;
    Ok(rect)
}

fn better_candidate(
    source: [i64; 4],
    candidate: [i64; 4],
    best: [i64; 4],
    horizontal: bool,
) -> bool {
    let in_beam = |rect: [i64; 4]| rect[2] > source[0] && rect[0] < source[2];
    let distance = |rect: [i64; 4]| (rect[1] - source[3]).max(0);
    let beam_beats = |first: [i64; 4], second: [i64; 4]| {
        in_beam(first)
            && !in_beam(second)
            && (source[3] > second[1]
                || horizontal
                || distance(first) < (second[3] - source[3]).max(1))
    };
    let score = |rect: [i64; 4]| {
        let minor = source[0] + (source[2] - source[0]) / 2 - rect[0] - (rect[2] - rect[0]) / 2;
        13 * i128::from(distance(rect)).pow(2) + i128::from(minor).pow(2)
    };
    beam_beats(candidate, best) || !beam_beats(best, candidate) && score(candidate) < score(best)
}
