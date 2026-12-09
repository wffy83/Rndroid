// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/TextView.java
// Copyright (C) 2006 The Android Open Source Project

//! Original TextView.onMeasure/makeNewLayout and real Boring/Static/Dynamic/hint
//! owners. Source/line/Paint/cache aliases are retained; still-unpaired Editor,
//! compound and auto-size branches do not become successful one-line substitutes.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{TextView, unpaired};
use native_handler_runtime::CallbackFailure;
use crate::native_text_layout::{Alignment, BoringLayout, Layout, Metrics, TextDirection};
use crate::native_text_paint::TextPaint;
use crate::native_view::MeasureSpec;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub(super) enum Boring { Unknown, Value(Option<Arc<Mutex<Metrics>>>) }
struct SingleLayout {
    width: i32, boring: Boring, ellipsis_width: i32, alignment: Alignment,
    should_ellipsize: bool, ellipsize: Option<crate::native_spannable::TruncateAt>, use_saved: bool,
}
impl TextView {
    /// Original Layout.getDesiredWidth for this TextView's text, paint and direction.
    pub(crate) unsafe fn desired_width_for_current_text(&self) -> Result<f32, CallbackFailure> {
        let text = self.text()?;
        let range = crate::native_spannable::TextRange { start: 0, end: text.text().len()? };
        unsafe { crate::native_text_layout::desired_width_with_limit(Some(text.resident()), range,
            Some(self.text_paint()), Some(self.get_text_direction_heuristic()?), f32::MAX) }
    }

