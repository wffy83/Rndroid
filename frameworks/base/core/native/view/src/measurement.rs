// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original View measurement cache, flags and primitive MeasureSpec operations.
//! Optical adjustment uses the original same View/Drawable layout insets.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;

/// Original MeasureSpec's mode/size value, not an independent layout owner.
pub struct MeasureSpec;
impl MeasureSpec {
    /// Original unspecified MeasureSpec mode.
    pub const UNSPECIFIED: i32 = 0;
    /// Original exact-size MeasureSpec mode.
    pub const EXACTLY: i32 = 0x4000_0000;
    /// Original maximum-size MeasureSpec mode.
    pub const AT_MOST: i32 = i32::MIN;
    /// Extracts the original MeasureSpec mode bits.
    pub fn mode(spec: i32) -> i32 { spec & 0xc000_0000u32 as i32 }
    /// Extracts the original MeasureSpec size bits.
    pub fn size(spec: i32) -> i32 { spec & 0x3fff_ffff }
    /// Original makeMeasureSpec, including the class compatibility arithmetic.
    pub fn make(size: i32, mode: i32) -> i32 {
        if compatibility::use_broken_make_measure_spec() { size.wrapping_add(mode) }
        else { (size & 0x3fff_ffff) | (mode & 0xc000_0000u32 as i32) }
    }
    /// Original safeMakeMeasureSpec with the UNSPECIFIED compatibility gate.
    pub fn safe_make(size: i32, mode: i32) -> i32 {
        if compatibility::use_zero_unspecified_measure_spec() && mode == 0 { 0 }
        else { Self::make(size, mode) }
    }
    /// Original optical-bounds adjustment, including its negative-size log
    /// before clamping and unchanged UNSPECIFIED-size branch.
    pub fn adjust(spec: i32, delta: i32) -> Result<i32, CallbackFailure> {
        let mode = Self::mode(spec);
        let mut size = Self::size(spec);
        if mode == Self::UNSPECIFIED { return Ok(Self::make(size, mode)); }
        size = size.wrapping_add(delta);
        if size < 0 {
            let description = match mode {
                Self::EXACTLY => "EXACTLY".to_owned(),
                Self::AT_MOST => "AT_MOST".to_owned(),
                _ => mode.to_string(),
            };
            let message = format!("MeasureSpec.adjust: new size would be negative! ({size}) spec: MeasureSpec: {description} {} delta: {delta}",
                Self::size(spec)).to_utf16_vec();
            crate::native_log_output::error_nullable(crate::native_log_output::MAIN,
                Some(&"View".to_utf16_vec()), Some(&message))?;
            size = 0;
        }
        Ok(Self::make(size, mode))
    }
}
/// Original state-bit merge, including undefined modes' size default.
pub fn resolve_size_and_state(size: i32, measure_spec: i32, child_state: i32) -> i32 {
    let result = match MeasureSpec::mode(measure_spec) {
        MeasureSpec::AT_MOST if MeasureSpec::size(measure_spec) < size => MeasureSpec::size(measure_spec) | 0x0100_0000,
        MeasureSpec::EXACTLY => MeasureSpec::size(measure_spec),
        _ => size,
    };
    result | (child_state & 0xff00_0000u32 as i32)
}
pub(in crate::native_view) fn default_size(size: i32, spec: i32) -> i32 {
    match MeasureSpec::mode(spec) {
        MeasureSpec::EXACTLY | MeasureSpec::AT_MOST => MeasureSpec::size(spec), _ => size,
    }
}

