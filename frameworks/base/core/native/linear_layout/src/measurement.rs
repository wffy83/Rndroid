// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original vertical measurement and normal-only temporary-param restoration.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use crate::native_view::{MeasureSpec, ViewReference, resolve_size_and_state};

fn unpaired(value: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, value))
}
pub(super) fn params(child: &ViewReference) -> Result<Arc<dyn crate::native_view::LayoutParamsObject>, CallbackFailure> {
    params_view(child.view())
}
pub(super) fn params_view(child: &crate::native_view::View) -> Result<Arc<dyn crate::native_view::LayoutParamsObject>, CallbackFailure> {
    let parameters = child.layout_params().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let name = match &parameters {
        crate::native_view::ViewLayoutParamsReference::Group(parameters) => parameters.class_name(),
        crate::native_view::ViewLayoutParamsReference::Window(_) => "android.view.WindowManager$LayoutParams",
    };
    let cast_failure = || {
        let message = format!("{name} cannot be cast to android.widget.LinearLayout$LayoutParams");
        native_throwable_sdk::class_cast_message(Some(&message.to_utf16_vec()))
    };
    let parameters = parameters.group_parameters().cloned().ok_or_else(cast_failure)?;
    if !parameters.is_linear_layout() { return Err(cast_failure()); }
    Ok(parameters)
}
pub(super) fn margins(parameters: &dyn crate::native_view::LayoutParamsObject) -> Result<[i32; 4], CallbackFailure> {
    Ok(parameters.margin_fields().ok_or_else(|| unpaired("LinearLayout same margin superclass"))?.margins())
}
impl LinearLayout {
    pub(super) fn measure_child(&self, index: usize) -> Result<Option<ViewReference>, CallbackFailure> {
        self.group.with_child_at(index, |child|
            child.map(|child| child.inherited_view().reference()).transpose())
    }
    /// Original protected helper, shared by the actual AlertDialogLayout subclass.
    /// Child identities and current visibility are read from this same hierarchy.
    pub fn has_divider_before_child_at(&self, index: usize) -> Result<bool, CallbackFailure> {
        // No read loan is issued by this original standalone getter. Its
        // scalar-only callback keeps the existing independent Full access.
        unsafe { self.has_divider_before_child_at_in_read(index, None) }
    }
    pub(super) unsafe fn has_divider_before_child_at_in_read(&self, index: usize,
        source: Option<&crate::native_view::ViewReadLoan<'_>>) -> Result<bool, CallbackFailure> {
        let (flags, action_menu) = {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            (fields.show_dividers, fields.action_menu_dividers)
        };
        if action_menu {
            return crate::native_toolbar::action_menu::ActionMenuView::divider_before(&self.group, index);
        }
        if flags == 0 { return Ok(false); }
        if index == self.group.child_count() { return Ok(flags & 4 != 0); }
        for index in (0..index).rev() {
            let visible = self.group.with_measure_child(index, source, |child|
                Ok(child.map_or(false, |child| child.view().visibility() != 8)))?;
            if visible { return Ok(flags & 2 != 0); }
        }
        Ok(flags & 1 != 0)
    }
    fn add_child_length(&self, height: i32, edges: [i32; 4]) {
        let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
        let length = fields.total_length;
        fields.total_length = length.max(length.wrapping_add(height).wrapping_add(edges[1]).wrapping_add(edges[3]));
        // The actual LinearLayout inherits getNextLocationOffset == 0.
    }
    pub(super) unsafe fn measure_vertical(&self, width_spec: i32, height_spec: i32,
        source: Option<&crate::native_view::ViewReadLoan<'_>>)
        -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).total_length = 0;
        let mut max_width = 0i32;
        let mut child_state = 0i32;
        let mut alternative_max_width = 0i32;
        let mut weighted_max_width = 0i32;
        let mut all_fill_parent = true;
        let mut total_weight = 0.0f32;
        let count = self.group.child_count();
        let width_mode = MeasureSpec::mode(width_spec);
        let height_mode = MeasureSpec::mode(height_spec);
        let mut match_width = false;
        let mut skipped_measure = false;
        let (baseline_index, use_largest) = {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            (fields.baseline_aligned_child_index, fields.use_largest_child)
        };
        let mut largest_height = i32::MIN;
        let mut consumed_excess = 0i32;
        let mut non_skipped = 0;
        for index in 0..count {
            self.group.with_measure_child(index, source, |child| {
                let Some(child) = child else {
                    // Actual inherited measureNullChild returns zero.
                    return Ok(());
                };
                if child.view().visibility() == 8 { return Ok(()); }
                non_skipped += 1;
                if self.has_divider_before_child_at_in_read(index, source)? {
                    let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                    fields.total_length = fields.total_length.wrapping_add(fields.divider_height);
                }
                let parameters = params_view(child.view())?;
                total_weight += parameters.linear_values().ok_or_else(|| unpaired("same LinearLayout weight field"))?.0;
                let excess = parameters.base().size().1 == 0 && parameters.linear_values().unwrap().0 > 0.0;
                if height_mode == MeasureSpec::EXACTLY && excess {
                    self.add_child_length(0, margins(parameters.as_ref())?);
                    skipped_measure = true;
                } else {
                    if excess { parameters.base().set_height(-2); }
                    let used_height = if total_weight == 0.0 { self.fields.lock().unwrap_or_else(|e| e.into_inner()).total_length } else { 0 };
                    self.group.measure_child_with_margins_in_read(child, width_spec, 0, height_spec, used_height)?;
                    let height = child.view().measured_height();
                    if excess {
                        parameters.base().set_height(0);
                        consumed_excess = consumed_excess.wrapping_add(height);
                    }
                    self.add_child_length(height, margins(parameters.as_ref())?);
                    if use_largest { largest_height = largest_height.max(height); }
                }
                if baseline_index >= 0 && baseline_index == (index as i32).wrapping_add(1) {
                    let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                    fields.baseline_child_top = fields.total_length;
                }
                if (index as i32) < baseline_index && parameters.linear_values().unwrap().0 > 0.0 {
                    return Err(native_throwable_sdk::runtime_exception_message(Some(&concat!(
                        "A child of LinearLayout with index less than mBaselineAlignedChildIndex has weight > 0, which ",
                        "won't work.  Either remove the weight, or don't set mBaselineAlignedChildIndex.")
                        .to_utf16_vec())));
                }
                let local_match = width_mode != MeasureSpec::EXACTLY && parameters.base().size().0 == -1;
                if local_match { match_width = true; }
                let edges = margins(parameters.as_ref())?;
                let margin = edges[0].wrapping_add(edges[2]);
                let measured = child.view().measured_width().wrapping_add(margin);
                max_width = max_width.max(measured);
                child_state |= child.view().measured_state();
                all_fill_parent &= parameters.base().size().0 == -1;
                let candidate = if local_match { margin } else { measured };
                if parameters.linear_values().unwrap().0 > 0.0 { weighted_max_width = weighted_max_width.max(candidate); }
                else { alternative_max_width = alternative_max_width.max(candidate); }
                // Actual inherited getChildrenSkipCount returns zero.
                Ok(())
            })?;
        }
        if non_skipped > 0 && self.has_divider_before_child_at_in_read(count, source)? {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            fields.total_length = fields.total_length.wrapping_add(fields.divider_height);
        }
        if use_largest && matches!(height_mode, MeasureSpec::AT_MOST | MeasureSpec::UNSPECIFIED) {
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).total_length = 0;
            for index in 0..count {
                self.group.with_measure_child(index, source, |child| {
                    let Some(child) = child else { return Ok(()); };
                    if child.view().visibility() == 8 { return Ok(()); }
                    let parameters = params_view(child.view())?;
                    self.add_child_length(largest_height, margins(parameters.as_ref())?);
                    Ok(())
                })?;
            }
        }
        let padding = self.group.view().padding();
        {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            fields.total_length = fields.total_length.wrapping_add(padding[1]).wrapping_add(padding[3]);
        }
        let height_size = self.fields.lock().unwrap_or_else(|e| e.into_inner()).total_length;
        let height_size = height_size.max(self.group.view().suggested_minimum_height()?);
        let height_state = resolve_size_and_state(height_size, height_spec, 0);
        let height_size = height_state & 0x00ff_ffff;
        let mut remaining = {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            height_size.wrapping_sub(fields.total_length)
                .wrapping_add(if fields.allow_inconsistent_measurement { 0 } else { consumed_excess })
        };
        let remeasure_weighted = COMPATIBILITY.lock().unwrap_or_else(|e| e.into_inner()).remeasure_weighted_children;
        if skipped_measure || ((remeasure_weighted || remaining != 0) && total_weight > 0.0) {
            let configured_weight = self.fields.lock().unwrap_or_else(|e| e.into_inner()).weight_sum;
            let mut remaining_weight = if configured_weight > 0.0 { configured_weight } else { total_weight };
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).total_length = 0;
            for index in 0..count {
                self.group.with_measure_child(index, source, |child| {
                    let Some(child) = child else { return Ok(()); };
                    if child.view().visibility() == 8 { return Ok(()); }
                    let parameters = params_view(child.view())?;
                    let weight = parameters.linear_values().unwrap().0;
                    if weight > 0.0 {
                        let share = (weight * remaining as f32 / remaining_weight) as i32;
                        remaining = remaining.wrapping_sub(share);
                        remaining_weight -= weight;
                        let (use_largest_now, inconsistent) = {
                            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                            (fields.use_largest_child, fields.allow_inconsistent_measurement)
                        };
                        let height = if use_largest_now && height_mode != MeasureSpec::EXACTLY { largest_height }
                            else if parameters.base().size().1 == 0 && (!inconsistent || height_mode == MeasureSpec::EXACTLY) { share }
                            else { child.view().measured_height().wrapping_add(share) };
                        let child_height = MeasureSpec::make(height.max(0), MeasureSpec::EXACTLY);
                        let padding = self.group.view().padding();
                        let edges = margins(parameters.as_ref())?;
                        let child_width = ViewGroup::child_measure_spec(width_spec,
                            padding[0].wrapping_add(padding[2]).wrapping_add(edges[0]).wrapping_add(edges[2]), parameters.base().size().0);
                        child.measure(child_width, child_height)?;
                        child_state |= child.view().measured_state() & ((0xff00_0000u32 as i32) >> 16);
                    }
                    let edges = margins(parameters.as_ref())?;
                    let margin = edges[0].wrapping_add(edges[2]);
                    let measured = child.view().measured_width().wrapping_add(margin);
                    max_width = max_width.max(measured);
                    let local_match = width_mode != MeasureSpec::EXACTLY && parameters.base().size().0 == -1;
                    alternative_max_width = alternative_max_width.max(if local_match { margin } else { measured });
                    all_fill_parent &= parameters.base().size().0 == -1;
                    self.add_child_length(child.view().measured_height(), margins(parameters.as_ref())?);
                    Ok(())
                })?;
            }
            let padding = self.group.view().padding();
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            fields.total_length = fields.total_length.wrapping_add(padding[1]).wrapping_add(padding[3]);
        } else {
            alternative_max_width = alternative_max_width.max(weighted_max_width);
            if use_largest && height_mode != MeasureSpec::EXACTLY {
                for index in 0..count {
                    self.group.with_measure_child(index, source, |child| {
                        let Some(child) = child else { return Ok(()); };
                        if child.view().visibility() == 8 { return Ok(()); }
                        let parameters = params_view(child.view())?;
                        if parameters.linear_values().unwrap().0 > 0.0 {
                            child.measure(MeasureSpec::make(child.view().measured_width(), MeasureSpec::EXACTLY),
                                MeasureSpec::make(largest_height, MeasureSpec::EXACTLY))?;
                        }
                        Ok(())
                    })?;
                }
            }
        }
        if !all_fill_parent && width_mode != MeasureSpec::EXACTLY { max_width = alternative_max_width; }
        let padding = self.group.view().padding();
        max_width = max_width.wrapping_add(padding[0]).wrapping_add(padding[2]);
        max_width = max_width.max(self.group.view().suggested_minimum_width()?);
        self.group.view().set_measured_dimension(self, resolve_size_and_state(max_width, width_spec, child_state), height_state)?;
        if match_width { self.force_uniform_width(count, height_spec, source)?; }
        Ok(())
    }
    unsafe fn force_uniform_width(&self, count: usize, height_spec: i32,
        source: Option<&crate::native_view::ViewReadLoan<'_>>) -> Result<(), CallbackFailure> {
        let uniform = MeasureSpec::make(self.group.view().measured_width(), MeasureSpec::EXACTLY);
        for index in 0..count {
            self.group.with_measure_child(index, source, |child| {
                let Some(child) = child else { return Ok(()); };
                if child.view().visibility() == 8 { return Ok(()); }
                let parameters = params_view(child.view())?;
                if parameters.base().size().0 == -1 {
                    let old_height = parameters.base().size().1;
                    parameters.base().set_height(child.view().measured_height());
                    self.group.measure_child_with_margins_in_read(child, uniform, 0, height_spec, 0)?;
                    parameters.base().set_height(old_height);
                }
                Ok(())
            })?;
        }
        Ok(())
    }
}