    pub(super) fn text_paint(&self) -> Arc<Mutex<TextPaint>> {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).text_paint.as_ref()
            .expect("same original TextPaint constructor").clone()
    }
    pub(super) fn get_text_direction_heuristic(&self) -> Result<TextDirection, CallbackFailure> {
        if self.has_password_transformation_method() { return Ok(TextDirection::Ltr); }
        if self.editor().map_or(false, |editor| editor.input_type() & 0xf == 3) {
            return Err(unpaired("TextView Editor/password/phone text direction"));
        }
        super::drawable_state::text_direction_without_editor(&self.view)
    }
    fn ensure_text_direction(&self) -> Result<TextDirection, CallbackFailure> {
        if let Some(direction) = self.fields.lock().unwrap_or_else(|e| e.into_inner()).text_direction {
            return Ok(direction);
        }
        let direction = self.get_text_direction_heuristic()?;
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).text_direction = Some(direction);
        Ok(direction)
    }
    unsafe fn boring_metrics(&self, _read: &crate::native_view::ViewReadLoan<'_>) -> Result<Option<Arc<Mutex<Metrics>>>, CallbackFailure> {
        let direction = self.ensure_text_direction()?;
        let (text, paint, fallback, reuse) = self.read_fields(|fields| {
            (fields.transformed.clone(),
                fields.text_paint.as_ref().expect("same TextPaint").clone(),
                fields.use_fallback_line_spacing == 2, fields.boring.clone())
        });
        let text = text.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let result = crate::native_text_layout::is_boring_text(Some(text.clone()), Some(paint), Some(direction), fallback, reuse)?;
        if let Some(metrics) = &result {
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).boring = Some(metrics.clone());
        }
        Ok(result)
    }
    pub(super) fn compound_padding(&self) -> Result<[i32; 4], CallbackFailure> {
        let mut padding = self.compound_padding_fields();
        let extra = self.parent_methods.extra_compound_padding(self)?;
        for index in 0..4 {
            padding[index] = padding[index].wrapping_add(extra[index]);
        }
        Ok(padding)
    }
    pub(super) unsafe fn on_measure(&self, width_spec: i32, height_spec: i32, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        const EXACTLY: i32 = 0x4000_0000;
        const AT_MOST: i32 = i32::MIN;
        let width_mode = MeasureSpec::mode(width_spec);
        let height_mode = MeasureSpec::mode(height_spec);
        let width_size = MeasureSpec::size(width_spec);
        let height_size = MeasureSpec::size(height_spec);
        let mut boring = Boring::Unknown;
        let mut hint_boring = Boring::Unknown;
        self.ensure_text_direction()?;
        let mut desired = -1;
        let mut from_existing = false;
        let mut width;
        if width_mode == EXACTLY { width = width_size; }
        else {
            let existing = self.read_fields(|fields| {
                if fields.ellipsize.is_none() { fields.layout.clone() } else { None }
            });
            if let Some(layout) = existing {
                desired = crate::native_text_layout::LayoutRead::new(&layout).with(|layout| existing_desired_width(layout))?;
            }
            if desired < 0 { boring = Boring::Value(self.boring_metrics(read)?); }
            else { from_existing = true; }
            width = match &boring {
                Boring::Value(Some(metrics)) => metrics.lock().unwrap_or_else(|e| e.into_inner()).width,
                _ if desired >= 0 => desired,
                _ => {
                    let text = self.read_fields(|fields| fields.transformed.clone());
                    let text = text.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let measured = (|| {
                        let end = text.text().len()?;
                        // length() may reenter the SAME widget. Original Paint
                        // and text-direction arguments are evaluated afterward.
                        let (paint, direction) = {
                            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                            (fields.text_paint.clone(), fields.text_direction)
                        };
                        crate::native_text_layout::desired_width_with_limit(Some(text.clone()), crate::native_spannable::TextRange { start: 0, end }, paint, direction, if width_mode == AT_MOST { width_size as f32 } else { f32::MAX })
                    })();
                    desired = measured?.ceil() as i32;
                    desired
                },
            };
            let compound_widths=self.compound_cross_sizes();
            width=width.max(compound_widths[1]).max(compound_widths[3]);
            if self.fields.lock().unwrap_or_else(|e| e.into_inner()).hint.is_some() {
                let existing = self.read_fields(|fields| {
                    if fields.ellipsize.is_none() { fields.hint_layout.clone() } else { None }
                });
                let mut desired = match existing { Some(layout) => crate::native_text_layout::LayoutRead::new(&layout).with(|layout| existing_desired_width(layout))?, None => -1 };
                if desired < 0 { hint_boring = Boring::Value(self.hint_boring_metrics(read)?); }
                let hint_width = match &hint_boring {
                    Boring::Value(Some(metrics)) => metrics.lock().unwrap_or_else(|e| e.into_inner()).width,
                    _ => {
                        if desired < 0 {
                            let hint = self.read_fields(|fields| fields.hint.clone());
                            let hint = hint.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                            let measured = (|| {
                                let end = hint.text().len()?;
                                let (paint, direction) = {
                                    let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                                    (fields.text_paint.clone(), fields.text_direction)
                                };
                                crate::native_text_layout::desired_width_with_limit(Some(hint.clone()), crate::native_spannable::TextRange { start: 0, end }, paint, direction, if width_mode == AT_MOST { width_size as f32 } else { f32::MAX })
                            })();
                            desired = measured?.ceil() as i32;
                        }
                        desired
                    }
                };
                width = width.max(hint_width);
            }
            let padding = self.compound_padding()?;
            width = width.wrapping_add(padding[0]).wrapping_add(padding[2]);
            let (max_mode, max, min_mode, min) = {
                let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                (fields.max_width_mode, fields.max_width, fields.min_width_mode, fields.min_width)
            };
            width = width.min(if max_mode == 1 { max.wrapping_mul(self.line_height()) } else { max });
            width = width.max(if min_mode == 1 { min.wrapping_mul(self.line_height()) } else { min });
            width = width.max(self.view.suggested_minimum_width()?);
            if width_mode == AT_MOST { width = width.min(width_size); }
        }
        let padding = self.compound_padding()?;
        let mut want = width.wrapping_sub(padding[0]).wrapping_sub(padding[2]);
        let unpadded_width = want;
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).horizontally_scrolling { want = 1024 * 1024; }
        let existing = self.read_fields(|fields| fields.layout.clone());
        if let Some(layout) = existing {
            let hint = self.fields.lock().unwrap_or_else(|e| e.into_inner()).hint_layout.clone();
            let hint_width = hint.map_or(want, |hint| hint.width());
            let layout_changed = layout.width() != want || hint_width != want || layout.ellipsized_width() != unpadded_width;
            let (width_changed, maximum_changed) = {
                let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                (fields.hint.is_none() && fields.ellipsize.is_none() && want > layout.width()
                    && (layout.clone().boring_layout().is_some() || (from_existing && desired >= 0 && desired <= want)),
                    fields.max_mode != fields.old_max_mode || fields.maximum != fields.old_maximum)
            };
            if layout_changed || maximum_changed {
                if !maximum_changed && width_changed { layout.increase_width_to(want)?; }
                else { self.make_new_layout([want, want, unpadded_width], [boring, hint_boring], false, read)?; }
            }
        } else { self.make_new_layout([want, want, unpadded_width], [boring, hint_boring], false, read)?; }
        let height;
        if height_mode == EXACTLY {
            height = height_size;
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).desired_height_at_measure = -1;
        } else {
            let desired = self.desired_height(read)?;
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).desired_height_at_measure = desired;
            height = if height_mode == AT_MOST { desired.min(height_size) } else { desired };
        }
        let padding = self.compound_padding()?;
        let mut unpadded_height = height.wrapping_sub(padding[1]).wrapping_sub(padding[3]);
        let (layout, max_mode, maximum) = self.read_fields(|fields| {
            (fields.layout.clone(),
                fields.max_mode, fields.maximum)
        });
        let layout = layout.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if max_mode == 1 && layout.line_count()? > maximum {
            unpadded_height = unpadded_height.min(layout.line_top(maximum)?);
        }
        let movement = self.fields.lock().unwrap_or_else(|e| e.into_inner()).movement.is_some();
        if movement || layout.width() > unpadded_width || layout.height()? > unpadded_height {
            self.register_for_pre_draw(read)?;
        } else { self.view.scroll_to(0, 0)?; }
        self.view.set_measured_dimension(self, width, height)
    }
    pub(super) unsafe fn make_new_layout(&self, widths: [i32; 3], borings: [Boring; 2], bring: bool, read: &crate::native_view::ViewReadLoan<'_>)
        -> Result<(), CallbackFailure> {
        let [mut want, mut hint_width, ellipsis_width] = widths;
        let [boring, hint_boring] = borings;
        self.stop_marquee()?;
        {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            fields.old_maximum = fields.maximum;
            fields.old_max_mode = fields.max_mode;
            fields.highlight_path_bogus = true;
            fields.highlight_paths_bogus = true;
        }
        if want < 0 { want = 0; }
        if hint_width < 0 { hint_width = 0; }
        let alignment = self.layout_alignment()?;
        let previous = self.read_fields(|fields| fields.layout.clone());
        let test_direction = self.fields.lock().unwrap_or_else(|e| e.into_inner()).single_line
            && previous.is_some() && matches!(alignment, Alignment::Normal | Alignment::Opposite);
        let old_direction = if test_direction { previous.as_ref().expect("original direction comparison").paragraph_direction(0)? } else { 0 };
        self.ensure_text_direction()?;
        use crate::native_spannable::TruncateAt;
        let (ellipsize, fade_mode) = self.read_fields(|fields|
            (truncate_at(fields.ellipsize), fields.marquee_fade_mode));
        let marquee = ellipsize == Some(TruncateAt::Marquee);
        let switch_layout = marquee && fade_mode == super::marquee::FadeMode::ShowEllipsis;
        let effective = if switch_layout { Some(TruncateAt::EndSmall) } else { ellipsize };
        let should_ellipsize = ellipsize.is_some();
        let result = self.make_single_normal(SingleLayout { width: want, boring: boring.clone(),
            ellipsis_width, alignment, should_ellipsize, ellipsize: effective, use_saved: !switch_layout }, read)?;
        self.replace_field(|fields| std::mem::replace(&mut fields.layout, Some(result.resident())));
        let alternate = if switch_layout {
            Some(self.make_single_normal(SingleLayout { width: want, boring, ellipsis_width,
                alignment, should_ellipsize, ellipsize, use_saved: true }, read)?)
        } else {
            None
        };
        self.replace_field(|fields| std::mem::replace(&mut fields.saved_marquee_mode_layout,
            alternate.as_ref().map(crate::native_text_layout::LayoutLease::resident)));
        let hint_root;
        let hint_ellipsize = truncate_at(self.fields.lock().unwrap_or_else(|e| e.into_inner()).ellipsize);
        self.replace_field(|fields| std::mem::replace(&mut fields.hint_layout, None));
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).hint.is_some() {
            if hint_ellipsize.is_some() { hint_width = want; }
            hint_root = Some(self.make_hint_layout(hint_width, hint_boring, ellipsis_width, alignment, hint_ellipsize, read)?);
            self.replace_field(|fields| std::mem::replace(&mut fields.hint_layout,
                hint_root.as_ref().map(crate::native_text_layout::LayoutLease::resident)));
        }
        let register = if bring { true } else if test_direction {
            let layout = self.read_fields(|fields| fields.layout.clone());
            let layout = layout.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            old_direction != layout.paragraph_direction(0)?
        } else { false };
        if register {
            self.register_for_pre_draw(read)?;
        }
        if marquee && !self.compress_marquee_text(ellipsis_width)? {
            let height = self.layout_dimension(false)?;
            if matches!(height, -1 | -2) {
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).restart_marquee = true;
            } else {
                self.start_stop_marquee(true)?;
            }
        }
        if let Some(editor) = self.editor() { editor.prepare_cursor_controllers()?; }
        Ok(())
    }
    unsafe fn make_single_normal(&self, options: SingleLayout, read: &crate::native_view::ViewReadLoan<'_>) -> Result<crate::native_text_layout::LayoutLease, CallbackFailure> {
        if self.use_dynamic_layout()? {
            let (text, paint) = self.read_fields(|fields| {
                (fields.text.clone(), fields.text_paint.clone())
            });
            let builder = crate::native_text_layout::dynamic_layout::Builder::obtain(Some(text.clone()), paint, options.width)?;
            let display = self.read_fields(|fields| fields.transformed.clone());
            match display {
                Some(display) => builder.set_display_text(Some(display.clone())).map(|_| ())?,
                None => { builder.set_display_text(None)?; },
            }
            builder.set_alignment(Some(options.alignment));
            let direction = self.fields.lock().unwrap_or_else(|e| e.into_inner()).text_direction;
            builder.set_text_direction(direction);
            let (add, multiplier) = {
                let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                (fields.spacing_add, fields.spacing_multiplier)
            };
            builder.set_line_spacing(add, multiplier);
            let pad = self.fields.lock().unwrap_or_else(|e| e.into_inner()).include_pad;
            builder.set_include_pad(pad);
            let fallback = matches!(self.fields.lock().unwrap_or_else(|e| e.into_inner()).use_fallback_line_spacing, 1 | 2);
            builder.set_use_line_spacing_from_fallbacks(fallback);
            let strategy = self.fields.lock().unwrap_or_else(|e| e.into_inner()).break_strategy;
            builder.set_break_strategy(strategy);
            let frequency = self.fields.lock().unwrap_or_else(|e| e.into_inner()).hyphenation_frequency;
            builder.set_hyphenation_frequency(frequency);
            let justification = self.fields.lock().unwrap_or_else(|e| e.into_inner()).justification_mode;
            builder.set_justification_mode(justification);
            if self.key_listener().is_none() { builder.set_ellipsize(options.ellipsize); }
            builder.set_ellipsized_width(options.ellipsis_width);
            return builder.build();
        }
        let metrics = match options.boring { Boring::Unknown => self.boring_metrics(read)?, Boring::Value(metrics) => metrics };
        if let Some(metrics) = metrics {
            let within_outer = metrics.lock().unwrap_or_else(|e| e.into_inner()).width <= options.width;
            let fits = within_outer && (options.ellipsize.is_none()
                    || metrics.lock().unwrap_or_else(|e| e.into_inner()).width <= options.ellipsis_width);
            let ellipsizing = !fits && options.should_ellipsize
                && metrics.lock().unwrap_or_else(|e| e.into_inner()).width <= options.width;
            if fits || ellipsizing {
                let (source, paint, saved, multiplier, add, pad) = self.read_fields(|fields| {
                    (fields.transformed.clone(), fields.text_paint.clone(),
                        if options.use_saved { fields.saved_layout.clone() } else { None },
                        fields.spacing_multiplier, fields.spacing_add, fields.include_pad)
                });
                let arguments = crate::native_text_layout::BoringArguments { text: source, paint,
                    width: options.width, alignment: Some(options.alignment), spacing: [multiplier, add],
                    metrics: Some(metrics), include_pad: pad,
                    ellipsis: if ellipsizing { Some(crate::native_text_layout::BoringEllipsis {
                        method: options.ellipsize, width: options.ellipsis_width, fallback: false }) } else { None } };
                let result = self.make_boring(arguments, saved)?;
                if fits && options.use_saved {
                    self.replace_field(|fields| std::mem::replace(&mut fields.saved_layout, result.resident().boring_layout()));
                }
                return Ok(result);
            }
        }
        // Original flag is read before the transformed length/Builder obtain.
        let automatic = self.auto_phrase_breaking()?;
        let source = self.read_fields(|fields| fields.transformed.clone());
        let source = source.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let end = source.text().len()?;
        let paint = self.fields.lock().unwrap_or_else(|e| e.into_inner()).text_paint.clone();
        let builder = crate::native_text_layout::static_layout::Builder::obtain(Some(source.clone()), crate::native_spannable::TextRange { start: 0, end }, paint, options.width)?;
        builder.set_alignment(Some(options.alignment)).set_text_direction(
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).text_direction);
        let (addition, multiplier, include_pad, fallback, strategy, frequency, justification) = {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            (fields.spacing_add, fields.spacing_multiplier, fields.include_pad,
                matches!(fields.use_fallback_line_spacing, 1 | 2), fields.break_strategy,
                fields.hyphenation_frequency, fields.justification_mode)
        };
        builder.set_line_spacing(addition, multiplier)
            .set_include_pad(include_pad).set_use_line_spacing_from_fallbacks(fallback)
            .set_break_strategy(strategy).set_hyphenation_frequency(frequency).set_justification_mode(justification);
        let maximum = {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            if fields.max_mode == 1 { fields.maximum } else { i32::MAX }
        };
        builder.set_max_lines(maximum);
        let (style, word_style) = {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            (fields.line_break_style, fields.line_break_word_style)
        };
        let config = crate::native_line_break_config::LineBreakConfig::with_auto_phrase(style, word_style, automatic);
        builder.set_line_break_config(Some(config));
        if options.should_ellipsize {
            builder.set_ellipsize(options.ellipsize).set_ellipsized_width(options.ellipsis_width);
        }
        builder.build()
    }
    pub(super) unsafe fn make_boring(&self, arguments: crate::native_text_layout::BoringArguments,
        saved: Option<Arc<BoringLayout>>) -> Result<crate::native_text_layout::LayoutLease, CallbackFailure> {
        match saved {
            Some(saved) => saved.replace_or_make(arguments),
            None => BoringLayout::make(arguments),
        }
    }
    fn use_dynamic_layout(&self) -> Result<bool, CallbackFailure> {
        if self.is_text_selectable() { return Ok(true); }
        let text = self.fields.lock().unwrap_or_else(|e| e.into_inner()).text.clone();
        Ok(text.text().spannable().is_some() && text.text().precomputed_text().is_none())
    }
    pub(super) fn auto_phrase_breaking(&self) -> Result<bool, CallbackFailure> {
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).user_line_break_word_style { return Ok(false); }
        let context = self.view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let raw = context.content_resolver()?;
        // ONE retained original resolver is transferred by the actual Context
        // getter. The original resolver, not process/current/default user,
        // supplies this Settings call's user and provider/NameValueCache state.
        let resolver = unsafe { crate::native_content_runtime::ContentResolverClient::from_owned(raw) };
        let user = resolver.context_user_id().map_err(|error| error.into_callback_failure())?;
        let settings = crate::native_content_settings_client::NativeAppContextSettingsClient::from_resolver_client(
            resolver.as_sdk_reference().clone(), user).map_err(|error| error.into_callback_failure())?;
        let setting = settings.global_string("settings_auto_text_wrapping")
            .map_err(|error| error.into_callback_failure())?;
        let units = setting.map(|value| value.to_utf16_vec());
        crate::native_feature_flag_utils::auto_text_wrapping_enabled(units.as_deref()).map_err(CallbackFailure::new)
    }
    fn layout_alignment(&self) -> Result<Alignment, CallbackFailure> {
        Ok(match self.view.text_alignment() {
            1 => match self.fields.lock().unwrap_or_else(|e| e.into_inner()).gravity & 0x0080_0007 {
                0x0080_0003 => Alignment::Normal, 0x0080_0005 => Alignment::Opposite,
                3 => Alignment::Left, 5 => Alignment::Right, 1 => Alignment::Center, _ => Alignment::Normal,
            },
            2 => Alignment::Normal, 3 => Alignment::Opposite, 4 => Alignment::Center,
            5 => if self.view.layout_direction()? == 1 { Alignment::Right } else { Alignment::Left },
            6 => if self.view.layout_direction()? == 1 { Alignment::Left } else { Alignment::Right },
            _ => Alignment::Normal,
        })
    }
    // Only the original unsafe onMeasure calls this private leaf. Its same
    // hierarchy/Drawable owner thread and concrete component roots apply here.
    pub(super) unsafe fn desired_height(&self, _read: &crate::native_view::ViewReadLoan<'_>) -> Result<i32, CallbackFailure> {
        let layout = self.read_fields(|fields| fields.layout.clone());
        let normal = self.desired_height_for(layout, true)?;
        let (hint, cap) = self.read_fields(|fields| {
            (fields.hint_layout.clone(), fields.ellipsize.is_some())
        });
        Ok(normal.max(self.desired_height_for(hint, cap)?))
    }
    unsafe fn desired_height_for(&self, layout: Option<Arc<dyn Layout>>, cap: bool,
) -> Result<i32, CallbackFailure> {
        let layout = match layout { Some(layout) => layout, None => return Ok(0) };
        let special = layout.clone().dynamic_layout().is_some() || layout.clone().boring_layout().is_some();
        crate::native_text_layout::LayoutRead::new(&layout).with(|layout| {
        let mut desired = layout.height_with_cap(cap)?;
        let compound_heights=self.compound_cross_sizes();
        desired=desired.max(compound_heights[0]).max(compound_heights[2]);
        let mut count = layout.line_count()?;
        let padding = self.compound_padding()?;
        let padding = padding[1].wrapping_add(padding[3]);
        desired = desired.wrapping_add(padding);
        let (max_mode, maximum) = {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            (fields.max_mode, fields.maximum)
        };
        if max_mode != 1 { desired = desired.min(maximum); }
        else if cap && count > maximum && special {
            desired = layout.line_top(maximum)?.wrapping_add(padding); count = maximum;
        }
        let (min_mode, minimum) = {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            (fields.min_mode, fields.minimum)
        };
        if min_mode == 1 {
            if count < minimum { desired = desired.wrapping_add(self.line_height().wrapping_mul(minimum.wrapping_sub(count))); }
        } else { desired = desired.max(minimum); }
        Ok(desired.max(self.view.suggested_minimum_height()?))
        })
    }
}
unsafe fn existing_desired_width(layout: &crate::native_text_layout::LayoutRead<'_>) -> Result<i32, CallbackFailure> {
    let count = layout.line_count()?;
    let text = layout.read_text()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let mut width = 0.0_f32;
    for line in 0..count.wrapping_sub(1) {
        if text.text().char_at(layout.line_end(line)?.wrapping_sub(1))? != 10 { return Ok(-1); }
    }
    for line in 0..count { width = width.max(layout.line_max(line)?); }
    Ok(width.ceil() as i32)
}
pub(super) fn truncate_at(value: Option<i32>) -> Option<crate::native_spannable::TruncateAt> {
    use crate::native_spannable::TruncateAt;
    match value { Some(1) => Some(TruncateAt::Start), Some(2) => Some(TruncateAt::Middle),
        Some(3) => Some(TruncateAt::End), Some(4) => Some(TruncateAt::Marquee), Some(5) => Some(TruncateAt::EndSmall), _ => None }
}
