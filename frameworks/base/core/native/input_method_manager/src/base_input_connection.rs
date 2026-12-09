// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BaseInputConnection's original fallback object, not an input-method substitute.
use crate::native_input_method_manager::InputMethodManager;
use native_handler_runtime::CallbackFailure;
use crate::native_editable::{EditableFactory, EditableFactoryObject, NoCopySpan};
use crate::native_spannable::{selection, Editable, PlainText, SpanKind, SpanLease, Spannable,
    SpannableStringBuilder, Text, TextRange, TextLease, TextRef};
use crate::native_view::ViewReference;
use crate::native_key_event::KeyEvent;
use crate::native_input_binding::remote_text::{Query, Reply};
use once_cell::sync::Lazy;
use std::sync::{Arc, Mutex, Weak};

// BaseInputConnection's class-owned original ComposingText marker.
static COMPOSING: Lazy<Arc<NoCopySpan>> = Lazy::new(NoCopySpan::new);
const SPAN_COMPOSING: i32 = 0x100;
const SPAN_POINT_MARK_MASK: i32 = 0x33;
const COMPOSING_FLAGS: i32 = SPAN_COMPOSING | 0x21;
const CANDIDATES_TEXT_STYLE_SPANS: u32 = 0x0101_0230;

/// The default styling cached by each original BaseInputConnection.
#[derive(Default)]
pub struct ComposingSpans(Mutex<Option<Arc<[SpanLease]>>>);

impl ComposingSpans {
    fn get(&self, target: Option<&ViewReference>) -> Result<Option<Arc<[SpanLease]>>, CallbackFailure> {
        if let Some(spans) = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() {
            return Ok(Some(spans));
        }
        let Some(context) = target.and_then(|view| view.view().context()) else { return Ok(None); };
        // The same retained editor or served View supports this synchronous Context lookup.
        let theme = unsafe { context.view_theme()? }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut array = theme.obtain_styled_attributes_null_classified(&[CANDIDATES_TEXT_STYLE_SPANS], 0, 0)?;
        let style = unsafe { crate::native_system_resources::styled_text(&array, 0)? };
        array.recycle_classified()?;
        let Some(spans) = style.as_ref().and_then(|style| style.text().spanned()) else { return Ok(None); };
        let range = TextRange { start: 0, end: spans.len()? };
        let spans: Arc<[SpanLease]> = spans.get_spans_rooted(range, Some(SpanKind::All), true)?.into();
        *self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(spans.clone());
        Ok(Some(spans))
    }
}

/// Removes BaseInputConnection's composing marker and all composing spans from the same Editable.
pub fn remove_composing_spans(content: &dyn Spannable) -> Result<(), CallbackFailure> {
    content.remove_span(&NoCopySpan::span(&COMPOSING), 0)?;
    let spans = content.get_spans_rooted(TextRange { start: 0, end: content.len()? }, Some(SpanKind::All), true)?;
    for span in spans.iter().rev() {
        if content.span_flags(span.span())? & SPAN_COMPOSING != 0 { content.remove_span(span.span(), 0)?; }
    }
    Ok(())
}

/// Original BaseInputConnection.getComposingSpanStart, reading the same class
/// COMPOSING marker through the actual text's virtual getSpanStart.
pub fn get_composing_span_start(text: Option<&dyn Spannable>) -> Result<i32, CallbackFailure> {
    let marker = NoCopySpan::span(&COMPOSING);
    text.ok_or_else(native_throwable_sdk::null_pointer_failure)?.span_start(&marker)
}
/// Original BaseInputConnection.getComposingSpanEnd, not an Editor-local marker.
pub fn get_composing_span_end(text: Option<&dyn Spannable>) -> Result<i32, CallbackFailure> {
    let marker = NoCopySpan::span(&COMPOSING);
    text.ok_or_else(native_throwable_sdk::null_pointer_failure)?.span_end(&marker)
}

fn composing_range(content: &dyn Editable) -> Result<Option<TextRange>, CallbackFailure> {
    let span = content.as_spannable();
    let start = get_composing_span_start(Some(span))?;
    let end = get_composing_span_end(Some(span))?;
    Ok((start != -1 && end != -1).then_some(TextRange { start: start.min(end), end: start.max(end) }))
}

