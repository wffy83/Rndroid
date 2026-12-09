// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/FrameLayout.java
// Copyright (C) 2006 The Android Open Source Project

//! Original FrameLayout.onMeasure over its actual shared children and params.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use crate::native_view::{MeasureSpec, resolve_size_and_state};

fn unpaired(value: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, value))
}
pub(super) fn frame_params(child: &ViewReference) -> Result<Arc<dyn crate::native_view::LayoutParamsObject>, CallbackFailure> {
    frame_params_view(child.view())
}
fn frame_params_view(child: &View) -> Result<Arc<dyn crate::native_view::LayoutParamsObject>, CallbackFailure> {
    let params = child.layout_params().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let params = params.group_parameters().cloned().ok_or_else(|| unpaired("Window params as FrameLayout child params"))?;
    if !params.is_frame_layout() { return Err(unpaired("non-FrameLayout parameters in FrameLayout measurement")); }
    Ok(params)
}
pub(super) fn margins(params: &dyn crate::native_view::LayoutParamsObject) -> Result<[i32; 4], CallbackFailure> {
    Ok(params.margin_fields().ok_or_else(|| unpaired("FrameLayout same margin superclass projection"))?.margins())
}
impl FrameLayout {
    /// Original four private getPadding*WithForeground helpers.
    pub(super) fn padding_with_foreground(&self) -> [i32; 4] {
        let padding = self.view().padding();
        let foreground = self.fields.lock().unwrap_or_else(|e| e.into_inner()).foreground_padding;
        if self.view().is_foreground_inside_padding() {
            std::array::from_fn(|index| padding[index].max(foreground[index]))
        } else { std::array::from_fn(|index| padding[index].wrapping_add(foreground[index])) }
    }
    /// Original explicit superclass measurement, retaining Decor's actual
    /// receiver for the final optical-mode query instead of replacing it with
    /// the privately contained FrameLayout constructor projection.
    /// # Safety
    /// Same main hierarchy/component and every live child's actual source.
    pub unsafe fn on_measure_super<T: ViewObject + ?Sized>(&self, receiver: &T,
        width_spec: i32, height_spec: i32) -> Result<(), CallbackFailure> {
        self.on_measure_super_in_read(receiver, width_spec, height_spec, None)
    }
    /// Same original algorithm, borrowing only the actual current receiver's
    /// synchronous child reads. API, fields and unmatched paths retain Full.
    /// # Safety
    /// Same UI owner and exact receiver/source through callbacks and CF RETURN.
    #[inline(always)]
    pub unsafe fn on_measure_super_in_read<T: ViewObject + ?Sized>(&self, receiver: &T,
        width_spec: i32, height_spec: i32, source: Option<&crate::native_view::ViewReadLoan<'_>>)
        -> Result<(), CallbackFailure> {
        self.on_measure_super_in_read_shared(receiver.as_view_object(), width_spec, height_spec, source)
    }
    #[inline(never)]
    unsafe fn on_measure_super_in_read_shared(&self, receiver: &dyn ViewObject,
        width_spec: i32, height_spec: i32, source: Option<&crate::native_view::ViewReadLoan<'_>>)
        -> Result<(), CallbackFailure> {
        let count = self.group().child_count();
        let measure_match_parent = MeasureSpec::mode(width_spec) != MeasureSpec::EXACTLY
            || MeasureSpec::mode(height_spec) != MeasureSpec::EXACTLY;
        self.clear_match_parent_children();
        let mut max_height = 0i32;
        let mut max_width = 0i32;
        let mut child_state = 0;
        for index in 0..count {
            self.group().with_measure_child(index, source, |child| {
            let child = child.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if self.fields.lock().unwrap_or_else(|e| e.into_inner()).measure_all_children || child.view().visibility() != 8 {
                receiver.measure_child_with_margins_in_read(child, [width_spec, height_spec], [0, 0])?;
                let params = frame_params_view(child.view())?;
                let edges = margins(params.as_ref())?;
                max_width = max_width.max(child.view().measured_width().wrapping_add(edges[0]).wrapping_add(edges[2]));
                let edges = margins(params.as_ref())?;
                max_height = max_height.max(child.view().measured_height().wrapping_add(edges[1]).wrapping_add(edges[3]));
                child_state |= child.view().measured_state();
                if measure_match_parent && (params.base().size().0 == -1 || params.base().size().1 == -1) {
                    let full = child.rooted()?;
                    self.add_match_parent_child(full.inward_binding())?;
                }
            }
            Ok(())
            })?;
        }
        let padding = self.padding_with_foreground();
        max_width = max_width.wrapping_add(padding[0].wrapping_add(padding[2]));
        let padding = self.padding_with_foreground();
        max_height = max_height.wrapping_add(padding[1].wrapping_add(padding[3]));
        max_height = max_height.max(self.view().suggested_minimum_height()?);
        max_width = max_width.max(self.view().suggested_minimum_width()?);
        if let Some(foreground) = self.view().foreground() {
            let handle = foreground.lock().unwrap_or_else(|e| e.into_inner()).as_native_handle();
            max_height = max_height.max(crate::native_graphics_drawable::borrow_instance(handle).minimum_height()?);
            max_width = max_width.max(crate::native_graphics_drawable::borrow_instance(handle).minimum_width()?);
        }
        self.view().set_measured_dimension(receiver,
            resolve_size_and_state(max_width, width_spec, child_state),
            resolve_size_and_state(max_height, height_spec, child_state.wrapping_shl(16)))?;
        let count = self.fields.lock().unwrap_or_else(|e| e.into_inner()).match_parent_children.len();
        if count > 1 {
            for index in 0..count {
                let child = {
                    let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                    fields.match_parent_children.get(index).cloned().ok_or(fields.match_parent_children.len())
                };
                let child = child.map_err(|size| native_throwable_sdk::index_out_of_bounds_message(Some(
                    &format!("Index {index} out of bounds for length {size}").to_utf16_vec())))?;
                let child = child.rooted()?;
                let measured = (|| {
                let params = frame_params(&child)?;
                let child_width = if params.base().size().0 == -1 {
                    let padding = self.padding_with_foreground();
                    let edges = margins(params.as_ref())?;
                    let width = self.view().measured_width().wrapping_sub(padding[0]).wrapping_sub(padding[2])
                        .wrapping_sub(edges[0]).wrapping_sub(edges[2]).max(0);
                    MeasureSpec::make(width, MeasureSpec::EXACTLY)
                } else {
                    let padding = self.padding_with_foreground();
                    let edges = margins(params.as_ref())?;
                    ViewGroup::child_measure_spec(width_spec,
                        padding[0].wrapping_add(padding[2]).wrapping_add(edges[0]).wrapping_add(edges[2]), params.base().size().0)
                };
                let child_height = if params.base().size().1 == -1 {
                    let padding = self.padding_with_foreground();
                    let edges = margins(params.as_ref())?;
                    let height = self.view().measured_height().wrapping_sub(padding[1]).wrapping_sub(padding[3])
                        .wrapping_sub(edges[1]).wrapping_sub(edges[3]).max(0);
                    MeasureSpec::make(height, MeasureSpec::EXACTLY)
                } else {
                    let padding = self.padding_with_foreground();
                    let edges = margins(params.as_ref())?;
                    ViewGroup::child_measure_spec(height_spec,
                        padding[1].wrapping_add(padding[3]).wrapping_add(edges[1]).wrapping_add(edges[3]), params.base().size().1)
                };
                child.measure(child_width, child_height)
                })();
                match measured {
                    Ok(()) => drop(child),
                    Err(failure) => return Err(failure),
                }
            }
        }
        Ok(())
    }
}