impl View {
    #[inline(always)]
    fn layout_modes<T: ViewObject + ?Sized>(&self, receiver: &T) -> Result<(bool, bool), CallbackFailure> {
        self.layout_modes_shared(receiver.as_view_object())
    }
    #[inline(never)]
    fn layout_modes_shared(&self, receiver: &dyn ViewObject) -> Result<(bool, bool), CallbackFailure> {
        let optical = receiver.inherited_group().map_or(false, |group| group.is_layout_mode_optical());
        let parent_optical = match self.parent()?.and_then(|parent| parent.inherited_group()) {
            Some(group) => group.is_layout_mode_optical(), None => false,
        };
        Ok((optical, parent_optical))
    }
    /// Original final measure. Cache commit follows successful flags/onMeasure;
    /// neither callback failure nor ISE fabricates measurements or old specs.
    /// # Safety
    /// Same actual View/main owner and concrete widget/component/image.
    pub unsafe fn measure<T: ViewObject + ?Sized>(&self, receiver: &T, width_spec: i32, height_spec: i32)
        -> Result<(), CallbackFailure> {
        self.measure_in_read(receiver, width_spec, height_spec, None)
    }
    #[inline(always)]
    unsafe fn measure_in_read<T: ViewObject + ?Sized>(&self, receiver: &T,
        width_spec: i32, height_spec: i32, source: Option<&ViewReadLoan<'_>>)
        -> Result<(), CallbackFailure> {
        self.measure_in_read_shared(receiver.as_view_object(), width_spec, height_spec, source)
    }
    #[inline(never)]
    unsafe fn measure_in_read_shared(&self, receiver: &dyn ViewObject,
        mut width_spec: i32, mut height_spec: i32, source: Option<&ViewReadLoan<'_>>)
        -> Result<(), CallbackFailure> {
        let (optical, parent_optical) = self.layout_modes(receiver)?;
        if optical != parent_optical {
            let insets = self.get_optical_insets_for(receiver)?;
            let width = insets.left.wrapping_add(insets.right);
            let height = insets.top.wrapping_add(insets.bottom);
            width_spec = MeasureSpec::adjust(width_spec, if optical { width.wrapping_neg() } else { width })?;
            height_spec = MeasureSpec::adjust(height_spec, if optical { height.wrapping_neg() } else { height })?;
        }
        let key = (i64::from(width_spec) << 32) | i64::from(height_spec as u32);
        let (force_layout, spec_changed, matches_size) = {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            if fields.measure_cache.is_none() { fields.measure_cache = Some(crate::native_sparse_array::LongSparseLongArray::with_capacity(2)?); }
            (fields.private_flags & 0x1000 != 0,
                width_spec != fields.old_width_measure_spec || height_spec != fields.old_height_measure_spec,
                fields.measured_width & 0x00ff_ffff == MeasureSpec::size(width_spec)
                    && fields.measured_height & 0x00ff_ffff == MeasureSpec::size(height_spec))
        };
        let exactly = MeasureSpec::mode(width_spec) == MeasureSpec::EXACTLY && MeasureSpec::mode(height_spec) == MeasureSpec::EXACTLY;
        let needs_layout = spec_changed && (compatibility::always_remeasure_exactly() || !exactly || !matches_size);
        if force_layout || needs_layout {
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags &= !0x800;
            receiver.resolve_rtl_properties_if_needed(source)?;
            let cache_index = if force_layout { -1 } else {
                self.fields.lock().unwrap_or_else(|e| e.into_inner()).measure_cache.as_ref()
                    .expect("original cache assigned").index_of_key(key)?
            };
            if cache_index < 0 || compatibility::ignore_measure_cache() {
                self.traversal_trace_begin(traversal_tracing::Section::Measure)?;
                match source {
                    Some(source) => receiver.on_measure_in_read(width_spec, height_spec, source)?,
                    None => receiver.on_measure(width_spec, height_spec)?,
                }
                self.traversal_trace_end();
                self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags3 &= !8;
            } else {
                let value = self.fields.lock().unwrap_or_else(|e| e.into_inner()).measure_cache.as_ref()
                    .expect("original cache assigned").value_at(cache_index)?;
                self.set_measured_dimension_raw((value >> 32) as i32, value as i32);
                self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags3 |= 8;
            }
            if self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags & 0x800 == 0 {
                let mut message = format!("View with id {}: ", self.id()).to_utf16_vec();
                message.extend_from_slice(&self.class_name);
                message.extend("#onMeasure() did not set the measured dimension by calling setMeasuredDimension()".encode_utf16());
                return Err(native_throwable_sdk::illegal_state_message(Some(&message)));
            }
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags |= 0x2000;
        }
        let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
        fields.old_width_measure_spec = width_spec;
        fields.old_height_measure_spec = height_spec;
        let value = (i64::from(fields.measured_width) << 32) | i64::from(fields.measured_height as u32);
        fields.measure_cache.as_mut().expect("original cache assigned").put(key, value)?;
        Ok(())
    }
    pub(super) unsafe fn on_measure_super<T: ViewObject + ?Sized>(&self, receiver: &T, width_spec: i32, height_spec: i32)
        -> Result<(), CallbackFailure> {
        let width = default_size(self.suggested_minimum_width()?, width_spec);
        let height = default_size(self.suggested_minimum_height()?, height_spec);
        self.set_measured_dimension(receiver, width, height)
    }
    /// Returns the original maximum of this View's minimum and its same background's minimum width.
    /// # Safety
    /// Invoke on this View/background's owning hierarchy/consumer thread. Retain
    /// the concrete View, same Drawable and component/code lease through the
    /// virtual intrinsic/minimum getter and any returned original failure release.
    pub unsafe fn suggested_minimum_width(&self) -> Result<i32, CallbackFailure> {
        let background = self.background();
        let minimum = self.fields.lock().unwrap_or_else(|e| e.into_inner()).minimum_width;
        // The caller supplies the owning-thread contract; this same background
        // Arc covers the unique allocation while with_drawable releases its guard.
        match background { None => Ok(minimum), Some(background) => Ok(minimum.max(
            construction::with_drawable(&background, |drawable| drawable.minimum_width())?)) }
    }
    /// Returns the original maximum of this View's minimum and its same background's minimum height.
    /// # Safety
    /// Invoke on this View/background's owning hierarchy/consumer thread. Retain
    /// the concrete View, same Drawable and component/code lease through the
    /// virtual intrinsic/minimum getter and any returned original failure release.
    pub unsafe fn suggested_minimum_height(&self) -> Result<i32, CallbackFailure> {
        let background = self.background();
        let minimum = self.fields.lock().unwrap_or_else(|e| e.into_inner()).minimum_height;
        // Preserve the same owned background through the borrow and callback;
        // the caller, not the Arc, supplies the original owning-thread contract.
        match background { None => Ok(minimum), Some(background) => Ok(minimum.max(
            construction::with_drawable(&background, |drawable| drawable.minimum_height())?)) }
    }
    /// Commits original measured dimensions after the optical inset adjustment.
    #[inline(always)]
    pub fn set_measured_dimension<T: ViewObject + ?Sized>(&self, receiver: &T, width: i32, height: i32)
        -> Result<(), CallbackFailure> {
        self.set_measured_dimension_shared(receiver.as_view_object(), width, height)
    }
    #[inline(never)]
    fn set_measured_dimension_shared(&self, receiver: &dyn ViewObject, mut width: i32, mut height: i32)
        -> Result<(), CallbackFailure> {
        let (optical, parent_optical) = self.layout_modes(receiver)?;
        if optical != parent_optical {
            let insets = self.get_optical_insets_for(receiver)?;
            let horizontal = insets.left.wrapping_add(insets.right);
            let vertical = insets.top.wrapping_add(insets.bottom);
            width = width.wrapping_add(if optical { horizontal } else { horizontal.wrapping_neg() });
            height = height.wrapping_add(if optical { vertical } else { vertical.wrapping_neg() });
        }
        self.set_measured_dimension_raw(width, height);
        Ok(())
    }
    fn set_measured_dimension_raw(&self, width: i32, height: i32) {
        let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
        fields.measured_width = width;
        fields.measured_height = height;
        fields.private_flags |= 0x800;
    }
    /// Reads measured width without its original state bits.
    pub fn measured_width(&self) -> i32 { self.fields.lock().unwrap_or_else(|e| e.into_inner()).measured_width & 0x00ff_ffff }
    /// Original getMeasuredWidthAndState, preserving the TOO_SMALL state bit
    /// used by the Root's preferred and intermediate dialog-width attempts.
    pub fn measured_width_and_state(&self) -> i32 {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).measured_width
    }
    /// Reads measured height without its original state bits.
    pub fn measured_height(&self) -> i32 { self.fields.lock().unwrap_or_else(|e| e.into_inner()).measured_height & 0x00ff_ffff }
    /// Combines the original width and height measurement state bits.
    pub fn measured_state(&self) -> i32 {
        let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
        (fields.measured_width & 0xff00_0000u32 as i32)
            | ((fields.measured_height >> 16) & ((0xff00_0000u32 as i32) >> 16))
    }
}
impl ViewGroup {
    /// Original getChildMeasureSpec, including negative padding's wrapping
    /// arithmetic, undefined dimensions and the shared unspecified-size gate.
    pub fn child_measure_spec(spec: i32, padding: i32, dimension: i32) -> i32 {
        let size = MeasureSpec::size(spec).wrapping_sub(padding).max(0);
        let (result_size, result_mode) = match (MeasureSpec::mode(spec), dimension) {
            (_, dimension) if dimension >= 0 && matches!(MeasureSpec::mode(spec),
                MeasureSpec::EXACTLY | MeasureSpec::AT_MOST | MeasureSpec::UNSPECIFIED) => (dimension, MeasureSpec::EXACTLY),
            (MeasureSpec::EXACTLY, -1) => (size, MeasureSpec::EXACTLY),
            (MeasureSpec::EXACTLY | MeasureSpec::AT_MOST, -2) | (MeasureSpec::AT_MOST, -1) => (size, MeasureSpec::AT_MOST),
            (MeasureSpec::UNSPECIFIED, -1 | -2) => (if compatibility::use_zero_unspecified_measure_spec() { 0 } else { size }, 0),
            _ => (0, 0),
        };
        MeasureSpec::make(result_size, result_mode)
    }
    /// Original inherited margin-based measurement; child callback occurs only
    /// after all same LayoutParams and parent fields have been read.
    /// # Safety
    /// Same actual hierarchy/main owner and complete child/component source.
    pub unsafe fn measure_child_with_margins(&self, child: &ViewReference,
        width_spec: i32, width_used: i32, height_spec: i32, height_used: i32)
        -> Result<(), CallbackFailure> {
        let (width, height, _params) = self.margin_child_specs(child.view(), width_spec, width_used, height_spec, height_used)?;
        child.measure(width, height)
    }
    /// Same original margin arithmetic for the selected synchronous native owner.
    /// # Safety
    /// Same main hierarchy; the child issuer is held across release RETURN.
    pub unsafe fn measure_child_with_margins_in_read(&self, child: &ViewReadLoan<'_>,
        width_spec: i32, width_used: i32, height_spec: i32, height_used: i32)
        -> Result<(), CallbackFailure> {
        let (width, height, _params) = self.margin_child_specs(child.view(), width_spec, width_used, height_spec, height_used)?;
        child.measure(width, height)
    }
    fn margin_child_specs(&self, child: &View, width_spec: i32, width_used: i32,
        height_spec: i32, height_used: i32) -> Result<(i32, i32, ViewLayoutParamsReference), CallbackFailure> {
        let original_params = child.layout_params().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let params = original_params.group_parameters().ok_or_else(|| construction::unpaired("Window parameters in margin child measure"))?;
        let margins = params.margin_fields().ok_or_else(|| construction::unpaired("non-margin parameters in margin child measure"))?;
        let padding = self.view.padding();
        let edges = margins.margins();
        let dimensions = params.base().size();
        let width = Self::child_measure_spec(width_spec,
            padding[0].wrapping_add(padding[2]).wrapping_add(edges[0]).wrapping_add(edges[2]).wrapping_add(width_used), dimensions.0);
        let padding = self.view.padding();
        let edges = margins.margins();
        let dimensions = params.base().size();
        let height = Self::child_measure_spec(height_spec,
            padding[1].wrapping_add(padding[3]).wrapping_add(edges[1]).wrapping_add(edges[3]).wrapping_add(height_used), dimensions.1);
        Ok((width, height, original_params))
    }
}
impl ViewReference {
    /// Same final View.measure dispatching to this allocation's real override.
    /// # Safety
    /// Same original main hierarchy/component/image and actual child identity.
    pub unsafe fn measure(&self, width_spec: i32, height_spec: i32) -> Result<(), CallbackFailure> {
        self.with_measure_loan(|source| source.measure(width_spec, height_spec))
    }
    /// Admit only this already independent API/SDK receiver to a synchronous
    /// native superclass call. A child loan never invokes this Full entry.
    /// # Safety
    /// Original main owner; the closure cannot let the loan escape or store it.
    pub unsafe fn with_measure_loan<R>(&self,
        call: impl FnOnce(&ViewReadLoan<'_>) -> Result<R, CallbackFailure>)
        -> Result<R, CallbackFailure> {
        self.with_read(call)
    }
}
impl ViewReadLoan<'_> {
    /// Same final View.measure, retaining this loan's actual derived receiver
    /// and issuer instead of routing it through the independent Full API.
    /// # Safety
    /// Same UI owner, complete old pair/outer source through CF/RETURN.
    pub unsafe fn measure(&self, width_spec: i32, height_spec: i32) -> Result<(), CallbackFailure> {
        self.receiver.receiver.view.measure_in_read(self.receiver.allocation()?.as_ref(),
            width_spec, height_spec, Some(self))
    }
}
