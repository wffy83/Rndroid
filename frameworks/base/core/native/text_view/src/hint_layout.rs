// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/TextView.java
// Copyright (C) 2006 The Android Open Source Project

//! Original TextView's separate mHint layout/metrics/saved alias. These are
//! the actual Boring/Static owners, never a second hint-only text engine.
use super::{TextView, measurement::{Boring, truncate_at}};
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::{TextRange, TruncateAt};
use crate::native_text_layout::{Alignment, LayoutLease, Metrics};
use std::sync::{Arc, Mutex};

impl TextView {
    pub(super) unsafe fn hint_boring_metrics(&self, _read: &crate::native_view::ViewReadLoan<'_>) -> Result<Option<Arc<Mutex<Metrics>>>, CallbackFailure> {
        let (hint, paint, direction, fallback, reuse) = self.read_fields(|fields| {
            (fields.hint.clone(), fields.text_paint.clone(), fields.text_direction,
                fields.use_fallback_line_spacing == 2, fields.hint_boring.clone())
        });
        let result = match hint {
            Some(hint) => crate::native_text_layout::is_boring_text(Some(hint.clone()), paint, direction, fallback, reuse)?,
            None => crate::native_text_layout::is_boring_text(None, paint, direction, fallback, reuse)?,
        };
        if let Some(metrics) = &result {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).hint_boring = Some(metrics.clone());
        }
        Ok(result)
    }
    pub(super) unsafe fn make_hint_layout(&self, width: i32, boring: Boring, ellipsis_width: i32,
        alignment: Alignment, ellipsize: Option<TruncateAt>, read: &crate::native_view::ViewReadLoan<'_>) -> Result<LayoutLease, CallbackFailure> {
        let metrics = match boring { Boring::Unknown => self.hint_boring_metrics(read)?, Boring::Value(metrics) => metrics };
        if let Some(metrics) = metrics {
            let within_width = metrics.lock().unwrap_or_else(std::sync::PoisonError::into_inner).width <= width;
            let fits = within_width && (ellipsize.is_none()
                || metrics.lock().unwrap_or_else(std::sync::PoisonError::into_inner).width <= ellipsis_width);
            let truncating = !fits && ellipsize.is_some()
                && metrics.lock().unwrap_or_else(std::sync::PoisonError::into_inner).width <= width;
            if fits || truncating {
                let (hint, paint, saved, spacing, include_pad) = self.read_fields(|fields| {
                    (fields.hint.clone(), fields.text_paint.clone(), fields.saved_hint_layout.clone(),
                        [fields.spacing_multiplier, fields.spacing_add], fields.include_pad)
                });
                let arguments = crate::native_text_layout::BoringArguments { text: hint, paint,
                    width, alignment: Some(alignment), spacing, metrics: Some(metrics), include_pad,
                    ellipsis: if truncating { Some(crate::native_text_layout::BoringEllipsis {
                        method: ellipsize, width: ellipsis_width, fallback: false }) } else { None } };
                let result = self.make_boring(arguments, saved)?;
                if fits {
                    self.replace_field(|fields| std::mem::replace(&mut fields.saved_hint_layout, result.resident().boring_layout()));
                }
                return Ok(result);
            }
        }
        // The real Settings/flag call occurs BEFORE the current hint.length,
        // Paint and remaining original Builder arguments are evaluated.
        let automatic = self.auto_phrase_breaking()?;
        let hint = self.read_fields(|fields| fields.hint.clone());
        let hint = hint.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let end = hint.text().len()?;
        let paint = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).text_paint.clone();
        let builder = crate::native_text_layout::static_layout::Builder::obtain(Some(hint.clone()), TextRange { start: 0, end }, paint, width)?;
        builder.set_alignment(Some(alignment));
        let direction = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).text_direction;
        builder.set_text_direction(direction);
        let (addition, multiplier, pad, fallback, strategy, frequency, justification, maximum) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.spacing_add, fields.spacing_multiplier, fields.include_pad,
                matches!(fields.use_fallback_line_spacing, 1 | 2), fields.break_strategy,
                fields.hyphenation_frequency, fields.justification_mode,
                if fields.max_mode == 1 { fields.maximum } else { i32::MAX })
        };
        builder.set_line_spacing(addition, multiplier).set_include_pad(pad)
            .set_use_line_spacing_from_fallbacks(fallback).set_break_strategy(strategy)
            .set_hyphenation_frequency(frequency).set_justification_mode(justification).set_max_lines(maximum);
        let (style, word_style) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.line_break_style, fields.line_break_word_style)
        };
        builder.set_line_break_config(Some(crate::native_line_break_config::LineBreakConfig::with_auto_phrase(
            style, word_style, automatic)));
        if ellipsize.is_some() {
            // Original mEllipsize is read again at this actual setter.
            let method = truncate_at(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ellipsize);
            builder.set_ellipsize(method).set_ellipsized_width(ellipsis_width);
        }
        builder.build()
    }
}