fn replacement_range(content: &dyn Editable) -> Result<TextRange, CallbackFailure> {
    if let Some(composing) = composing_range(content)? {
        remove_composing_spans(content.as_spannable())?;
        return Ok(composing);
    }
    let source = content.as_text();
    let start = selection::get_selection_start(Some(source))?.max(0);
    let end = selection::get_selection_end(Some(source))?.max(0);
    Ok(TextRange { start: start.min(end), end: start.max(end) })
}

fn replace_editable(content: &dyn Editable, range: TextRange, text: Option<&dyn Text>, cursor: i32)
    -> Result<(), CallbackFailure> {
    let position = (if cursor > 0 { cursor.wrapping_add(range.end - 1) }
        else { cursor.wrapping_add(range.start) }).clamp(0, content.len()?);
    // Set the selection before replacement so filters and span relocation
    // operate on the original cursor marker and final accepted text.
    selection::set_selection(content.as_spannable(), position)?;
    let source = text.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    content.replace(range, source, TextRange { start: 0, end: source.len()? })?;
    if cursor == 0 && range.start == range.end {
        selection::set_selection(content.as_spannable(), position)?;
    }
    Ok(())
}

/// BaseInputConnection's committed replacement using the live editor and its filters.
pub fn commit_editable(content: &dyn Editable, text: Option<&TextRef>, cursor: i32)
    -> Result<(), CallbackFailure> {
    replace_editable(content, replacement_range(content)?, text.map(TextRef::text), cursor)
}

/// Replaces the old composing span or selection, preserving application filters and cursor moves.
pub fn set_composing_editable(content: &dyn Editable, text: Option<&TextRef>, cursor: i32,
    defaults: &ComposingSpans, target: Option<&ViewReference>) -> Result<(), CallbackFailure> {
    let destination = replacement_range(content)?;
    let source = text.ok_or_else(native_throwable_sdk::null_pointer_failure)?.text();
    if let Some(spannable) = source.spannable() {
        mark_composing(spannable)?;
        return replace_editable(content, destination, Some(source), cursor);
    }
    let builder = SpannableStringBuilder::new_rooted(source)?;
    let spannable = builder.text().spannable().expect("SpannableStringBuilder");
    if let Some(styles) = defaults.get(target)? {
        let range = TextRange { start: 0, end: spannable.len()? };
        for style in styles.iter() {
            spannable.set_span(style.span().clone(), range, COMPOSING_FLAGS)?;
        }
    }
    mark_composing(spannable)?;
    replace_editable(content, destination, Some(builder.text()), cursor)
}

fn mark_composing(text: &dyn Spannable) -> Result<(), CallbackFailure> {
    let range = TextRange { start: 0, end: text.len()? };
    let marker = NoCopySpan::span(&COMPOSING);
    let spans = text.get_spans_rooted(range, Some(SpanKind::All), true)?;
    for entry in spans.iter().rev() {
        let span = entry.span();
        if span.same_object(&marker) {
            text.remove_span(span, 0)?;
            continue;
        }
        let flags = text.span_flags(span)?;
        if flags & (SPAN_COMPOSING | SPAN_POINT_MARK_MASK) != COMPOSING_FLAGS {
            let span_range = TextRange { start: text.span_start(span)?, end: text.span_end(span)? };
            text.set_span(span.clone(), span_range, (flags & !SPAN_POINT_MARK_MASK) | COMPOSING_FLAGS)?;
        }
    }
    text.set_span(marker, range, COMPOSING_FLAGS)
}

/// BaseInputConnection's original composing range update on the current editable.
pub(crate) fn mark_composing_region(content: &dyn Editable, start: i32, end: i32,
    defaults: &ComposingSpans, target: Option<&ViewReference>) -> Result<(), CallbackFailure> {
    let text = content.as_spannable();
    remove_composing_spans(text)?;
    let len = content.len()?;
    let range = TextRange { start: start.min(end).clamp(0, len), end: start.max(end).clamp(0, len) };
    if let Some(styles) = defaults.get(target)? {
        for style in styles.iter() { text.set_span(style.span().clone(), range, COMPOSING_FLAGS)?; }
    }
    text.set_span(NoCopySpan::span(&COMPOSING), range, COMPOSING_FLAGS)
}

/// BaseInputConnection's original selection operation on an already selected editor.
pub fn set_editable_selection(content: &dyn Editable, start: i32, end: i32) -> Result<(), CallbackFailure> {
    let length = content.len()?;
    if !(0..=length).contains(&start) || !(0..=length).contains(&end) { return Ok(()); }
    let buffer = content.as_spannable();
    if start == end && crate::native_text_method_meta::get_meta_state(Some(content.as_text()),
        crate::native_text_method_meta::SELECTING)? != 0 {
        selection::extend_selection(buffer, start)
    } else {
        selection::set_selection_range(buffer, start, end)
    }
}

