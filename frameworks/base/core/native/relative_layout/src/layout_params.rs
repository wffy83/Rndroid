// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/RelativeLayout.java
// Copyright (C) 2006 The Android Open Source Project

//! Original RelativeLayout.LayoutParams, over the same MarginLayoutParams.
use native_handler_runtime::CallbackFailure;
use crate::native_view::{LayoutParamsObject, MarginLayoutParams, RelativeLayoutParams,
    RelativeRulesCopy, ViewContext};
use native_system_resources_client::XmlResourceParser;
use std::sync::{Arc, Mutex};
use crate::native_relative_layout::{rules::*, r};

struct Fields {
    rules: [i32; VERB_COUNT], initial_rules: [i32; VERB_COUNT], position: [i32; 4],
    needs_resolution: bool, rules_changed: bool, rtl_compatibility: bool,
    align_with_parent: bool,
}
/// Original RelativeLayout parameters, retaining the same margin object, live
/// and initial rule arrays, measured edges and RTL-resolution state.
pub struct LayoutParams { margins: MarginLayoutParams, fields: Mutex<Fields> }
impl LayoutParams {
    /// Original width/height constructor with clear rules and default resolution
    /// state; later stores still mutate this same parameter allocation.
    pub fn new(width: i32, height: i32) -> Arc<Self> {
        Self::with_margins(MarginLayoutParams::new(width, height), None)
    }
    pub(super) fn with_margins(margins: MarginLayoutParams, copy: Option<RelativeRulesCopy>) -> Arc<Self> {
        let mut fields = Fields { rules: [0; VERB_COUNT], initial_rules: [0; VERB_COUNT],
            position: [0; 4], needs_resolution: false, rules_changed: false,
            rtl_compatibility: false, align_with_parent: false };
        if let Some(copy) = copy {
            fields.rules = copy.rules; fields.initial_rules = copy.initial_rules;
            fields.rules_changed = copy.rules_changed; fields.rtl_compatibility = copy.rtl_compatibility;
            fields.align_with_parent = copy.align_with_parent;
        }
        Arc::new(Self { margins, fields: Mutex::new(fields) })
    }
    /// # Safety
    /// Same Context and live XML START_TAG through the superclass and suffix.
    pub unsafe fn new_xml(context: &dyn ViewContext, parser: &mut XmlResourceParser)
        -> Result<Arc<Self>, CallbackFailure> {
        let params = Self::with_margins(MarginLayoutParams::new_xml(context, parser)?, None);
        let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attributes = theme.obtain_styled_attributes_xml_classified(
            parser, &r::RELATIVELAYOUT_LAYOUT, 0, 0)?;
        let target = context.application_target_sdk()?;
        let compatibility = target < 17 || context.application_flags()? & 0x0040_0000 == 0;
        params.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .rtl_compatibility = compatibility;
        let count = attributes.get_index_count()?;
        for ordinal in 0..count {
            let index = attributes.get_index(ordinal)?;
            if index == r::RELATIVELAYOUT_LAYOUT_LAYOUT_ALIGNWITHPARENTIFMISSING {
                params.set_align_with_parent(attributes.get_boolean_classified(index, false)?);
                continue;
            }
            let resource_rules = [
                (r::RELATIVELAYOUT_LAYOUT_LAYOUT_TOLEFTOF, LEFT_OF),
                (r::RELATIVELAYOUT_LAYOUT_LAYOUT_TORIGHTOF, RIGHT_OF),
                (r::RELATIVELAYOUT_LAYOUT_LAYOUT_ABOVE, ABOVE),
                (r::RELATIVELAYOUT_LAYOUT_LAYOUT_BELOW, BELOW),
                (r::RELATIVELAYOUT_LAYOUT_LAYOUT_ALIGNBASELINE, ALIGN_BASELINE),
                (r::RELATIVELAYOUT_LAYOUT_LAYOUT_ALIGNLEFT, ALIGN_LEFT),
                (r::RELATIVELAYOUT_LAYOUT_LAYOUT_ALIGNTOP, ALIGN_TOP),
                (r::RELATIVELAYOUT_LAYOUT_LAYOUT_ALIGNRIGHT, ALIGN_RIGHT),
                (r::RELATIVELAYOUT_LAYOUT_LAYOUT_ALIGNBOTTOM, ALIGN_BOTTOM),
                (r::RELATIVELAYOUT_LAYOUT_LAYOUT_TOSTARTOF, START_OF),
                (r::RELATIVELAYOUT_LAYOUT_LAYOUT_TOENDOF, END_OF),
                (r::RELATIVELAYOUT_LAYOUT_LAYOUT_ALIGNSTART, ALIGN_START),
                (r::RELATIVELAYOUT_LAYOUT_LAYOUT_ALIGNEND, ALIGN_END),
            ];
            if let Some((_, verb)) = resource_rules.iter().find(|(attribute, _)| *attribute == index) {
                let value = attributes.get_resource_id_classified(index, 0)?;
                params.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).rules[*verb] = value;
                continue;
            }
            let boolean_rules = [
                (r::RELATIVELAYOUT_LAYOUT_LAYOUT_ALIGNPARENTLEFT, ALIGN_PARENT_LEFT),
                (r::RELATIVELAYOUT_LAYOUT_LAYOUT_ALIGNPARENTTOP, ALIGN_PARENT_TOP),
                (r::RELATIVELAYOUT_LAYOUT_LAYOUT_ALIGNPARENTRIGHT, ALIGN_PARENT_RIGHT),
                (r::RELATIVELAYOUT_LAYOUT_LAYOUT_ALIGNPARENTBOTTOM, ALIGN_PARENT_BOTTOM),
                (r::RELATIVELAYOUT_LAYOUT_LAYOUT_CENTERINPARENT, CENTER_IN_PARENT),
                (r::RELATIVELAYOUT_LAYOUT_LAYOUT_CENTERHORIZONTAL, CENTER_HORIZONTAL),
                (r::RELATIVELAYOUT_LAYOUT_LAYOUT_CENTERVERTICAL, CENTER_VERTICAL),
                (r::RELATIVELAYOUT_LAYOUT_LAYOUT_ALIGNPARENTSTART, ALIGN_PARENT_START),
                (r::RELATIVELAYOUT_LAYOUT_LAYOUT_ALIGNPARENTEND, ALIGN_PARENT_END),
            ];
            if let Some((_, verb)) = boolean_rules.iter().find(|(attribute, _)| *attribute == index) {
                let value = if attributes.get_boolean_classified(index, false)? { -1 } else { 0 };
                params.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).rules[*verb] = value;
            }
        }
        {
            let mut fields = params.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.rules_changed = true;
            fields.initial_rules = fields.rules;
        }
        attributes.recycle_classified()?;
        Ok(params)
    }
    fn resolve(&self, direction: i32) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let relative = [START_OF, END_OF, ALIGN_START, ALIGN_END, ALIGN_PARENT_START, ALIGN_PARENT_END]
            .iter().any(|index| fields.initial_rules[*index] != 0);
        if (fields.needs_resolution || relative) && (fields.rules_changed
            || direction != self.margins.layout_direction()) {
            fields.rules = fields.initial_rules;
            let compatibility = fields.rtl_compatibility;
            for (start, end, left, right) in [
                (ALIGN_START, ALIGN_END, ALIGN_LEFT, ALIGN_RIGHT),
                (START_OF, END_OF, LEFT_OF, RIGHT_OF),
                (ALIGN_PARENT_START, ALIGN_PARENT_END, ALIGN_PARENT_LEFT, ALIGN_PARENT_RIGHT),
            ] {
                if !compatibility && (fields.rules[start] != 0 || fields.rules[end] != 0)
                    && (fields.rules[left] != 0 || fields.rules[right] != 0) {
                    fields.rules[left] = 0; fields.rules[right] = 0;
                }
                let rtl = !compatibility && direction == 1;
                for (relative, absolute) in [(start, if rtl { right } else { left }),
                    (end, if rtl { left } else { right })] {
                    if fields.rules[relative] != 0 {
                        if !compatibility || fields.rules[absolute] == 0 {
                            fields.rules[absolute] = fields.rules[relative];
                        }
                        fields.rules[relative] = 0;
                    }
                }
            }
            fields.rules_changed = false; fields.needs_resolution = false;
        }
        drop(fields);
        self.margins.resolve_layout_direction(direction);
    }
}
impl RelativeLayoutParams for LayoutParams {
    fn rules(&self, direction: Option<i32>) -> [i32; VERB_COUNT] {
        if let Some(direction) = direction { self.resolve(direction); }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).rules
    }
    fn add_rule(&self, verb: i32, subject: i32) -> Result<(), CallbackFailure> {
        let index = verb as usize;
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // Original short-circuit: an invalid verb touches mInitialRules only
        // for relative verbs; all other invalid indices fail at mRules[verb].
        if !fields.needs_resolution && [START_OF, END_OF, ALIGN_START, ALIGN_END,
            ALIGN_PARENT_START, ALIGN_PARENT_END].contains(&index)
            && fields.initial_rules[index] != 0 && subject == 0 {
            fields.needs_resolution = true;
        }
        let slot = fields.rules.get_mut(index).ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds(verb))?;
        *slot = subject;
        fields.initial_rules[index] = subject; fields.rules_changed = true; Ok(())
    }
    fn get_rule(&self, verb: i32) -> Result<i32, CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).rules
            .get(verb as usize).copied().ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds(verb))
    }
    fn align_with_parent(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).align_with_parent
    }
    fn set_align_with_parent(&self, value: bool) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).align_with_parent = value;
    }
    fn position(&self) -> [i32; 4] {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).position
    }
    fn set_position(&self, value: [i32; 4]) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).position = value;
    }
    fn copy_rules(&self) -> RelativeRulesCopy {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        RelativeRulesCopy { rules: fields.rules, initial_rules: fields.initial_rules,
            rules_changed: fields.rules_changed, rtl_compatibility: fields.rtl_compatibility,
            align_with_parent: fields.align_with_parent }
    }
}
impl LayoutParamsObject for LayoutParams {
    fn class_name(&self) -> &'static str { "android.widget.RelativeLayout$LayoutParams" }
    fn base(&self) -> &crate::native_view::LayoutParams { self.margins.base() }
    fn is_frame_layout(&self) -> bool { false }
    fn is_linear_layout(&self) -> bool { false }
    fn margin_fields(&self) -> Option<&MarginLayoutParams> { Some(&self.margins) }
    fn frame_gravity(&self) -> Option<i32> { None }
    fn linear_values(&self) -> Option<(f32, i32)> { None }
    fn relative_layout(&self) -> Option<&dyn RelativeLayoutParams> { Some(self) }
    fn resolve_layout_direction(&self, direction: i32) { self.resolve(direction); }
}
