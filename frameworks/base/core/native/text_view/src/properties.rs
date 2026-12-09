// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/TextView.java
// Copyright (C) 2006 The Android Open Source Project

//! Original TextView height/width constraints and layout-invalidating properties.
//! These are TextView fields, not View's separate suggested-minimum dimensions.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use super::{measurement::Boring, unpaired, TextView};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

// Original LINES/EMS and PIXELS values. The API accepts negative values too;
// constructor fallbacks of -1 must not acquire a new validation error.
const LINES: i32 = 1;
const PIXELS: i32 = 2;

macro_rules! constraint {
    ($set:ident, $get:ident, $value:ident, $mode:ident, $kind:expr) => {
        /// Original TextView constraint setter, including unconditional request/invalidate.
        pub fn $set(&self, value: i32) -> Result<(), CallbackFailure> {
            {
                let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                fields.$value = value;
                fields.$mode = $kind;
            }
            self.view.request_layout()?;
            self.view.invalidate()
        }
        /// Original getter: -1 when the other dimensional mode was selected.
        pub fn $get(&self) -> i32 {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            if fields.$mode == $kind { fields.$value } else { -1 }
        }
    };
}

impl TextView {
    /// Original public setSingleLine(boolean)'s selected noneditable path.
    /// Editor/Editable is not silently treated as this actual label TextView.
    /// # Safety
    /// Same main hierarchy/source through all original transformation callbacks.
    pub unsafe fn set_single_line(&self,value:bool,read:&crate::native_view::ViewReadLoan<'_>)->Result<(),CallbackFailure>{
        // setInputTypeSingleLine precedes mSingleLine and every constraint.
        if let Some(editor)=self.editor(){editor.set_input_type_single_line(value);}
        self.apply_single_line(value,true,true,true,read)
    }
    pub(super) unsafe fn apply_single_line(&self,value:bool,apply_transformation:bool,
        change_max_lines:bool,change_max_length:bool,read:&crate::native_view::ViewReadLoan<'_>)->Result<(),CallbackFailure>{
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).single_line=value;
        if value{
            self.set_lines(1)?;self.set_horizontally_scrolling(true)?;
            if apply_transformation{self.set_transformation_method(Some(crate::native_text_method::Transformation::new(
                crate::native_text_method::SingleLineTransformationMethod::get_instance())),read)?;}
        }else{
            if change_max_lines{self.set_max_lines(i32::MAX)?;}
            self.set_horizontally_scrolling(false)?;
            if apply_transformation{self.set_transformation_method(None,read)?;}
        }
        if !change_max_length{return Ok(());}
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).buffer_type!=2{return Ok(());}
        let previous = self.read_fields(|fields|fields.filters.clone());
        if value{
            if previous.iter().flatten().any(|filter|filter.length_filter_maximum().is_some()){return Ok(());}
            let filter={
                let mut fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.single_line_length_filter.get_or_insert_with(||
                    Arc::new(crate::native_editable::filters::LengthFilter::new(5000))).clone()
            };
            let mut next=Vec::new();
            next.try_reserve_exact(previous.len().checked_add(1).ok_or_else(native_throwable_sdk::out_of_memory_failure)?)
                .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
            next.extend(previous.iter().cloned());next.push(Some(filter));
            self.set_filters(Some(Arc::from(next.into_boxed_slice())),read)?;
            self.set_current_text_value(read)
        }else{
            if previous.is_empty(){return Ok(());}
            let filter=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).single_line_length_filter.clone();
            let Some(filter)=filter else{return Ok(());};
            let Some(index)=previous.iter().position(|entry|entry.as_ref().map_or(false,|entry|
                std::ptr::eq(Arc::as_ptr(entry).cast::<()>(),Arc::as_ptr(&filter).cast::<()>())))
                else{return Ok(());};
            // Original single-filter early return deliberately retains the field.
            if previous.len()==1{return self.set_filters(Some(super::filters::no_filters()),read);}
            let mut next=Vec::new();next.try_reserve_exact(previous.len()-1)
                .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
            next.extend(previous[..index].iter().cloned());next.extend(previous[index+1..].iter().cloned());
            self.set_filters(Some(Arc::from(next.into_boxed_slice())),read)?;
            let retired=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).single_line_length_filter.take();
            drop(retired);Ok(())
        }
    }
    /// Original virtual setTextColor(int), not a second text-color cache.
    pub fn set_text_color(&self,color:u32,read:&crate::native_view::ViewReadLoan<'_>)->Result<(),CallbackFailure>{
        if let Some(result)=self.view.application_class().and_then(|class|unsafe{
            class.set_text_color(&self.view,color)}){return result;}
        self.set_text_color_list_super(Some(native_color_state_list_client::ColorStateList::value_of(color)),read)
    }
    /// Original nullable ColorStateList overload; the declaring override gets
    /// the actual argument before the TextView superclass's own null check.
    pub fn set_text_color_list(&self,color:Option<native_color_state_list_client::ColorStateList>,read:&crate::native_view::ViewReadLoan<'_>)
        ->Result<(),CallbackFailure>{
        if let Some(result)=self.view.application_class().and_then(|class|unsafe{
            class.set_text_color_list(&self.view,color.as_ref())}){return result;}
        self.set_text_color_list_super(color,read)
    }
    pub(super) fn set_text_color_list_super(&self,color:Option<native_color_state_list_client::ColorStateList>,read:&crate::native_view::ViewReadLoan<'_>)
        ->Result<(),CallbackFailure>{
        let color=color.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let old=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).text_color.replace(color);
        drop(old);self.update_text_colors(Some(read))
    }
    /// Original setTextSize(unit,size), using the same Resources metrics object
    /// for every unit, including the shared nonlinear SP conversion.
    /// # Safety
    /// Same original TextView/Paint/layout owner and full Context/source.
    pub unsafe fn set_text_size(&self,unit:i32,size:f32)->Result<(),CallbackFailure>{
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).auto_size_type!=0{return Ok(());}
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).text_size_unit=unit;
        let resources=match self.view.context(){Some(context)=>context.view_resources()?,
            None=>Some(native_system_resources_client::Resources::system())}
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let metrics=crate::native_system_resources::display_metrics_for_resources(&resources)
            .map_err(super::resource_failure)?;
        let size=crate::native_typed_value_owner::apply_dimension(unit as u32,size,&metrics);
        self.set_raw_text_size(size,true)
    }
    /// Original user-scale flag commits before changing the SAME Paint. NaN
    /// follows Java !=; equal values leave the user flag untouched.
    /// # Safety
    /// Same original serialized text/Paint/hierarchy callback owner.
    pub unsafe fn set_text_scale_x(&self, size: f32) -> Result<(), CallbackFailure> {
        let paint = self.text_paint();
        let previous = {
            let paint = paint.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            crate::native_graphics_paint::text_scale_x(paint.paint.as_borrowed_native_handle())
        };
        if size != previous {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).user_text_scale_x = true;
            paint.lock().unwrap_or_else(std::sync::PoisonError::into_inner).paint.set_text_scale_x(size);
            self.relayout_existing_layout()?;
        }
        Ok(())
    }
    /// Original nullable singleton enum assignment and normal invalidation.
    /// # Safety
    /// Same original serialized hierarchy and actual layout sources.
    pub unsafe fn set_ellipsize(&self, method: Option<crate::native_spannable::TruncateAt>) -> Result<(), CallbackFailure> {
        use crate::native_spannable::TruncateAt;
        let value = method.map(|method| match method { TruncateAt::Start => 1, TruncateAt::Middle => 2,
            TruncateAt::End => 3, TruncateAt::Marquee => 4, TruncateAt::EndSmall => 5 });
        let changed = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.ellipsize == value { false } else { fields.ellipsize = value; true }
        };
        if changed { self.relayout_existing_layout()?; }
        Ok(())
    }
    pub(super) unsafe fn auto_size_text(&self) -> Result<(), CallbackFailure> {
        if !self.parent_methods.supports_auto_size() { return Ok(()); }
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).auto_size_type != 0 {
            return Err(unpaired("TextView same autoSizeText positive configuration"));
        }
        Ok(())
    }
    pub(super) fn layout_dimension(&self, width: bool) -> Result<i32, CallbackFailure> {
        let params = self.view.layout_params().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(match params {
            crate::native_view::ViewLayoutParamsReference::Group(params) => {
                let size = params.base().size(); if width { size.0 } else { size.1 }
            }
            crate::native_view::ViewLayoutParamsReference::Window(params) => {
                let params = params.attributes();
                if width { params.width.load(std::sync::atomic::Ordering::Relaxed) }
                else { params.height.load(std::sync::atomic::Ordering::Relaxed) }
            }
        })
    }
    pub(super) unsafe fn check_for_relayout(&self) -> Result<(), CallbackFailure> {
        self.view.reference()?.with_read(|read| self.check_for_relayout_in_read(read))
    }
    unsafe fn check_for_relayout_in_read(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let fixed_width = if self.layout_dimension(true)? != -2 { true } else {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            fields.max_width_mode == fields.min_width_mode && fields.max_width == fields.min_width
        };
        let hint_ready = {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            fields.hint.is_none() || fields.hint_layout.is_some()
        };
        let can_reuse = if fixed_width && hint_ready {
            let bounds = self.view.bounds();
            bounds[2].wrapping_sub(bounds[0]).wrapping_sub(self.compound_padding()?[0])
                .wrapping_sub(self.compound_padding()?[2]) > 0
        } else { false };
        if can_reuse {
            let layout = self.read_fields(|fields| fields.layout.clone());
            let layout = layout.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let old_height = layout.height()?;
            let layout = self.fields.lock().unwrap_or_else(|e| e.into_inner()).layout.clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let width = layout.width();
            let hint = self.fields.lock().unwrap_or_else(|e| e.into_inner()).hint_layout.clone();
            let hint_width = hint.map_or(0, |hint| hint.width());
            let bounds = self.view.bounds();
            let ellipsis_width = bounds[2].wrapping_sub(bounds[0]).wrapping_sub(self.compound_padding()?[0])
                .wrapping_sub(self.compound_padding()?[2]);
            self.make_new_layout([width, hint_width, ellipsis_width], [Boring::Unknown, Boring::Unknown], false, read)?;
            if self.fields.lock().unwrap_or_else(|e| e.into_inner()).ellipsize != Some(4) {
                if self.layout_dimension(false)? != -2 && self.layout_dimension(false)? != -1 {
                    self.auto_size_text()?; self.view.invalidate()?; return Ok(());
                }
                let layout = self.read_fields(|fields| fields.layout.clone());
                let layout = layout.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if layout.height()? == old_height {
                    let hint = self.read_fields(|fields| fields.hint_layout.clone());
                    if match hint { None => true, Some(hint) => hint.height()? == old_height } {
                        self.auto_size_text()?; self.view.invalidate()?; return Ok(());
                    }
                }
            }
            self.view.request_layout()?;
            self.view.invalidate()
        } else {
            self.null_layouts()?;
            self.view.request_layout()?;
            self.view.invalidate()
        }
    }
    /// Original nullLayouts/requestLayout/invalidate sequence, with no Paint or
    /// field lock covering hierarchy or Editor callbacks.
    /// # Safety
    /// Same serialized hierarchy and original component/source lifetime.
    pub(super) unsafe fn relayout_existing_layout(&self) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).layout.is_some() {
            self.null_layouts()?;
            self.view.request_layout()?;
            self.view.invalidate()?;
        }
        Ok(())
    }
    /// Original setRawTextSize, including native write before line-height/layout work.
    /// # Safety
    /// Same original hierarchy through property and Editor callbacks.
    pub unsafe fn set_raw_text_size(&self, size: f32, should_request_layout: bool) -> Result<(), CallbackFailure> {
        {
            let paint = self.text_paint();
            let mut paint = paint.lock().unwrap_or_else(|e| e.into_inner());
            if size == paint.paint.text_size() { return Ok(()); }
            paint.paint.set_text_size(size);
        }
        let line_height = self.fields.lock().unwrap_or_else(|e| e.into_inner()).line_height_complex_dimension;
        if line_height != 0 && line_height & 0xf == 2 {
            self.set_line_height(2,
                native_framework_resources::typed_value::complex_to_float(line_height))?;
        }
        if should_request_layout && self.fields.lock().unwrap_or_else(|e| e.into_inner()).layout.is_some() {
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).needs_auto_size_text = false;
            self.null_layouts()?;
            self.view.request_layout()?;
            self.view.invalidate()?;
        }
        Ok(())
    }
    /// Original locale setter commits mLocalesChanged before Paint's real validation.
    /// # Safety
    /// Same hierarchy through layout/Editor/source callbacks.
    pub unsafe fn set_text_locales(&self, locales: Option<native_locale_list_client::LocaleList>)
        -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).locales_changed = true;
        {
            let paint = self.text_paint();
            let mut paint = paint.lock().unwrap_or_else(|e| e.into_inner());
            crate::native_graphics_paint::set_text_locales(paint.paint.as_native_handle(), locales)?;
        }
        self.relayout_existing_layout()
    }
    /// Original TextView elegant-height property, not a separate metric cache.
    /// # Safety
    /// Same original hierarchy through layout/Editor callbacks.
    pub unsafe fn set_elegant_text_height(&self, elegant: bool) -> Result<(), CallbackFailure> {
        {
            let paint = self.text_paint();
            let mut paint = paint.lock().unwrap_or_else(|e| e.into_inner());
            if elegant == crate::native_graphics_paint::elegant_text_height(paint.paint.as_borrowed_native_handle()) { return Ok(()); }
            crate::native_graphics_paint::set_elegant_text_height(paint.paint.as_native_handle(), elegant);
        }
        self.relayout_existing_layout()
    }
    /// Original same-process Compatibility callback; no Binder/UID-query substitution.
    /// # Safety
    /// Same original hierarchy and original process compatibility state.
    pub unsafe fn set_fallback_line_spacing(&self, enabled: bool) -> Result<(), CallbackFailure> {
        let strategy = if !enabled { 0 }
            else if native_compatibility_client::is_change_enabled(210_923_482) { 2 } else { 1 };
        {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            if fields.use_fallback_line_spacing == strategy { return Ok(()); }
            fields.use_fallback_line_spacing = strategy;
        }
        self.relayout_existing_layout()
    }
    /// Original letter-spacing setter on the same Paint.
    /// # Safety
    /// Same original hierarchy through layout/Editor callbacks.
    pub unsafe fn set_letter_spacing(&self, spacing: f32) -> Result<(), CallbackFailure> {
        {
            let paint = self.text_paint();
            let mut paint = paint.lock().unwrap_or_else(|e| e.into_inner());
            if spacing == crate::native_graphics_paint::letter_spacing(paint.paint.as_borrowed_native_handle()) { return Ok(()); }
            crate::native_graphics_paint::set_letter_spacing(paint.paint.as_native_handle(), spacing);
        }
        self.relayout_existing_layout()
    }
    /// Original feature String reference comparison, distinct from Paint's later content check.
    /// # Safety
    /// Same original hierarchy and exclusively borrowed TextPaint through setter.
    pub unsafe fn set_font_feature_settings(&self, settings: Option<Arc<Vec<u16>>>) -> Result<(), CallbackFailure> {
        {
            let paint = self.text_paint();
            let mut paint = paint.lock().unwrap_or_else(|e| e.into_inner());
            let previous = crate::native_graphics_paint::font_feature_settings_value(paint.paint.as_borrowed_native_handle());
            if same_string(&previous, &settings) { return Ok(()); }
            crate::native_graphics_paint::set_font_feature_settings(paint.paint.as_native_handle(), settings)?;
        }
        self.relayout_existing_layout()
    }
    /// Original variation setter returns true for identical or equal String values.
    /// # Safety
    /// Same original hierarchy and exclusively borrowed TextPaint through setter.
    pub unsafe fn set_font_variation_settings(&self, settings: Option<Arc<Vec<u16>>>) -> Result<bool, CallbackFailure> {
        let effective = {
            let paint = self.text_paint();
            let mut paint = paint.lock().unwrap_or_else(|e| e.into_inner());
            let previous = crate::native_graphics_paint::font_variation_settings_value(paint.paint.as_borrowed_native_handle());
            if same_string(&previous, &settings) || settings.as_ref().map_or(false, |value|
                previous.as_ref().map_or(false, |previous| value.as_slice() == previous.as_slice())) { return Ok(true); }
            crate::native_graphics_paint::set_font_variation_settings(paint.paint.as_native_handle(), settings)?
        };
        if effective { self.relayout_existing_layout()?; }
        Ok(effective)
    }
    /// Original shadow setter, with Paint prefix and TextView fields before Editor invalidation.
    /// # Safety
    /// Same original hierarchy/Editor/Canvas owner and actual component/source.
    pub unsafe fn set_shadow_layer(&self, radius: f32, dx: f32, dy: f32, color: u32) -> Result<(), CallbackFailure> {
        {
            let paint = self.text_paint();
            let mut paint = paint.lock().unwrap_or_else(|e| e.into_inner());
            crate::native_graphics_paint::set_shadow_layer(paint.paint.as_native_handle(),
                crate::native_graphics_paint::ShadowLayer { radius, dx, dy, color: u64::from(color) << 32 })?;
        }
        let editor = {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            fields.shadow_radius = radius;
            fields.shadow_dx = dx;
            fields.shadow_dy = dy;
            fields.shadow_color = color;
            fields.editor.clone()
        };
        if let Some(editor) = editor {
            editor.invalidate_text_display_list()?;
            editor.invalidate_handles_and_action_mode()?;
        }
        self.view.invalidate()
    }
    /// Original TextAppearance's combined line-break field commits and single invalidation.
    /// # Safety
    /// Same original hierarchy through layout/Editor callbacks.
    pub(super) unsafe fn update_appearance_line_break(&self, style: Option<i32>, words: Option<i32>)
        -> Result<(), CallbackFailure> {
        let mut updated = false;
        {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(style) = style { if fields.line_break_style != style { fields.line_break_style = style; updated = true; } }
            if let Some(words) = words { if fields.line_break_word_style != words { fields.line_break_word_style = words; updated = true; } }
        }
        if updated { self.relayout_existing_layout()?; }
        Ok(())
    }
    constraint!(set_min_lines, min_lines, minimum, min_mode, LINES);
    constraint!(set_max_lines, max_lines, maximum, max_mode, LINES);
    constraint!(set_min_height, min_height, minimum, min_mode, PIXELS);
    constraint!(set_max_height, max_height, maximum, max_mode, PIXELS);
    constraint!(set_min_ems, min_ems, min_width, min_width_mode, LINES);
    constraint!(set_max_ems, max_ems, max_width, max_width_mode, LINES);
    constraint!(set_min_width, min_width, min_width, min_width_mode, PIXELS);
    constraint!(set_max_width, max_width, max_width, max_width_mode, PIXELS);

    /// Original setLines: both constraints commit before requestLayout/invalidate.
    pub fn set_lines(&self, lines: i32) -> Result<(), CallbackFailure> {
        self.set_height_constraints(lines, LINES)
    }
    /// Original setHeight; unlike View.setMinimumHeight, this changes both TextView bounds.
    pub fn set_height(&self, pixels: i32) -> Result<(), CallbackFailure> {
        self.set_height_constraints(pixels, PIXELS)
    }
    fn set_height_constraints(&self, value: i32, mode: i32) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            fields.maximum = value;
            fields.minimum = value;
            fields.max_mode = mode;
            fields.min_mode = mode;
        }
        self.view.request_layout()?;
        self.view.invalidate()
    }
    /// Original setEms: both width limits are expressed in the same getLineHeight unit.
    pub fn set_ems(&self, ems: i32) -> Result<(), CallbackFailure> {
        self.set_width_constraints(ems, LINES)
    }
    /// Original setWidth: both TextView pixel limits, without changing LayoutParams.
    pub fn set_width(&self, pixels: i32) -> Result<(), CallbackFailure> {
        self.set_width_constraints(pixels, PIXELS)
    }
    fn set_width_constraints(&self, value: i32, mode: i32) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            fields.max_width = value;
            fields.min_width = value;
            fields.max_width_mode = mode;
            fields.min_width_mode = mode;
        }
        self.view.request_layout()?;
        self.view.invalidate()
    }
    /// Original TextView.getLineHeight with FastMath.round, not ceil/Math.round.
    pub fn line_height(&self) -> i32 {
        let paint = self.text_paint();
        let mut paint = paint.lock().unwrap_or_else(|e| e.into_inner());
        let metrics = unsafe { crate::native_graphics_paint::font_metrics_int(paint.paint.as_native_handle(), None) };
        drop(paint);
        let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
        let height = metrics.descent.wrapping_sub(metrics.ascent).wrapping_add(metrics.leading) as f32
            * fields.spacing_multiplier + fields.spacing_add;
        let fixed = (height * 16_777_216.0_f32) as i64;
        fixed.wrapping_add(0x80_0000).wrapping_shr(24) as i32
    }
    /// Original TextView's saved-layout aliases survive invalidation for reuse.
    /// # Safety
    /// Same hierarchy owner through the original Editor cursor-controller callback.
    pub unsafe fn null_layouts(&self) -> Result<(), CallbackFailure> {
        self.replace_field(|fields| {
            if fields.saved_layout.is_none() { fields.saved_layout = fields.layout.clone().and_then(|layout| layout.boring_layout()); }
            if fields.saved_hint_layout.is_none() { fields.saved_hint_layout = fields.hint_layout.clone().and_then(|layout| layout.boring_layout()); }
            (fields.layout.take(), fields.hint_layout.take(), fields.boring.take(), fields.hint_boring.take(),
                fields.saved_marquee_mode_layout.take())
        });
        if let Some(editor) = self.editor() { editor.prepare_cursor_controllers()?; }
        Ok(())
    }
    /// Original normalized relative/vertical gravity with invalidate before field assignment.
    /// # Safety
    /// Same hierarchy/Canvas/Editor owner through re-layout and callback release.
    pub unsafe fn set_gravity(&self, mut gravity: i32) -> Result<(), CallbackFailure> {
        if gravity & 0x0080_0007 == 0 { gravity |= 0x0080_0003; }
        if gravity & 0x70 == 0 { gravity |= 0x30; }
        let previous = self.fields.lock().unwrap_or_else(|e| e.into_inner()).gravity;
        let new_layout = gravity & 0x0080_0007 != previous & 0x0080_0007;
        if gravity != previous { self.view.invalidate()?; }
        let layout = {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            fields.gravity = gravity;
            fields.layout.clone()
        };
        if let Some(layout) = layout {
            if new_layout {
                let width = layout.width();
                let hint = self.fields.lock().unwrap_or_else(|e| e.into_inner()).hint_layout.clone();
                let hint_width = hint.map_or(0, |hint| hint.width());
                let bounds = self.view.bounds();
                let ellipsis_width = bounds[2].wrapping_sub(bounds[0])
                    .wrapping_sub(self.compound_padding()?[0]).wrapping_sub(self.compound_padding()?[2]);
                self.view.reference()?.with_read(|read| self.make_new_layout([width, hint_width, ellipsis_width],
                    [Boring::Unknown, Boring::Unknown], true, read))?;
            }
        }
        Ok(())
    }
    /// Original horizontal and vertical gravity bits.
    pub fn gravity(&self) -> i32 {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).gravity
    }
    /// Original text-only horizontal scrolling, not a hard-coded wrapping policy.
    /// # Safety
    /// Same hierarchy owner through layout invalidation and original callbacks.
    pub unsafe fn set_horizontally_scrolling(&self, value: bool) -> Result<(), CallbackFailure> {
        let has_layout = {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            if fields.horizontally_scrolling == value { return Ok(()); }
            fields.horizontally_scrolling = value;
            fields.layout.is_some()
        };
        if has_layout {
            self.null_layouts()?;
            self.view.request_layout()?;
            self.view.invalidate()?;
        }
        Ok(())
    }
    /// Original horizontal scrolling flag, shared by measure/layout.
    pub fn horizontally_scrolling(&self) -> bool {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).horizontally_scrolling
    }
    /// Original extra font top/bottom padding setting.
    /// # Safety
    /// Same hierarchy owner through layout invalidation and original callbacks.
    pub unsafe fn set_include_font_padding(&self, value: bool) -> Result<(), CallbackFailure> {
        let has_layout = {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            if fields.include_pad == value { return Ok(()); }
            fields.include_pad = value;
            fields.layout.is_some()
        };
        if has_layout {
            self.null_layouts()?;
            self.view.request_layout()?;
            self.view.invalidate()?;
        }
        Ok(())
    }
    /// Original getIncludeFontPadding.
    pub fn include_font_padding(&self) -> bool {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).include_pad
    }
    /// Original line spacing field commit, followed by invalidation only for an existing Layout.
    /// # Safety
    /// Same hierarchy owner through layout invalidation and original callbacks.
    pub unsafe fn set_line_spacing(&self, add: f32, multiplier: f32) -> Result<(), CallbackFailure> {
        let has_layout = {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            if fields.spacing_add == add && fields.spacing_multiplier == multiplier { return Ok(()); }
            fields.spacing_add = add;
            fields.spacing_multiplier = multiplier;
            fields.layout.is_some()
        };
        if has_layout {
            self.null_layouts()?;
            self.view.request_layout()?;
            self.view.invalidate()?;
        }
        Ok(())
    }
    /// Original TextView.setPadding body for this same concrete text owner.
    /// # Safety
    /// Use the View's hierarchy owner through layout, outline and invalidation.
    pub(crate) unsafe fn set_padding_super(&self, padding: [i32; 4]) -> Result<(), CallbackFailure> {
        if self.view.padding() != padding { self.null_layouts()?; }
        self.view.set_padding_super(padding)?;
        self.view.invalidate()
    }
    pub(super) unsafe fn set_first_baseline_to_top_height(&self, height: i32) -> Result<(), CallbackFailure> {
        if height < 0 { return Err(native_throwable_sdk::illegal_argument_message(None)); }
        let metrics = {
            let paint = self.text_paint();
            let mut paint = paint.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            crate::native_graphics_paint::font_metrics_int(paint.paint.as_native_handle(), None)
        };
        let top = if self.include_font_padding() { metrics.top } else { metrics.ascent };
        if height > top.wrapping_abs() {
            let left = self.view.resolved_padding()?[0];
            let right = self.view.resolved_padding()?[2];
            let bottom = self.view.padding()[3];
            self.view.set_padding([left, height.wrapping_add(top), right, bottom])?;
        }
        Ok(())
    }
    pub(super) unsafe fn set_last_baseline_to_bottom_height(&self, height: i32) -> Result<(), CallbackFailure> {
        if height < 0 { return Err(native_throwable_sdk::illegal_argument_message(None)); }
        let metrics = {
            let paint = self.text_paint();
            let mut paint = paint.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            crate::native_graphics_paint::font_metrics_int(paint.paint.as_native_handle(), None)
        };
        let bottom = if self.include_font_padding() { metrics.bottom } else { metrics.descent };
        if height > bottom.wrapping_abs() {
            let left = self.view.resolved_padding()?[0];
            let top = self.view.padding()[1];
            let right = self.view.resolved_padding()?[2];
            self.view.set_padding([left, top, right, height.wrapping_sub(bottom)])?;
        }
        Ok(())
    }
    pub(super) unsafe fn set_line_height_px(&self, height: f32) -> Result<(), CallbackFailure> {
        // Java evaluates this String argument before checkArgumentNonNegative,
        // including normal and equal-height calls. Reuse the actual Float formatter.
        let value = native_framework_resources::typed_value::coerce_to_string(4, height.to_bits())
            .expect("Float coercion has no complex-unit access").expect("TYPE_FLOAT is non-null");
        let validation_message = format!("Expecting non-negative lineHeight while the input is {value}");
        if height < 0.0 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(&validation_message.to_utf16_vec())));
        }
        let metrics = {
            let paint = self.text_paint();
            let mut paint = paint.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            crate::native_graphics_paint::font_metrics_int(paint.paint.as_native_handle(), None)
        };
        let font_height = metrics.descent.wrapping_sub(metrics.ascent).wrapping_add(metrics.leading);
        if height != font_height as f32 {
            self.set_line_spacing(height - font_height as f32, 1.0)?;
            let complex = native_framework_resources::typed_value::create_complex_dimension(height, 0)?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).line_height_complex_dimension = complex;
        }
        Ok(())
    }
    pub(super) unsafe fn set_line_height(&self, unit: i32, height: f32) -> Result<(), CallbackFailure> {
        let resources = match self.view.context() { Some(context) => context.view_resources()?,
            None => Some(native_system_resources_client::Resources::system()) }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let metrics = crate::native_system_resources::display_metrics_for_resources(&resources)
            .map_err(super::resource_failure)?;
        // This is the separate original View.getResources read, not the
        // Context/System fallback used above by getDisplayMetricsOrSystem.
        let configuration_resources = crate::native_view::ViewObject::get_resources(self)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let font_scale = crate::native_system_resources::reference_configuration(
            configuration_resources.borrowed_handle()).map_err(super::resource_failure)?.font_scale;
        let proportional = crate::native_typed_value_owner::is_non_linear_font_scaling_active(font_scale)
            && unit == 2 && {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.text_size_unit == 2
            };
        let pixels = if proportional {
            let text_size_px = {
                let paint = self.text_paint();
                let paint = paint.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                paint.paint.text_size()
            };
            let text_size_sp = crate::native_typed_value_owner::derive_dimension(2,text_size_px,&metrics)?;
            let ratio = height / text_size_sp;
            text_size_px * ratio
        } else {
            crate::native_typed_value_owner::apply_dimension(unit as u32,height,&metrics)
        };
        self.set_line_height_px(pixels)?;
        // Normal return only: this deliberately overwrites the PX commit above.
        let complex = native_framework_resources::typed_value::create_complex_dimension(height, unit)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).line_height_complex_dimension = complex;
        Ok(())
    }
    /// Original line spacing multiplier.
    pub fn line_spacing_multiplier(&self) -> f32 {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).spacing_multiplier
    }
    /// Original additive line spacing in pixels.
    pub fn line_spacing_extra(&self) -> f32 {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).spacing_add
    }
}

fn same_string(left: &Option<Arc<Vec<u16>>>, right: &Option<Arc<Vec<u16>>>) -> bool {
    match (left, right) { (None, None) => true, (Some(left), Some(right)) => Arc::ptr_eq(left, right), _ => false }
}