/// BaseInputConnection.deleteSurroundingText on this same UTF-16 buffer, keeping
/// the selection and composing region and respecting the Editable's filters.
pub fn delete_surrounding_editable(content: &dyn Editable, before: i32, after: i32)
    -> Result<bool, CallbackFailure> {
    let source = content.as_text();
    let first = selection::get_selection_start(Some(source))?;
    let last = selection::get_selection_end(Some(source))?;
    if first == -1 || last == -1 { return Ok(false); }
    let mut start = first.min(last);
    let mut end = first.max(last);
    if let Some(composing) = composing_range(content)? {
        start = start.min(composing.start);
        end = end.max(composing.end);
    }
    let empty = PlainText::from_owned(Vec::new());
    let no_text = TextRange { start: 0, end: 0 };
    if before > 0 {
        let from = start.wrapping_sub(before).max(0);
        if start >= 0 && start - from > 0 {
            content.replace(TextRange { start: from, end: start }, empty.text(), no_text)?;
            end = end.wrapping_sub(start - from);
        }
    }
    if after > 0 {
        let to = end.wrapping_add(after).min(content.len()?);
        if end >= 0 && to > end {
            content.replace(TextRange { start: end, end: to }, empty.text(), no_text)?;
        }
    }
    Ok(true)
}

/// Original code-point deletion, rejecting half-surrogates before making either edit.
pub fn delete_code_points_editable(content: &dyn Editable, before: i32, after: i32)
    -> Result<bool, CallbackFailure> {
    let text = content.as_text();
    let start = selection::get_selection_start(Some(text))?;
    let end = selection::get_selection_end(Some(text))?;
    let (mut start, mut end) = (start.min(end), start.max(end));
    if let Some(composing) = composing_range(content)? {
        start = start.min(composing.start);
        end = end.max(composing.end);
    }
    if start < 0 || end < 0 { return Ok(true); }
    let Some(from) = walk_code_points(text, start, before.max(0), false)? else { return Ok(true); };
    let Some(to) = walk_code_points(text, end, after.max(0), true)? else { return Ok(true); };
    let empty = PlainText::from_owned(Vec::new());
    let no_text = TextRange { start: 0, end: 0 };
    let deleted = start - from;
    if deleted > 0 {
        content.replace(TextRange { start: from, end: start }, empty.text(), no_text)?;
    }
    if to > end {
        content.replace(TextRange { start: end - deleted, end: to - deleted }, empty.text(), no_text)?;
    }
    Ok(true)
}

fn walk_code_points(text: &dyn Text, mut offset: i32, count: i32, forward: bool)
    -> Result<Option<i32>, CallbackFailure> {
    let limit = text.len()?;
    if !(0..=limit).contains(&offset) { return Ok(None); }
    let direction = if forward { 1 } else { -1 };
    let (first_half, second_half) = if forward {
        (0xd800..=0xdbff, 0xdc00..=0xdfff)
    } else {
        (0xdc00..=0xdfff, 0xd800..=0xdbff)
    };
    let mut remaining = count;
    while remaining > 0 {
        let index = if forward { offset } else { offset - 1 };
        if !(0..limit).contains(&index) { break; }
        let first = text.char_at(index)?;
        let width = if first_half.contains(&first) {
            let second = index + direction;
            if !(0..limit).contains(&second) || !second_half.contains(&text.char_at(second)?) {
                return Ok(None);
            }
            2
        } else if second_half.contains(&first) {
            return Ok(None);
        } else {
            1
        };
        offset += direction * width;
        remaining -= 1;
    }
    Ok(Some(offset))
}

// Original constructor state; registration does not call editor operations.
#[allow(dead_code)]
pub(in crate::native_input_method_manager) struct BaseInputConnection {
    // Inward member edge. An escaping RemoteInputConnection Binder roots the
    // same IMM, so the Base connection cannot close a permanent self-cycle.
    pub(in crate::native_input_method_manager) input_method_manager: Weak<InputMethodManager>,
    pub(in crate::native_input_method_manager) fallback_mode: bool,
    // This original field owns the actual independently accepted Factory
    // result. Keep its existing dynamic source instead of reissuing on reads.
    editable: Mutex<Option<TextLease>>,
    composing_spans: ComposingSpans,
}

