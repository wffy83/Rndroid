// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original WeakReference<DynamicLayout> watcher. Text may outlive this Layout;
//! that does not keep it alive or turn its callback into a new owner/registry.
use super::*;
use crate::native_spannable::{Editable, SpanChange, SpanObject, SpanWatcher, Spannable, TextChange, TextWatcher};
use crate::native_text_method_offset::{TextUpdateReference, MAP_STRATEGY_CHARACTER};
use std::sync::Weak;

pub(super) struct ChangeWatcher {
    layout: Weak<DynamicLayout>, same: Weak<Self>,
    update: Mutex<Option<TextUpdateReference>>,
}
impl ChangeWatcher {
    pub(super) fn new(layout: &Arc<DynamicLayout>) -> Arc<Self> {
        Arc::new_cyclic(|same| Self { layout: Arc::downgrade(layout), same: same.clone(), update: Mutex::new(None) })
    }
    fn reflow(&self, text: &dyn Text, where_: i32, before: i32, after: i32) -> Result<(), CallbackFailure> {
        match self.layout.upgrade() {
            Some(layout) => unsafe {
                layout.reflow(Some(text), where_, before, after)
            },
            None => {
                if let Some(spannable) = text.spannable() {
                    // The callback receiver itself is strongly retained by its
                    // original span snapshot. This is the SAME removal object.
                    let actual = self.same.upgrade().expect("live actual watcher callback");
                    spannable.remove_span(&Span::new(actual), 0)?;
                }
                Ok(())
            }
        }
    }
    fn transform_and_reflow(&self, text: &dyn Spannable, mut start: i32, mut end: i32)
        -> Result<(), CallbackFailure> {
        let layout = self.layout.upgrade();
        if let Some(layout) = &layout {
            let display = layout.display();
            if let Some(display) = display.as_ref().filter(|text| text.text().offset_mapping().is_some()) {
                let actual = layout.display().ok_or_else(native_throwable_sdk::null_pointer_failure)?.rooted();
                if !actual.resident().same_object(display) { return Err(CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported, "DynamicLayout display read lost its same-point field"))); }
                let mapping = display.text().offset_mapping().expect("same OffsetMapping class");
                start = mapping.original_to_transformed(start, MAP_STRATEGY_CHARACTER)?;
                end = mapping.original_to_transformed(end, MAP_STRATEGY_CHARACTER)?;
            }
        }
        self.reflow(text.as_text(), start, end.wrapping_sub(start), end.wrapping_sub(start))
    }
}
impl TextWatcher for ChangeWatcher {
    fn before_text_changed(&self, _text: &dyn Text, change: TextChange) -> Result<(), CallbackFailure> {
        let layout = self.layout.upgrade();
        if let Some(layout) = &layout {
            let display = layout.display();
            if let Some(display) = display.as_ref().filter(|text| text.text().offset_mapping().is_some()) {
                let actual = layout.display().ok_or_else(native_throwable_sdk::null_pointer_failure)?.rooted();
                if !actual.resident().same_object(display) { return Err(CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported, "DynamicLayout display read lost its same-point field"))); }
                let previous = self.update.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                match previous {
                    None => {
                        let update = TextUpdateReference::new(change.start, change.before, change.after);
                        *self.update.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(update);
                    }
                    Some(update) => unsafe { update.with_fields(|fields| {
                        fields.where_ = change.start; fields.before = change.before; fields.after = change.after;
                    }); },
                }
                // Reread after the original field stores, then release the
                // field monitor before the actual virtual mapping callback.
                let update = self.update.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone().expect("original initialized TextUpdate");
                display.text().offset_mapping().expect("same OffsetMapping class")
                    .original_to_transformed_update(&update)?;
            }
        }
        Ok(())
    }
    fn on_text_changed(&self, text: &dyn Text, change: TextChange) -> Result<(), CallbackFailure> {
        let layout = self.layout.upgrade();
        let (mut where_, mut before, mut after) = (change.start, change.before, change.after);
        if let Some(layout) = &layout {
            let display = layout.display();
            if let Some(display) = display.as_ref().filter(|text| text.text().offset_mapping().is_some()) {
                let actual = layout.display().ok_or_else(native_throwable_sdk::null_pointer_failure)?.rooted();
                if !actual.resident().same_object(display) { return Err(CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported, "DynamicLayout display read lost its same-point field"))); }
                let update = self.update.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                let mapped = update.and_then(|update| unsafe { update.with_fields(|fields| {
                    if fields.where_ >= 0 {
                        let result = Some((fields.where_, fields.before, fields.after));
                        fields.where_ = -1;
                        result
                    } else { None }
                }) });
                if let Some(mapped) = mapped { (where_, before, after) = mapped; }
                else {
                    where_ = 0;
                    before = layout.line_end(layout.line_count()?.wrapping_sub(1))?;
                    // Original field is read again after getLineEnd.
                    after = layout.display().ok_or_else(native_throwable_sdk::null_pointer_failure)?.text().len()?;
                }
            }
        }
        self.reflow(text, where_, before, after)
    }
    fn after_text_changed(&self, _text: &dyn Editable) -> Result<(), CallbackFailure> { Ok(()) }
}
impl SpanWatcher for ChangeWatcher {
    fn on_span_added(&self, text: &dyn Spannable, what: &Span, range: TextRange) -> Result<(), CallbackFailure> {
        if what.matches(SpanKind::UpdateLayout) { self.transform_and_reflow(text, range.start, range.end)?; }
        Ok(())
    }
    fn on_span_removed(&self, text: &dyn Spannable, what: &Span, range: TextRange) -> Result<(), CallbackFailure> {
        if what.matches(SpanKind::UpdateLayout) { self.transform_and_reflow(text, range.start, range.end)?; }
        Ok(())
    }
    fn on_span_changed(&self, text: &dyn Spannable, what: &Span, change: SpanChange) -> Result<(), CallbackFailure> {
        if what.matches(SpanKind::UpdateLayout) {
            let start = if change.old.start > change.old.end { 0 } else { change.old.start };
            self.transform_and_reflow(text, start, change.old.end)?;
            self.transform_and_reflow(text, change.new.start, change.new.end)?;
        }
        Ok(())
    }
}
impl SpanObject for ChangeWatcher {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn text_watcher(&self) -> Option<&dyn TextWatcher> { Some(self) }
    fn span_watcher(&self) -> Option<&dyn SpanWatcher> { Some(self) }
}
