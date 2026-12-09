// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/RelativeLayout.java
// Copyright (C) 2006 The Android Open Source Project

//! Original RelativeLayout's horizontal pass, vertical pass and final offsets.
use crate::native_view_gravity as native_gravity;
use super::*;
use crate::native_relative_layout::rules::*;
use crate::native_view::{MeasureSpec, RelativeLayoutParams};

fn relative(params: &Arc<dyn LayoutParamsObject>) -> &dyn RelativeLayoutParams {
    params.relative_layout().expect("original declaring cast already checked")
}
fn margins(params: &Arc<dyn LayoutParamsObject>) -> [i32; 4] {
    params.margin_fields().expect("RelativeLayout's original margin superclass").margins()
}
fn edge(params: &Arc<dyn LayoutParamsObject>, index: usize, value: i32) {
    let mut position = relative(params).position(); position[index] = value; relative(params).set_position(position);
}
fn center(params: &Arc<dyn LayoutParamsObject>, first: usize, extent: i32, child_extent: i32) {
    let start = extent.wrapping_sub(child_extent) / 2;
    edge(params, first, start); edge(params, first + 2, start.wrapping_add(child_extent));
}
fn own_size(view: &View, horizontal: bool) -> Option<i32> {
    match view.layout_params()? {
        crate::native_view::ViewLayoutParamsReference::Group(params) => {
            let (width, height) = params.base().size(); Some(if horizontal { width } else { height })
        }
        crate::native_view::ViewLayoutParamsReference::Window(params) => Some(if horizontal {
            params.attributes().width.load(Ordering::Relaxed)
        } else { params.attributes().height.load(Ordering::Relaxed) }),
    }
}