// Same original BaseInputConnection implementation of the Framework-local
// InputConnection facet; no second editable or interpretation of a Binder token.
impl crate::native_input_binding::InputConnection for BaseInputConnection {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn report_fullscreen_mode(&self, _enabled: bool) -> Result<bool, CallbackFailure> {
        Ok(true)
    }
    fn finish_composing_text(&self) -> Result<bool, CallbackFailure> {
        BaseInputConnection::finish_composing_text(self)
    }
    fn set_composing_text(&self, text: Option<&TextRef>, cursor: i32) -> Result<bool, CallbackFailure> {
        if let Some(content) = self.get_editable()? {
            let editable = content.text().editable().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let view = self.composing_target();
            self.begin_batch_edit();
            let edit = set_composing_editable(editable, text, cursor, &self.composing_spans, view.as_ref());
            self.end_batch_edit();
            edit?;
        }
        Ok(true)
    }
    fn set_composing_region(&self, start: i32, end: i32) -> Result<bool, CallbackFailure> {
        if let Some(content) = self.get_editable()? {
            let view = self.composing_target();
            let editable = content.text().editable().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.begin_batch_edit();
            let changed = mark_composing_region(editable, start, end, &self.composing_spans, view.as_ref())
                .and_then(|()| self.send_current_text());
            self.end_batch_edit();
            changed?;
        }
        Ok(true)
    }
    fn set_selection(&self, start: i32, end: i32) -> Result<bool, CallbackFailure> {
        let Some(content) = self.get_editable()? else { return Ok(false); };
        let editable = content.text().editable().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        set_editable_selection(editable, start, end)?;
        Ok(true)
    }

    fn perform_editor_action(&self, _action: i32) -> Result<bool, CallbackFailure> {
        dispatch_default_editor_action(|event| self.send_key_event(Some(event)).map(|_| ()))?;
        Ok(true)
    }

    fn query_text(&self, query: Query) -> Result<Reply, CallbackFailure> {
        validate_text_query(query)?;
        if matches!(query, Query::Extracted { .. }) { return Ok(Reply::Extracted(None)); }
        if self.fallback_mode && matches!(query, Query::CapsMode { .. }) {
            return Ok(Reply::CapsMode(0));
        }
        if let Query::Surrounding { before, after, flags } = query {
            return collect_surrounding_text(self, before, after, flags);
        }
        let Some(content) = self.get_editable()? else { return Ok(query.unavailable()); };
        query_editable(content.text(), query)
    }
    fn commit_text(&self, text: Option<&TextRef>, cursor: i32) -> Result<bool, CallbackFailure> {
        if let Some(content) = self.get_editable()? {
            let editable = content.text().editable().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.begin_batch_edit();
            commit_editable(editable, text, cursor)?;
            self.end_batch_edit();
        }
        self.send_current_text()?;
        Ok(true)
    }
    fn begin_batch_edit(&self) -> Result<bool, CallbackFailure> {
        Ok(BaseInputConnection::begin_batch_edit(self))
    }
    fn end_batch_edit(&self) -> Result<bool, CallbackFailure> {
        Ok(BaseInputConnection::end_batch_edit(self))
    }
    fn send_key_event(&self, event: Option<Arc<crate::native_key_event::KeyEvent>>)
        -> Result<bool, CallbackFailure> {
        let manager = self.input_method_manager.upgrade()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { manager.dispatch_key_event_from_input_method(None, event)?; }
        Ok(false)
    }

    fn delete_surrounding_text(&self, before: i32, after: i32) -> Result<bool, CallbackFailure> {
        let Some(content) = self.get_editable()? else { return Ok(false); };
        let editable = content.text().editable().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.begin_batch_edit();
        let accepted = delete_surrounding_editable(editable, before, after)?;
        self.end_batch_edit();
        Ok(accepted)
    }
    fn delete_surrounding_text_in_code_points(&self, before: i32, after: i32) -> Result<bool, CallbackFailure> {
        let Some(content) = self.get_editable()? else { return Ok(false); };
        let editable = content.text().editable().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.begin_batch_edit();
        let accepted = delete_code_points_editable(editable, before, after)?;
        self.end_batch_edit();
        Ok(accepted)
    }
    fn close_connection(&self) -> Result<(), CallbackFailure> {
        BaseInputConnection::close_connection(self)
    }
}

