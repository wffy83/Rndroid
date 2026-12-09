// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original horizontal weight distribution and four live baseline buckets.
use super::*;
use super::measurement::{margins, params_view};
use crate::native_view::{MeasureSpec, ViewReadLoan, resolve_size_and_state};

impl LinearLayout {
    fn baseline_height(&self, height: i32) -> i32 {
        let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
        let values = fields.baselines.as_deref().expect("horizontal measurement initialized baselines");
        if values.ascent == [-1; 4] {
            return height;
        }
        let ascent = values.ascent.into_iter().max().expect("four ascent buckets");
        let descent = values.descent.into_iter().max().expect("four descent buckets");
        height.max(ascent.wrapping_add(descent))
    }

    fn add_horizontal_length(&self, width: i32, edges: [i32; 4], exactly: bool) {
        let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
        let length = fields.total_length;
        let next = length.wrapping_add(width).wrapping_add(edges[0]).wrapping_add(edges[2]);
        fields.total_length = if exactly { next } else { length.max(next) };
    }
    fn add_width_divider(&self) {
        let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
        fields.total_length = fields.total_length.wrapping_add(fields.divider_width);
    }
    fn horizontal_baseline(&self, child: &ViewReadLoan<'_>,
        parameters: &dyn crate::native_view::LayoutParamsObject, height: i32) -> Result<(), CallbackFailure> {
        let baseline = child.get_baseline()?;
        if baseline != -1 {
            let gravity = parameters.linear_values().expect("actual LinearLayout.LayoutParams").1;
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            let gravity = (if gravity < 0 { fields.gravity } else { gravity }) & 0x70;
            let index = (((gravity >> 4) & !1) >> 1) as usize;
            let values = fields.baselines.as_deref_mut().expect("horizontal measurement initialized baselines");
            values.ascent[index] = values.ascent[index].max(baseline);
            values.descent[index] = values.descent[index].max(height.wrapping_sub(baseline));
        }
        Ok(())
    }
    pub(super) unsafe fn measure_horizontal(&self, width_spec: i32, height_spec: i32,
        source: Option<&ViewReadLoan<'_>>)
        -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).total_length = 0;
        let mut max_height = 0i32;
        let mut child_state = 0i32;
        let mut alternative_max_height = 0i32;
        let mut weighted_max_height = 0i32;
        let mut all_fill_parent = true;
        let mut total_weight = 0.0f32;
        let count = self.group.child_count();
        let width_mode = MeasureSpec::mode(width_spec);
        let height_mode = MeasureSpec::mode(height_spec);
        let mut match_height = false;
        let mut skipped_measure = false;
        let (baseline_aligned, use_largest) = {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            **fields.baselines.get_or_insert_with(Box::<Baselines>::default) = Baselines::default();
            (fields.baseline_aligned, fields.use_largest_child)
        };
        let exactly = width_mode == MeasureSpec::EXACTLY;
        let mut largest_width = i32::MIN;
        let mut used_excess = 0i32;
        let mut non_skipped = 0;
        for index in 0..count {
            self.group.with_measure_child(index, source, |child| {
                let Some(child) = child else { return Ok(()); };
                if child.view().visibility() == 8 { return Ok(()); }
                non_skipped += 1;
                if self.has_divider_before_child_at_in_read(index, source)? { self.add_width_divider(); }
                let parameters = params_view(child.view())?;
                total_weight += parameters.linear_values().expect("actual weight field").0;
                let excess = parameters.base().size().0 == 0
                    && parameters.linear_values().expect("actual weight field").0 > 0.0;
                if exactly && excess {
                    self.add_horizontal_length(0, margins(parameters.as_ref())?, exactly);
                    if baseline_aligned {
                        child.measure(MeasureSpec::safe_make(MeasureSpec::size(width_spec), MeasureSpec::UNSPECIFIED),
                            MeasureSpec::safe_make(MeasureSpec::size(height_spec), MeasureSpec::UNSPECIFIED))?;
                    } else { skipped_measure = true; }
                } else {
                    if excess { parameters.base().set_width(-2); }
                    let used_width = if total_weight == 0.0 {
                        self.fields.lock().unwrap_or_else(|e| e.into_inner()).total_length
                    } else { 0 };
                    self.group.measure_child_with_margins_in_read(child, width_spec, used_width, height_spec, 0)?;
                    let width = child.view().measured_width();
                    if excess {
                        parameters.base().set_width(0);
                        used_excess = used_excess.wrapping_add(width);
                    }
                    self.add_horizontal_length(width, margins(parameters.as_ref())?, exactly);
                    if use_largest { largest_width = largest_width.max(width); }
                }
                let local_match = height_mode != MeasureSpec::EXACTLY && parameters.base().size().1 == -1;
                if local_match { match_height = true; }
                let edges = margins(parameters.as_ref())?;
                let margin = edges[1].wrapping_add(edges[3]);
                let height = child.view().measured_height().wrapping_add(margin);
                child_state |= child.view().measured_state();
                if baseline_aligned { self.horizontal_baseline(child, parameters.as_ref(), height)?; }
                max_height = max_height.max(height);
                all_fill_parent &= parameters.base().size().1 == -1;
                let candidate = if local_match { margin } else { height };
                if parameters.linear_values().expect("actual weight field").0 > 0.0 {
                    weighted_max_height = weighted_max_height.max(candidate);
                } else { alternative_max_height = alternative_max_height.max(candidate); }
                Ok(())
            })?;
        }
        if non_skipped > 0 && self.has_divider_before_child_at_in_read(count, source)? { self.add_width_divider(); }
        max_height = self.baseline_height(max_height);
        if use_largest && matches!(width_mode, MeasureSpec::AT_MOST | MeasureSpec::UNSPECIFIED) {
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).total_length = 0;
            non_skipped = 0;
            for index in 0..count {
                self.group.with_measure_child(index, source, |child| {
                    let Some(child) = child else { return Ok(()); };
                    if child.view().visibility() == 8 { return Ok(()); }
                    non_skipped += 1;
                    if self.has_divider_before_child_at_in_read(index, source)? { self.add_width_divider(); }
                    let parameters = params_view(child.view())?;
                    self.add_horizontal_length(largest_width, margins(parameters.as_ref())?, exactly);
                    Ok(())
                })?;
            }
            if non_skipped > 0 && self.has_divider_before_child_at_in_read(count, source)? { self.add_width_divider(); }
        }
        {
            let padding = self.group.view().padding();
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            fields.total_length = fields.total_length.wrapping_add(padding[0]).wrapping_add(padding[2]);
        }
        let width = self.fields.lock().unwrap_or_else(|e| e.into_inner()).total_length;
        let width = width.max(self.group.view().suggested_minimum_width()?);
        let width_state = resolve_size_and_state(width, width_spec, 0);
        let mut remaining = {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            (width_state & 0x00ff_ffff).wrapping_sub(fields.total_length)
                .wrapping_add(if fields.allow_inconsistent_measurement { 0 } else { used_excess })
        };
        let remeasure = COMPATIBILITY.lock().unwrap_or_else(|e| e.into_inner()).remeasure_weighted_children;
        if skipped_measure || ((remeasure || remaining != 0) && total_weight > 0.0) {
            let weight_sum = self.weight_sum();
            let mut remaining_weight = if weight_sum > 0.0 { weight_sum } else { total_weight };
            {
                let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                *fields.baselines.as_deref_mut().expect("horizontal measurement initialized baselines") =
                    Baselines::default();
                fields.total_length = 0;
            }
            max_height = -1;
            non_skipped = 0;
            for index in 0..count {
                self.group.with_measure_child(index, source, |child| {
                    let Some(child) = child else { return Ok(()); };
                    if child.view().visibility() == 8 { return Ok(()); }
                    non_skipped += 1;
                    if self.has_divider_before_child_at_in_read(index, source)? { self.add_width_divider(); }
                    let parameters = params_view(child.view())?;
                    let weight = parameters.linear_values().expect("actual weight field").0;
                    if weight > 0.0 {
                        let share = (weight * remaining as f32 / remaining_weight) as i32;
                        remaining = remaining.wrapping_sub(share);
                        remaining_weight -= weight;
                        let (largest, inconsistent) = {
                            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                            (fields.use_largest_child, fields.allow_inconsistent_measurement)
                        };
                        let width = if largest && width_mode != MeasureSpec::EXACTLY { largest_width }
                            else if parameters.base().size().0 == 0 && (!inconsistent || exactly) { share }
                            else { child.view().measured_width().wrapping_add(share) };
                        let child_width = MeasureSpec::make(width.max(0), MeasureSpec::EXACTLY);
                        let padding = self.group.view().padding();
                        let edges = margins(parameters.as_ref())?;
                        let child_height = ViewGroup::child_measure_spec(height_spec,
                            padding[1].wrapping_add(padding[3]).wrapping_add(edges[1]).wrapping_add(edges[3]),
                            parameters.base().size().1);
                        child.measure(child_width, child_height)?;
                        child_state |= child.view().measured_state() & 0xff00_0000u32 as i32;
                    }
                    self.add_horizontal_length(child.view().measured_width(), margins(parameters.as_ref())?, exactly);
                    let local_match = height_mode != MeasureSpec::EXACTLY && parameters.base().size().1 == -1;
                    let edges = margins(parameters.as_ref())?;
                    let margin = edges[1].wrapping_add(edges[3]);
                    let height = child.view().measured_height().wrapping_add(margin);
                    max_height = max_height.max(height);
                    alternative_max_height = alternative_max_height.max(if local_match { margin } else { height });
                    all_fill_parent &= parameters.base().size().1 == -1;
                    if baseline_aligned { self.horizontal_baseline(child, parameters.as_ref(), height)?; }
                    Ok(())
                })?;
            }
            if non_skipped > 0 && self.has_divider_before_child_at_in_read(count, source)? { self.add_width_divider(); }
            {
                let padding = self.group.view().padding();
                let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                fields.total_length = fields.total_length.wrapping_add(padding[0]).wrapping_add(padding[2]);
            }
            max_height = self.baseline_height(max_height);
        } else {
            alternative_max_height = alternative_max_height.max(weighted_max_height);
            if use_largest && width_mode != MeasureSpec::EXACTLY {
                for index in 0..count {
                    self.group.with_measure_child(index, source, |child| {
                        let Some(child) = child else { return Ok(()); };
                        if child.view().visibility() == 8 { return Ok(()); }
                        let parameters = params_view(child.view())?;
                        if parameters.linear_values().expect("actual weight field").0 > 0.0 {
                            child.measure(MeasureSpec::make(largest_width, MeasureSpec::EXACTLY),
                                MeasureSpec::make(child.view().measured_height(), MeasureSpec::EXACTLY))?;
                        }
                        Ok(())
                    })?;
                }
            }
        }
        if !all_fill_parent && height_mode != MeasureSpec::EXACTLY { max_height = alternative_max_height; }
        let padding = self.group.view().padding();
        max_height = max_height.wrapping_add(padding[1]).wrapping_add(padding[3]);
        max_height = max_height.max(self.group.view().suggested_minimum_height()?);
        self.group.view().set_measured_dimension(self, width_state | (child_state & 0xff00_0000u32 as i32),
            resolve_size_and_state(max_height, height_spec, child_state.wrapping_shl(16)))?;
        if match_height { self.force_uniform_height(count, width_spec, source)?; }
        Ok(())
    }
    unsafe fn force_uniform_height(&self, count: usize, width_spec: i32,
        source: Option<&ViewReadLoan<'_>>) -> Result<(), CallbackFailure> {
        let uniform = MeasureSpec::make(self.group.view().measured_height(), MeasureSpec::EXACTLY);
        for index in 0..count {
            self.group.with_measure_child(index, source, |child| {
                let Some(child) = child else { return Ok(()); };
                if child.view().visibility() == 8 { return Ok(()); }
                let parameters = params_view(child.view())?;
                if parameters.base().size().1 == -1 {
                    let old_width = parameters.base().size().0;
                    parameters.base().set_width(child.view().measured_width());
                    self.group.measure_child_with_margins_in_read(child, width_spec, 0, uniform, 0)?;
                    parameters.base().set_width(old_width);
                }
                Ok(())
            })?;
        }
        Ok(())
    }
}