impl RelativeLayout {
    unsafe fn related_view(&self, mut rules: [i32; VERB_COUNT], relation: usize)
        -> Result<Option<ViewReference>, CallbackFailure> {
        let id = rules[relation];
        if id == 0 { return Ok(None); }
        let Some(node) = self.graph.node(id) else { return Ok(None); };
        let mut view = node.view().ok_or_else(native_throwable_sdk::null_pointer_failure)?.rooted()?;
        while view.view().visibility() == 8 {
            rules = relative(&params(&view)?).rules(Some(view.view().layout_direction()?));
            let Some(node) = self.graph.node(rules[relation]) else { return Ok(None); };
            let next = node.view().ok_or_else(native_throwable_sdk::null_pointer_failure)?.rooted()?;
            if view.same_instance(&next) { return Ok(None); }
            view = next;
        }
        Ok(Some(view))
    }
    unsafe fn related_params(&self, rules: [i32; VERB_COUNT], relation: usize)
        -> Result<Option<Arc<dyn LayoutParamsObject>>, CallbackFailure> {
        let Some(view) = self.related_view(rules, relation)? else { return Ok(None); };
        let value = view.view().layout_params();
        let value = value.as_ref().and_then(|value| value.group_parameters());
        Ok(value.filter(|value| value.relative_layout().is_some()).cloned())
    }
    unsafe fn apply_horizontal(&self, params: &Arc<dyn LayoutParamsObject>, width: i32,
        rules: [i32; VERB_COUNT]) -> Result<(), CallbackFailure> {
        edge(params, 0, VALUE_NOT_SET); edge(params, 2, VALUE_NOT_SET);
        if let Some(anchor) = self.related_params(rules, LEFT_OF)? {
            edge(params, 2, relative(&anchor).position()[0]
                .wrapping_sub(margins(&anchor)[0].wrapping_add(margins(params)[2])));
        } else if relative(params).align_with_parent() && rules[LEFT_OF] != 0 && width >= 0 {
            edge(params, 2, width.wrapping_sub(self.view().padding()[2]).wrapping_sub(margins(params)[2]));
        }
        if let Some(anchor) = self.related_params(rules, RIGHT_OF)? {
            edge(params, 0, relative(&anchor).position()[2]
                .wrapping_add(margins(&anchor)[2].wrapping_add(margins(params)[0])));
        } else if relative(params).align_with_parent() && rules[RIGHT_OF] != 0 {
            edge(params, 0, self.view().padding()[0].wrapping_add(margins(params)[0]));
        }
        if let Some(anchor) = self.related_params(rules, ALIGN_LEFT)? {
            edge(params, 0, relative(&anchor).position()[0].wrapping_add(margins(params)[0]));
        } else if relative(params).align_with_parent() && rules[ALIGN_LEFT] != 0 {
            edge(params, 0, self.view().padding()[0].wrapping_add(margins(params)[0]));
        }
        if let Some(anchor) = self.related_params(rules, ALIGN_RIGHT)? {
            edge(params, 2, relative(&anchor).position()[2].wrapping_sub(margins(params)[2]));
        } else if relative(params).align_with_parent() && rules[ALIGN_RIGHT] != 0 && width >= 0 {
            edge(params, 2, width.wrapping_sub(self.view().padding()[2]).wrapping_sub(margins(params)[2]));
        }
        if rules[ALIGN_PARENT_LEFT] != 0 {
            edge(params, 0, self.view().padding()[0].wrapping_add(margins(params)[0]));
        }
        if rules[ALIGN_PARENT_RIGHT] != 0 && width >= 0 {
            edge(params, 2, width.wrapping_sub(self.view().padding()[2]).wrapping_sub(margins(params)[2]));
        }
        Ok(())
    }
    unsafe fn baseline_offset(&self, rules: [i32; VERB_COUNT]) -> Result<i32, CallbackFailure> {
        let Some(view) = self.related_view(rules, ALIGN_BASELINE)? else { return Ok(-1); };
        let baseline = view.view().get_baseline()?;
        if baseline == -1 { return Ok(-1); }
        let Some(value) = view.view().layout_params() else { return Ok(-1); };
        let Some(value) = value.group_parameters().filter(|value| value.relative_layout().is_some()) else { return Ok(-1); };
        Ok(relative(value).position()[1].wrapping_add(baseline))
    }
    unsafe fn apply_vertical(&self, params: &Arc<dyn LayoutParamsObject>, height: i32, baseline: i32)
        -> Result<(), CallbackFailure> {
        let rules = relative(params).rules(None);
        let offset = self.baseline_offset(rules)?;
        if offset != -1 {
            edge(params, 1, if baseline != -1 { offset.wrapping_sub(baseline) } else { offset });
            edge(params, 3, VALUE_NOT_SET); return Ok(());
        }
        edge(params, 1, VALUE_NOT_SET); edge(params, 3, VALUE_NOT_SET);
        if let Some(anchor) = self.related_params(rules, ABOVE)? {
            edge(params, 3, relative(&anchor).position()[1]
                .wrapping_sub(margins(&anchor)[1].wrapping_add(margins(params)[3])));
        } else if relative(params).align_with_parent() && rules[ABOVE] != 0 && height >= 0 {
            edge(params, 3, height.wrapping_sub(self.view().padding()[3]).wrapping_sub(margins(params)[3]));
        }
        if let Some(anchor) = self.related_params(rules, BELOW)? {
            edge(params, 1, relative(&anchor).position()[3]
                .wrapping_add(margins(&anchor)[3].wrapping_add(margins(params)[1])));
        } else if relative(params).align_with_parent() && rules[BELOW] != 0 {
            edge(params, 1, self.view().padding()[1].wrapping_add(margins(params)[1]));
        }
        if let Some(anchor) = self.related_params(rules, ALIGN_TOP)? {
            edge(params, 1, relative(&anchor).position()[1].wrapping_add(margins(params)[1]));
        } else if relative(params).align_with_parent() && rules[ALIGN_TOP] != 0 {
            edge(params, 1, self.view().padding()[1].wrapping_add(margins(params)[1]));
        }
        if let Some(anchor) = self.related_params(rules, ALIGN_BOTTOM)? {
            edge(params, 3, relative(&anchor).position()[3].wrapping_sub(margins(params)[3]));
        } else if relative(params).align_with_parent() && rules[ALIGN_BOTTOM] != 0 && height >= 0 {
            edge(params, 3, height.wrapping_sub(self.view().padding()[3]).wrapping_sub(margins(params)[3]));
        }
        if rules[ALIGN_PARENT_TOP] != 0 {
            edge(params, 1, self.view().padding()[1].wrapping_add(margins(params)[1]));
        }
        if rules[ALIGN_PARENT_BOTTOM] != 0 && height >= 0 {
            edge(params, 3, height.wrapping_sub(self.view().padding()[3]).wrapping_sub(margins(params)[3]));
        }
        Ok(())
    }
    fn position_at_edge(&self, child: &ViewReference, params: &Arc<dyn LayoutParamsObject>, width: i32)
        -> Result<(), CallbackFailure> {
        if self.view().layout_direction()? == 1 {
            edge(params, 2, width.wrapping_sub(self.view().padding()[2]).wrapping_sub(margins(params)[2]));
            edge(params, 0, relative(params).position()[2].wrapping_sub(child.view().measured_width()));
        } else {
            edge(params, 0, self.view().padding()[0].wrapping_add(margins(params)[0]));
            edge(params, 2, relative(params).position()[0].wrapping_add(child.view().measured_width()));
        }
        Ok(())
    }
    fn position_horizontal(&self, child: &ViewReference, params: &Arc<dyn LayoutParamsObject>,
        width: i32, wrap: bool) -> Result<bool, CallbackFailure> {
        let rules = relative(params).rules(Some(self.view().layout_direction()?));
        let position = relative(params).position();
        if position[0] == VALUE_NOT_SET && position[2] != VALUE_NOT_SET {
            edge(params, 0, position[2].wrapping_sub(child.view().measured_width()));
        } else if position[0] != VALUE_NOT_SET && position[2] == VALUE_NOT_SET {
            edge(params, 2, position[0].wrapping_add(child.view().measured_width()));
        } else if position[0] == VALUE_NOT_SET && position[2] == VALUE_NOT_SET {
            if rules[CENTER_IN_PARENT] != 0 || rules[CENTER_HORIZONTAL] != 0 {
                if !wrap { center(params, 0, width, child.view().measured_width()); }
                else { self.position_at_edge(child, params, width)?; }
                return Ok(true);
            }
            self.position_at_edge(child, params, width)?;
        }
        Ok(rules[ALIGN_PARENT_END] != 0)
    }
    fn position_vertical(&self, child: &ViewReference, params: &Arc<dyn LayoutParamsObject>, height: i32, wrap: bool) -> bool {
        let rules = relative(params).rules(None);
        let position = relative(params).position();
        if position[1] == VALUE_NOT_SET && position[3] != VALUE_NOT_SET {
            edge(params, 1, position[3].wrapping_sub(child.view().measured_height()));
        } else if position[1] != VALUE_NOT_SET && position[3] == VALUE_NOT_SET {
            edge(params, 3, position[1].wrapping_add(child.view().measured_height()));
        } else if position[1] == VALUE_NOT_SET && position[3] == VALUE_NOT_SET {
            if rules[CENTER_IN_PARENT] != 0 || rules[CENTER_VERTICAL] != 0 {
                if !wrap { center(params, 1, height, child.view().measured_height()); }
                else {
                    edge(params, 1, self.view().padding()[1].wrapping_add(margins(params)[1]));
                    edge(params, 3, relative(params).position()[1].wrapping_add(child.view().measured_height()));
                }
                return true;
            }
            edge(params, 1, self.view().padding()[1].wrapping_add(margins(params)[1]));
            edge(params, 3, relative(params).position()[1].wrapping_add(child.view().measured_height()));
        }
        rules[ALIGN_PARENT_BOTTOM] != 0
    }
    unsafe fn measure_child_relative(&self, child: &ViewReference, params: &Arc<dyn LayoutParamsObject>,
        width: i32, height: i32, horizontal: bool) -> Result<(), CallbackFailure> {
        let p = relative(params).position(); let m = margins(params); let padding = self.view().padding();
        let (child_width, child_height) = params.base().size();
        let width_spec = measure_specs::child_spec(p[0], p[2], child_width, [m[0], m[2]], [padding[0], padding[2]], width,
            self.allow_broken.load(Ordering::Relaxed));
        let height_spec = if horizontal {
            measure_specs::first_height(height, child_height, m, padding, self.allow_broken.load(Ordering::Relaxed),
                self.measure_vertical_with_padding_margin.load(Ordering::Relaxed))
        } else { measure_specs::child_spec(p[1], p[3], child_height, [m[1], m[3]], [padding[1], padding[3]], height,
            self.allow_broken.load(Ordering::Relaxed)) };
        child.measure(width_spec, height_spec)
    }
    #[inline(never)]
    pub(super) unsafe fn measure_super(&self, receiver: &dyn ViewObject, width_spec: i32, height_spec: i32)
        -> Result<(), CallbackFailure> {
        if self.dirty.swap(false, Ordering::Relaxed) { self.sort_children()?; }
        let width_mode = MeasureSpec::mode(width_spec); let height_mode = MeasureSpec::mode(height_spec);
        let mut my_width = if width_mode != 0 { MeasureSpec::size(width_spec) } else { -1 };
        let my_height = if height_mode != 0 { MeasureSpec::size(height_spec) } else { -1 };
        let mut width = if width_mode == MeasureSpec::EXACTLY { my_width } else { 0 };
        let mut height = if height_mode == MeasureSpec::EXACTLY { my_height } else { 0 };
        let horizontal_gravity = ![0x0080_0003, 0].contains(&(self.gravity() & 0x0080_0007));
        let vertical_gravity = ![0x30, 0].contains(&(self.gravity() & 0x70));
        let (mut left, mut top, mut right, mut bottom) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        let mut offset_horizontal = false; let mut offset_vertical = false;
        let ignore = if (horizontal_gravity || vertical_gravity) && self.ignore_gravity.load(Ordering::Relaxed) != -1 {
            self.view().reference()?.find_view_by_id(self.ignore_gravity.load(Ordering::Relaxed))?
        } else { None };
        let wrap_width = width_mode != MeasureSpec::EXACTLY; let wrap_height = height_mode != MeasureSpec::EXACTLY;
        let direction = self.view().layout_direction()?;
        if self.view().layout_direction()? == 1 && my_width == -1 { my_width = 0x10000; }
        let horizontal = self.sorted(true)?;
        let horizontal_count = horizontal.size();
        for index in 0..horizontal_count {
            horizontal.with_optional_child(index, |child| {
                let child = child.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if child.inherited_view().visibility() != 8 {
                    let child = child.inherited_view().reference()?;
                    let params = params(&child)?;
                    let rules = relative(&params).rules(Some(direction));
                    self.apply_horizontal(&params, my_width, rules)?;
                    self.measure_child_relative(&child, &params, my_width, my_height, true)?;
                    if self.position_horizontal(&child, &params, my_width, wrap_width)? { offset_horizontal = true; }
                }
                Ok(())
            })?;
        }
        let vertical = self.sorted(false)?;
        let count = vertical.size();
        let target = self.view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?.application_target_sdk()?;
        for index in 0..count {
            vertical.with_optional_child(index, |child| {
                let child = child.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if child.inherited_view().visibility() != 8 {
                    let child = child.inherited_view().reference()?;
                    let params = params(&child)?;
                    self.apply_vertical(&params, my_height, child.view().get_baseline()?)?;
                    self.measure_child_relative(&child, &params, my_width, my_height, false)?;
                    if self.position_vertical(&child, &params, my_height, wrap_height) { offset_vertical = true; }
                    if wrap_width {
                        let p = relative(&params).position();
                        if self.view().layout_direction()? == 1 {
                            width = width.max(if target < 19 { my_width.wrapping_sub(p[0]) }
                                else { my_width.wrapping_sub(p[0]).wrapping_add(margins(&params)[0]) });
                        } else {
                            width = width.max(if target < 19 { p[2] } else { p[2].wrapping_add(margins(&params)[2]) });
                        }
                    }
                    if wrap_height {
                        let p = relative(&params).position();
                        height = height.max(if target < 19 { p[3] } else { p[3].wrapping_add(margins(&params)[3]) });
                    }
                    let same_ignore = ignore.as_ref().map_or(false, |ignore| ignore.same_instance(&child));
                    if !same_ignore || vertical_gravity {
                        let p = relative(&params).position(); let m = margins(&params);
                        left = left.min(p[0].wrapping_sub(m[0])); top = top.min(p[1].wrapping_sub(m[1]));
                    }
                    if !same_ignore || horizontal_gravity {
                        let p = relative(&params).position(); let m = margins(&params);
                        right = right.max(p[2].wrapping_add(m[2])); bottom = bottom.max(p[3].wrapping_add(m[3]));
                    }
                }
                Ok(())
            })?;
        }
        let mut baseline = None; let mut baseline_params: Option<Arc<dyn LayoutParamsObject>> = None;
        for index in 0..count {
            vertical.with_optional_child(index, |child| {
                let child = child.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if child.inherited_view().visibility() != 8 {
                    let params = params(&child.inherited_view().reference()?)?;
                    let before = baseline_params.as_ref().map_or(true, |old| {
                        let p = relative(&params).position(); let old = relative(old).position();
                        let top = p[1].wrapping_sub(old[1]);
                        (if top != 0 { top } else { p[0].wrapping_sub(old[0]) }) < 0
                    });
                    if before { baseline = Some(ViewBinding::from_allocation(child)); baseline_params = Some(params); }
                }
                Ok(())
            })?;
        }
        let old = std::mem::replace(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).baseline, baseline);
        drop(old);
        if wrap_width {
            width = width.wrapping_add(self.view().padding()[2]);
            if let Some(size) = own_size(self.view(), true).filter(|size| *size >= 0) { width = width.max(size); }
            width = width.max(self.view().suggested_minimum_width()?);
            width = crate::native_view::resolve_size_and_state(width, width_spec, 0) & 0x00ff_ffff;
            if offset_horizontal {
                for index in 0..count {
                    vertical.with_optional_child(index, |child| {
                        let child = child.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        if child.inherited_view().visibility() != 8 {
                            let child = child.inherited_view().reference()?; let params = params(&child)?;
                            let rules = relative(&params).rules(Some(direction));
                            if rules[CENTER_IN_PARENT] != 0 || rules[CENTER_HORIZONTAL] != 0 {
                                center(&params, 0, width, child.view().measured_width());
                            } else if rules[ALIGN_PARENT_RIGHT] != 0 {
                                edge(&params, 0, width.wrapping_sub(self.view().padding()[2]).wrapping_sub(child.view().measured_width()));
                                edge(&params, 2, relative(&params).position()[0].wrapping_add(child.view().measured_width()));
                            }
                        }
                        Ok(())
                    })?;
                }
            }
        }
        if wrap_height {
            height = height.wrapping_add(self.view().padding()[3]);
            if let Some(size) = own_size(self.view(), false).filter(|size| *size >= 0) { height = height.max(size); }
            height = height.max(self.view().suggested_minimum_height()?);
            height = crate::native_view::resolve_size_and_state(height, height_spec, 0) & 0x00ff_ffff;
            if offset_vertical {
                for index in 0..count {
                    vertical.with_optional_child(index, |child| {
                        let child = child.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        if child.inherited_view().visibility() != 8 {
                            let child = child.inherited_view().reference()?; let params = params(&child)?;
                            let rules = relative(&params).rules(Some(direction));
                            if rules[CENTER_IN_PARENT] != 0 || rules[CENTER_VERTICAL] != 0 {
                                center(&params, 1, height, child.view().measured_height());
                            } else if rules[ALIGN_PARENT_BOTTOM] != 0 {
                                edge(&params, 1, height.wrapping_sub(self.view().padding()[3]).wrapping_sub(child.view().measured_height()));
                                edge(&params, 3, relative(&params).position()[1].wrapping_add(child.view().measured_height()));
                            }
                        }
                        Ok(())
                    })?;
                }
            }
        }
        if horizontal_gravity || vertical_gravity {
            let padding = self.view().padding();
            let bounds = [padding[0], padding[1], width.wrapping_sub(padding[2]), height.wrapping_sub(padding[3])];
            let content = native_gravity::apply(self.gravity(), right.wrapping_sub(left), bottom.wrapping_sub(top), bounds, direction == 1);
            let dx = content[0].wrapping_sub(left); let dy = content[1].wrapping_sub(top);
            if dx != 0 || dy != 0 {
                for index in 0..count {
                    vertical.with_optional_child(index, |child| {
                        let child = child.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        let child = child.inherited_view().reference()?;
                        if child.view().visibility() != 8 && !ignore.as_ref().map_or(false, |ignore| ignore.same_instance(&child)) {
                            let params = params(&child)?;
                            if horizontal_gravity {
                                edge(&params, 0, relative(&params).position()[0].wrapping_add(dx));
                                edge(&params, 2, relative(&params).position()[2].wrapping_add(dx));
                            }
                            if vertical_gravity {
                                edge(&params, 1, relative(&params).position()[1].wrapping_add(dy));
                                edge(&params, 3, relative(&params).position()[3].wrapping_add(dy));
                            }
                        }
                        Ok(())
                    })?;
                }
            }
        }
        if self.view().layout_direction()? == 1 {
            let offset = my_width.wrapping_sub(width);
            for index in 0..count {
                vertical.with_optional_child(index, |child| {
                    let child = child.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    if child.inherited_view().visibility() != 8 {
                        let params = params(&child.inherited_view().reference()?)?;
                        edge(&params, 0, relative(&params).position()[0].wrapping_sub(offset));
                        edge(&params, 2, relative(&params).position()[2].wrapping_sub(offset));
                    }
                    Ok(())
                })?;
            }
        }
        self.view().set_measured_dimension(receiver, width, height)
    }
}