pub(crate) fn validate_text_query(query: Query) -> Result<(), CallbackFailure> {
    if query.invalid_length().is_some() {
        return Err(native_throwable_sdk::illegal_argument_message(None));
    }
    Ok(())
}

pub(crate) fn query_editable(content: &dyn Text, query: Query) -> Result<Reply, CallbackFailure> {
    use crate::native_editor_info::surrounding_text::SurroundingText;
    use crate::native_text_utils::caps_mode;
    let first = selection::get_selection_start(Some(content))?;
    let last = selection::get_selection_end(Some(content))?;
    let start = first.min(last);
    let end = first.max(last);
    let (range, flags) = match query {
        Query::Before { length, flags } => {
            if start <= 0 { return Ok(Reply::Text(Some(PlainText::from_owned(Vec::new()).rooted()))); }
            (TextRange { start: start.saturating_sub(length).max(0), end: start }, flags)
        }
        Query::After { length, flags } => {
            let end = end.max(0);
            (TextRange { start: end, end: end.saturating_add(length).min(content.len()?) }, flags)
        }
        Query::Selected { flags } => {
            if start < 0 || start == end { return Ok(Reply::Text(None)); }
            (TextRange { start, end }, flags)
        }
        Query::CapsMode { modes } => return caps_mode(content, start, modes).map(Reply::CapsMode),
        Query::Extracted { .. } => return Ok(Reply::Extracted(None)),
        Query::Surrounding { before, after, flags } => {
            if start < 0 { return Ok(Reply::Surrounding(None)); }
            let head = start.saturating_sub(before).max(0);
            let tail = end.saturating_add(after).min(content.len()?);
            let text = slice_query_text(content, TextRange { start: head, end: tail }, flags)?;
            let value = SurroundingText::new(text, start - head, end - head, head)?;
            return Ok(Reply::Surrounding(Some(Arc::new(value))));
        }
    };
    slice_query_text(content, range, flags).map(|text| Reply::Text(Some(text)))
}

fn slice_query_text(content: &dyn Text, range: TextRange, flags: i32) -> Result<TextLease, CallbackFailure> {
    if flags & 1 != 0 {
        content.sub_sequence(range)
    } else {
        let value = unsafe { crate::native_text_utils::substring_borrowed(Some(content), range)? };
        Ok(PlainText::from_owned(Arc::unwrap_or_clone(value)).rooted())
    }
}

fn collect_surrounding_text(connection: &dyn crate::native_input_binding::InputConnection, before: i32, after: i32, flags: i32)
    -> Result<Reply, CallbackFailure> {
    use crate::native_editor_info::surrounding_text::SurroundingText;
    use crate::native_spannable::SpannedString;
    let Reply::Text(Some(before)) = connection.query_text(Query::Before { length: before, flags })? else {
        return Ok(Reply::Surrounding(None));
    };
    let Reply::Text(Some(after)) = connection.query_text(Query::After { length: after, flags })? else {
        return Ok(Reply::Surrounding(None));
    };
    let selected = match connection.query_text(Query::Selected { flags })? {
        Reply::Text(Some(text)) => text,
        _ => PlainText::from_owned(Vec::new()).rooted(),
    };
    let start = before.text().len()?;
    let end = start.wrapping_add(selected.text().len()?);
    let pieces = [before.text(), selected.text(), after.text()];
    let value = if pieces.iter().any(|text| text.spanned().is_some()) {
        let builder = SpannableStringBuilder::new_empty()?;
        for text in pieces { builder.append(text, TextRange { start: 0, end: text.len()? })?; }
        SpannedString::new_rooted(builder.as_ref(), false)?
    } else {
        let mut value = Vec::new();
        for text in pieces { value.extend_from_slice(text.string_value()?.as_slice()); }
        PlainText::from_owned(value).rooted()
    };
    Ok(Reply::Surrounding(Some(Arc::new(SurroundingText::new(value, start, end, -1)?))))
}

/// Original generated Enter pair for an IME action without dedicated editor handling.
pub(crate) fn dispatch_default_editor_action(
    mut dispatch: impl FnMut(Arc<KeyEvent>) -> Result<(), CallbackFailure>,
) -> Result<(), CallbackFailure> {
    const KEYCODE_ENTER: i32 = 66;
    const VIRTUAL_KEYBOARD: i32 = -1;
    const SOURCE_KEYBOARD: i32 = 0x101;
    const FLAGS: i32 = 0x2 | 0x4 | 0x10;
    let event_time = native_handler_runtime::uptime_millis() as i64;
    dispatch(KeyEvent::new(event_time, event_time, 0, KEYCODE_ENTER, 0, 0,
        VIRTUAL_KEYBOARD, 0, FLAGS, SOURCE_KEYBOARD))?;
    let down_time = native_handler_runtime::uptime_millis() as i64;
    dispatch(KeyEvent::new(down_time, event_time, 1, KEYCODE_ENTER, 0, 0,
        VIRTUAL_KEYBOARD, 0, FLAGS, SOURCE_KEYBOARD))
}

#[allow(dead_code)]
impl BaseInputConnection {
    fn composing_target(&self) -> Option<ViewReference> {
        self.input_method_manager.upgrade().and_then(|manager| {
            let _monitor = manager.h_monitor.lock();
            let fields = manager.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.cur_root_view.as_ref().and_then(|_| fields.served_view.clone())
        })
    }

    pub(in crate::native_input_method_manager) fn new_inward(manager: &Arc<InputMethodManager>, full_editor: bool) -> Self {
        Lazy::force(&COMPOSING);
        Self { input_method_manager: Arc::downgrade(manager), fallback_mode: !full_editor,
            editable: Mutex::new(None), composing_spans: ComposingSpans::default() }
    }

    pub(in crate::native_input_method_manager) fn get_editable(&self) -> Result<Option<TextLease>, CallbackFailure> {
        if self.editable.lock().unwrap_or_else(|error| error.into_inner()).is_none() {
            let empty = PlainText::from_owned(Vec::new());
            let factory_result = EditableFactory::get_instance().new_editable(Some(empty.text()))?;
            let retired = std::mem::replace(&mut *self.editable.lock().unwrap_or_else(|error| error.into_inner()),
                factory_result);
            drop(retired);
            // Publish before Selection just like the original assignment. Read
            // the same live mEditable, with no Base field guard across its call.
            let editable = self.editable.lock().unwrap_or_else(|error| error.into_inner()).clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let editable = editable.text().spannable().ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Unsupported, "original Editable factory returned no Spannable facet")))?;
            crate::native_editable::set_selection(editable, 0)?;
        }
        let editable = self.editable.lock().unwrap_or_else(|error| error.into_inner()).clone();
        Ok(editable)
    }
    pub(in crate::native_input_method_manager) fn finish_composing_text(&self) -> Result<bool, CallbackFailure> {
        if let Some(content) = self.get_editable()? {
            self.begin_batch_edit();
            let content = content.text().spannable().ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Unsupported, "original Editable factory returned no Spannable facet")))?;
            remove_composing_spans(content)?;
            self.send_current_text()?;
            self.end_batch_edit();
            self.end_composing_region_edit_internal();
        }
        Ok(true)
    }

    pub(in crate::native_input_method_manager) fn close_connection(&self) -> Result<(), CallbackFailure> {
        // BaseInputConnection inherits InputConnection.setImeConsumesInput's default.
        self.finish_composing_text().map(|_| ())
    }
    fn send_current_text(&self) -> Result<(), CallbackFailure> {
        if !self.fallback_mode { return Ok(()); }
        if let Some(content) = self.get_editable()? {
            if content.text().len()? == 0 { return Ok(()); }
            // No text-changing operation has been exposed by this fallback.
            // A later positive producer requires real KeyCharacterMap/events.
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "BaseInputConnection nonempty fallback KeyCharacterMap/key-event transport is not yet paired")));
        }
        Ok(())
    }
    fn end_composing_region_edit_internal(&self) {}

    // Exact original BaseInputConnection defaults; these are not fabricated
    // successful input/edit operations. Editing/getEditable and key transport
    // require their actual shared text and View consumers before exposure.
    pub(in crate::native_input_method_manager) fn begin_batch_edit(&self) -> bool { false }
    pub(in crate::native_input_method_manager) fn end_batch_edit(&self) -> bool { false }
    pub(in crate::native_input_method_manager) fn perform_context_menu_action(&self, _id: i32) -> bool { false }
    pub(in crate::native_input_method_manager) fn perform_private_command(&self, _action: Option<&[u16]>,
        _data: Option<&crate::native_bundle::Bundle>) -> bool { false }
    pub(in crate::native_input_method_manager) fn request_cursor_updates(&self, _mode: i32) -> bool { false }
}
