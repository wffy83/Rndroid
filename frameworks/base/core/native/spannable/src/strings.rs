// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original immutable String markup and mutable SpannableString markup tables.
//! No copied span class hierarchy, reflected arrays or alternate text engine.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use crate::native_text_style_interfaces::{StyleText, StyleSpanned};
use std::sync::Mutex;

pub(in crate::native_spannable) fn oom() -> CallbackFailure { native_throwable_sdk::out_of_memory_failure() }
pub(in crate::native_spannable) fn copy_chars(text: &[u16]) -> Result<Vec<u16>, CallbackFailure> {
    let mut output = Vec::new();
    output.try_reserve_exact(text.len()).map_err(|_| oom())?;
    output.extend_from_slice(text);
    Ok(output)
}
pub(in crate::native_spannable) fn check_range(operation: &str, range: TextRange, len: i32) -> Result<(), CallbackFailure> {
    let reason = if range.end < range.start { "has end before start".to_owned() }
        else if range.start > len || range.end > len { format!("ends beyond length {len}") }
        else if range.start < 0 || range.end < 0 { "starts before 0".to_owned() }
        else { return Ok(()); };
    let message = format!("{operation} ({} ... {}) {reason}", range.start, range.end)
        .to_utf16_vec();
    Err(native_throwable_sdk::index_out_of_bounds_message(Some(&message)))
}
fn read_char(text: &[u16], index: i32) -> Result<u16, CallbackFailure> {
    if index < 0 || index as usize >= text.len() {
        return Err(native_throwable_sdk::string_index_out_of_bounds_message(Some(
            &format!("length={}; index={index}", text.len()).to_utf16_vec())));
    }
    Ok(text[index as usize])
}
fn get_chars(text: &[u16], range: TextRange, destination: &mut [u16], offset: i32)
    -> Result<(), CallbackFailure> {
    if range.start < 0 || range.start > range.end || range.end as usize > text.len() {
        return Err(native_throwable_sdk::string_index_out_of_bounds_message(Some(
            &format!("begin {}, end {}, length {}", range.start, range.end, text.len())
                .to_utf16_vec())));
    }
    let length = (range.end - range.start) as usize;
    let error = if offset < 0 { Some(format!("dstBegin < 0. dstBegin={offset}")) }
        else if offset as usize > destination.len() {
            Some(format!("dstBegin > dst.length. dstBegin={offset}, dst.length={}", destination.len()))
        } else if length > destination.len() - offset as usize {
            Some(format!("n > dst.length - dstBegin. n={length}, dst.length={}dstBegin={offset}", destination.len()))
        } else { None };
    if let Some(message) = error {
        return Err(native_throwable_sdk::array_index_out_of_bounds_message(Some(
            &message.to_utf16_vec())));
    }
    destination[offset as usize..offset as usize + length]
        .copy_from_slice(&text[range.start as usize..range.end as usize]);
    Ok(())
}
fn string_range(range: TextRange, length: usize) -> Result<(), CallbackFailure> {
    if range.start < 0 || range.end < range.start || range.end as usize > length {
        return Err(native_throwable_sdk::string_index_out_of_bounds_message(Some(
            &format!("begin {}, end {}, length {length}", range.start, range.end)
                .to_utf16_vec())));
    }
    Ok(())
}

/// Immutable text data with the actual native Text/Span instance held by TextRef.
/// Cloning a TextRef retains that same instance. Sharing its UTF-16 buffer with
/// a separately constructed text does not merge the two native instances.
pub struct PlainText { string: SharedUtf16 }
impl PlainText {
    /// Accepts newly produced UTF-16 values without another character copy.
    pub fn from_owned(units: Vec<u16>) -> TextRef { Self::from_value(Arc::new(units)) }
    /// A new native text projection; the immutable value remains shared.
    pub fn from_value(string: SharedUtf16) -> TextRef { TextRef::new(Arc::new(Self { string })) }
    /// Borrows the immutable units of this original String.
    pub(crate) fn units(&self) -> &[u16] { self.string.as_slice() }
}
impl StyleText for PlainText {
    fn len(&self) -> Result<i32, CallbackFailure> { Ok(self.string.as_slice().len() as i32) }
    fn char_at(&self, index: i32) -> Result<u16, CallbackFailure> { read_char(&self.string.as_slice(), index) }
    fn style_spans(&self) -> Option<&dyn StyleSpanned> { None }
}
impl SpanObject for PlainText {
    fn as_any(&self) -> &dyn Any { self }
    fn text_value(&self) -> Option<&dyn Text> { Some(self) }
    fn object_hash(&self) -> Result<i32, CallbackFailure> { Ok(text_utils::string_hash(&self.string.as_slice())) }
    fn object_equals(&self, other: Option<&dyn SpanObject>) -> Result<bool, CallbackFailure> {
        Ok(other.and_then(|other| other.as_any().downcast_ref::<Self>())
            .map_or(false, |other| self.string.as_slice() == other.string.as_slice()))
    }
}
impl Text for PlainText {
    fn as_any(&self) -> &dyn Any { self }
    fn as_style_text(&self) -> &dyn StyleText { self }
    fn bulk_chars(&self) -> bool { true }
    fn len(&self) -> Result<i32, CallbackFailure> { Ok(self.string.as_slice().len() as i32) }
    fn char_at(&self, index: i32) -> Result<u16, CallbackFailure> { read_char(&self.string.as_slice(), index) }
    fn get_chars(&self, range: TextRange, destination: &mut [u16], offset: i32)
        -> Result<(), CallbackFailure> { get_chars(&self.string.as_slice(), range, destination, offset) }
    fn get_chars_into(&self, range: TextRange, destination: &CharacterArray, offset: i32)
        -> Result<(), CallbackFailure> {
        let mut destination = destination.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        get_chars(&self.string.as_slice(), range, &mut destination, offset)
    }
    fn to_utf16(&self) -> Result<Vec<u16>, CallbackFailure> { copy_chars(&self.string.as_slice()) }
    fn string_value(&self) -> Result<Arc<Vec<u16>>, CallbackFailure> { Ok(self.string.clone()) }
    fn sub_sequence(&self, range: TextRange) -> Result<TextLease, CallbackFailure> {
        string_range(range, self.string.as_slice().len())?;
        // Existing callers consume subsequences as text values. Full range
        // shares the data; it does not manufacture a Java String identity.
        if range.start == 0 && range.end == self.string.as_slice().len() as i32 {
            return Ok(PlainText::from_value(self.string.clone()).rooted());
        }
        Ok(PlainText::from_owned(copy_chars(&self.string.as_slice()[range.start as usize..range.end as usize])?).rooted())
    }
}

#[derive(Clone)]
pub(in crate::native_spannable) struct Entry {
    pub span: Span,
    pub range: TextRange,
    pub flags: i32,
    pub order: i32,
}
pub(in crate::native_spannable) fn copy_entries(entries: &[Entry]) -> Result<Vec<Entry>, CallbackFailure> {
    let mut output = Vec::new();
    output.try_reserve_exact(entries.len()).map_err(|_| oom())?;
    output.extend_from_slice(entries);
    Ok(output)
}
pub(in crate::native_spannable) fn overlaps(span: TextRange, query: TextRange) -> bool {
    span.start <= query.end && span.end >= query.start
        && (span.start == span.end || query.start == query.end
            || (span.start != query.end && span.end != query.start))
}
pub(in crate::native_spannable) fn query(entries: &[Entry], range: TextRange, kind: SpanKind, insertion: bool)
    -> Result<Vec<Span>, CallbackFailure> {
    let mut selected = Vec::new();
    for entry in entries {
        if overlaps(entry.range, range) && entry.span.matches(kind) {
            selected.try_reserve(1).map_err(|_| oom())?;
            selected.push(entry);
        }
    }
    selected.sort_by(|left, right| (right.flags & 0x00ff0000).cmp(&(left.flags & 0x00ff0000))
        .then_with(|| if insertion { left.order.cmp(&right.order) } else { std::cmp::Ordering::Equal }));
    let mut spans = Vec::new();
    spans.try_reserve_exact(selected.len()).map_err(|_| oom())?;
    for entry in selected { spans.push(entry.span.materialize()?); }
    Ok(spans)
}
pub(in crate::native_spannable) fn span_range(entries: &[Entry], identity: usize) -> Option<TextRange> {
    entries.iter().rev().find(|entry| entry.span.identity() == identity).map(|entry| entry.range)
}
pub(in crate::native_spannable) fn transition(entries: &[Entry], start: i32, mut limit: i32, kind: Option<SpanKind>) -> i32 {
    let kind = kind.unwrap_or(SpanKind::All);
    for entry in entries {
        if !entry.span.is_null() && entry.span.matches(kind) {
            if entry.range.start > start && entry.range.start < limit { limit = entry.range.start; }
            if entry.range.end > start && entry.range.end < limit { limit = entry.range.end; }
        }
    }
    limit
}
pub(in crate::native_spannable) fn paragraph_invalid(text: &[u16], point: i32) -> bool {
    point != 0 && point != text.len() as i32 && text[point as usize - 1] != b'\n' as u16
}
fn paragraph_check(text: &[u16], range: TextRange, flags: i32) -> Result<(), CallbackFailure> {
    if flags & 0x33 != 0x33 { return Ok(()); }
    for (kind, point) in [("start", range.start), ("end", range.end)] {
        if paragraph_invalid(text, point) {
            // Preserve the original char concatenation, including an isolated
            // surrogate; no UTF8 conversion/paragraph-boundary substitute.
            let mut message = format!("PARAGRAPH span must {kind} at paragraph boundary ({point} follows ")
                .to_utf16_vec();
            message.push(text[point as usize - 1]); message.push(b')' as u16);
            return Err(native_throwable_sdk::runtime_exception_message(Some(&message)));
        }
    }
    Ok(())
}

fn initial(source: &dyn Text, range: TextRange, ignore_no_copy: bool)
    -> Result<(SharedUtf16, Vec<Entry>, Vec<SpanLease>), CallbackFailure> {
    let whole_source = range.start == 0 && range.end == source.len()?;
    let source_string = source.string_value()?;
    let string = if whole_source { source_string } else {
        string_range(range, source_string.as_slice().len())?;
        Arc::new(copy_chars(&source_string.as_slice()[range.start as usize..range.end as usize])?)
    };
    let units = string.as_slice();
    let mut entries = Vec::new(); let mut sources = Vec::new();
    let internal = source.as_any().downcast_ref::<SpannableString>()
        .map(|source| source.snapshot().1)
        .or_else(|| source.as_any().downcast_ref::<SpannedString>().map(|source| source.entries.clone()));
    let result: Result<(), CallbackFailure> = (|| {
        if let Some(internal) = &internal {
            sources.try_reserve_exact(internal.len()).map_err(|_| oom())?;
            for entry in internal.iter() { sources.push(entry.span.rooted()?); }
            for entry in internal.iter() {
                if !overlaps(entry.range, range) || (ignore_no_copy && entry.span.matches(SpanKind::NoCopy)) { continue; }
                let span_range = TextRange { start: entry.range.start.max(range.start) - range.start,
                    end: entry.range.end.min(range.end) - range.start };
                if entry.flags & 0x33 == 0x33 && (paragraph_invalid(&units, span_range.start)
                    || paragraph_invalid(&units, span_range.end)) { continue; }
                entries.try_reserve(1).map_err(|_| oom())?;
                entries.push(Entry { span: entry.span.materialize()?, range: span_range,
                    flags: entry.flags, order: entries.len() as i32 });
            }
            return Ok(());
        }
        if let Some(spanned) = source.spanned() {
            sources = spanned.get_spans_rooted(range, Some(SpanKind::All), true)?;
            for rooted in &sources {
                let span = rooted.span();
                if ignore_no_copy && span.object().no_copy() { continue; }
                let start = spanned.span_start(span)?.max(range.start) - range.start;
                let end = spanned.span_end(span)?.min(range.end) - range.start;
                let flags = spanned.span_flags(span)?;
                check_range("setSpan", TextRange { start, end }, units.len() as i32)?;
                if flags & 0x33 == 0x33 && (paragraph_invalid(&units, start) || paragraph_invalid(&units, end)) { continue; }
                entries.try_reserve(1).map_err(|_| oom())?;
                entries.push(Entry { span: span.clone(), range: TextRange { start, end }, flags, order: entries.len() as i32 });
            }
        }
        Ok(())
    })();
    match result {
        Ok(()) => Ok((string, entries, sources)),
        Err(error) => Err(error),
    }
}

struct Table { revision: u64, entries: Arc<Vec<Entry>> }
/// Original SpannableString: immutable character contents, mutable shared markup.
pub struct SpannableString { string: SharedUtf16, table: Mutex<Table> }
impl SpannableString {
    /// Independently accepts this same newly constructed original buffer.
    /// Existing published values require their actual selected data input.
    pub fn new_rooted(source: &dyn Text, ignore_no_copy: bool) -> Result<TextLease, CallbackFailure> {
        Self::new_with_source(source, ignore_no_copy).map(|(_value, source)| source)
    }
    /// Returns the same typed private constructor allocation together with its
    /// completed independent source. Resident owners store only the typed Arc.
    pub fn new_with_source(source: &dyn Text, ignore_no_copy: bool)
        -> Result<(Arc<Self>, TextLease), CallbackFailure> {
        Self::from_range_with_source(source, TextRange { start: 0, end: source.len()? }, ignore_no_copy)
    }
    /// Original whole-source constructor with its specified NoCopy behavior.
    pub fn new(source: &dyn Text, ignore_no_copy: bool) -> Result<Arc<Self>, CallbackFailure> {
        Self::from_range(source, TextRange { start: 0, end: source.len()? }, ignore_no_copy)
    }
    /// Original explicit source slice; no source callback is repeated.
    pub fn from_range(source: &dyn Text, range: TextRange, ignore_no_copy: bool)
        -> Result<Arc<Self>, CallbackFailure> {
        Self::construct(source, range, ignore_no_copy).map(|(value, _sources)| value)
    }
    /// Completes the new slice's source while all original accepted copy spans
    /// still live on this same constructor stack, including failure RETURN.
    pub fn from_range_rooted(source: &dyn Text, range: TextRange, ignore_no_copy: bool)
        -> Result<TextLease, CallbackFailure> {
        Self::from_range_with_source(source, range, ignore_no_copy).map(|(_value, source)| source)
    }
    /// Same typed slice and completed source, with one original span query.
    pub fn from_range_with_source(source: &dyn Text, range: TextRange, ignore_no_copy: bool)
        -> Result<(Arc<Self>, TextLease), CallbackFailure> {
        let (value, _sources) = Self::construct(source, range, ignore_no_copy)?;
        let lease = TextRef::new(value.clone()).rooted();
        Ok((value, lease))
    }
    fn construct(source: &dyn Text, range: TextRange, ignore_no_copy: bool)
        -> Result<(Arc<Self>, Vec<SpanLease>), CallbackFailure> {
        let (string, entries, sources) = initial(source, range, ignore_no_copy)?;
        Ok((Arc::new(Self { string, table: Mutex::new(Table { revision: 0, entries: Arc::new(entries) }) }), sources))
    }
    fn snapshot(&self) -> (u64, Arc<Vec<Entry>>) {
        let fields = self.table.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        (fields.revision, fields.entries.clone())
    }
    fn commit(&self, revision: u64, entries: Vec<Entry>) -> Result<bool, CallbackFailure> {
        let entries = Arc::new(entries);
        let mut fields = self.table.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.revision != revision { drop(fields); return Ok(false); }
        let old = std::mem::replace(&mut fields.entries, entries);
        fields.revision = fields.revision.wrapping_add(1);
        drop(fields); drop(old);
        Ok(true)
    }
    fn notify(&self, what: &Span, old: Option<TextRange>, new: Option<TextRange>)
        -> Result<(), CallbackFailure> {
        let query_range = match (old, new) {
            (Some(old), Some(new)) => TextRange { start: old.start.min(new.start), end: old.end.max(new.end) },
            (Some(range), _) | (_, Some(range)) => range,
            _ => return Ok(()),
        };
        let snapshot = self.get_spans_rooted(query_range, Some(SpanKind::SpanWatcher), true)?;
        // All original array targets are strong before any callback can remove
        // a subsequent target. Neither table nor root monitor crosses callbacks.
        for recipient in &snapshot {
            recipient.call_in_borrow(|span, borrow| {
                let watcher = span.span_watcher().expect("actual queried SpanWatcher");
                match (old, new) {
                    (Some(old), Some(new)) => watcher.on_span_changed_in_borrow(self, what, SpanChange { old, new }, borrow),
                    (Some(range), None) => watcher.on_span_removed_in_borrow(self, what, range, borrow),
                    (None, Some(range)) => watcher.on_span_added_in_borrow(self, what, range, borrow),
                    _ => Ok(()),
                }
            })?;
        }
        Ok(())
    }
}
impl StyleText for SpannableString {
    fn len(&self) -> Result<i32, CallbackFailure> { Ok(self.string.as_slice().len() as i32) }
    fn char_at(&self, index: i32) -> Result<u16, CallbackFailure> { read_char(&self.string.as_slice(), index) }
    fn style_spans(&self) -> Option<&dyn StyleSpanned> { Some(self) }
}
impl SpanObject for SpannableString {
    fn as_any(&self) -> &dyn Any { self }
    fn text_value(&self) -> Option<&dyn Text> { Some(self) }
    fn object_hash(&self) -> Result<i32, CallbackFailure> {
        text_utils::hash_spanned(self, self as *const Self as usize,
            || self.snapshot().1.len(), |index| {
                let entries = self.snapshot().1;
                entries.get(index).map(|entry| entry.span.clone()).ok_or_else(||
                    native_throwable_sdk::array_index_out_of_bounds_message(Some(
                        &format!("length={}; index={index}", entries.len()).to_utf16_vec())))
            })
    }
    fn object_equals(&self, other: Option<&dyn SpanObject>) -> Result<bool, CallbackFailure> {
        text_utils::equals_spanned(self, self as *const Self as usize, other, || self.snapshot().1.len())
    }
}
impl StyleSpanned for SpannableString {
    fn span_start_by_identity(&self, identity: usize) -> Result<i32, CallbackFailure> { Ok(span_range(&self.snapshot().1, identity).map_or(-1, |span| span.start)) }
    fn span_end_by_identity(&self, identity: usize) -> Result<i32, CallbackFailure> { Ok(span_range(&self.snapshot().1, identity).map_or(-1, |span| span.end)) }
}
impl Text for SpannableString {
    fn as_any(&self) -> &dyn Any { self }
    fn as_style_text(&self) -> &dyn StyleText { self }
    fn bulk_chars(&self) -> bool { true }
    fn len(&self) -> Result<i32, CallbackFailure> { Ok(self.string.as_slice().len() as i32) }
    fn char_at(&self, index: i32) -> Result<u16, CallbackFailure> { read_char(&self.string.as_slice(), index) }
    fn get_chars(&self, range: TextRange, destination: &mut [u16], offset: i32)
        -> Result<(), CallbackFailure> { get_chars(&self.string.as_slice(), range, destination, offset) }
    fn get_chars_into(&self, range: TextRange, destination: &CharacterArray, offset: i32)
        -> Result<(), CallbackFailure> {
        let mut destination = destination.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        get_chars(&self.string.as_slice(), range, &mut destination, offset)
    }
    fn to_utf16(&self) -> Result<Vec<u16>, CallbackFailure> { copy_chars(&self.string.as_slice()) }
    fn string_value(&self) -> Result<Arc<Vec<u16>>, CallbackFailure> { Ok(self.string.clone()) }
    fn sub_sequence(&self, range: TextRange) -> Result<TextLease, CallbackFailure> {
        Self::from_range_rooted(self, range, false)
    }
    fn spanned(&self) -> Option<&dyn Spanned> { Some(self) }
    fn spannable(&self) -> Option<&dyn Spannable> { Some(self) }
}
impl Spanned for SpannableString {
    fn as_text(&self) -> &dyn Text { self }
    fn get_spans(&self, range: TextRange, kind: Option<SpanKind>, _insertion_order: bool)
        -> Result<Vec<Span>, CallbackFailure> {
        // Internal's null Class reaches original ArrayUtils/Array.newInstance
        // NPE, even though its filtering loop treats null like Object.class.
        let kind = kind.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        query(&self.snapshot().1, range, kind, true)
    }
    fn span_start(&self, span: &Span) -> Result<i32, CallbackFailure> { Ok(span_range(&self.snapshot().1, span.identity()).map_or(-1, |range| range.start)) }
    fn span_end(&self, span: &Span) -> Result<i32, CallbackFailure> { Ok(span_range(&self.snapshot().1, span.identity()).map_or(-1, |range| range.end)) }
    fn span_flags(&self, span: &Span) -> Result<i32, CallbackFailure> { Ok(self.snapshot().1.iter().rev().find(|entry| entry.span.same_object(span)).map_or(0, |entry| entry.flags)) }
    fn next_span_transition(&self, start: i32, limit: i32, kind: Option<SpanKind>) -> Result<i32, CallbackFailure> {
        Ok(transition(&self.snapshot().1, start, limit, kind))
    }
}
impl Spannable for SpannableString {
    fn as_spanned(&self) -> &dyn Spanned { self }
    fn set_span(&self, what: Span, range: TextRange, flags: i32) -> Result<(), CallbackFailure> {
        check_range("setSpan", range, self.string.as_slice().len() as i32)?;
        paragraph_check(&self.string.as_slice(), range, flags)?;
        // Java's Object argument already keeps an inner span's enclosing object
        // alive even when publication/removal retires its table roots.
        let rooted_what = what.rooted()?;
        loop {
            let (revision, old) = self.snapshot();
            let mut entries = copy_entries(&old)?;
            let previous = match entries.iter_mut().find(|entry| entry.span.same_object(&what)) {
                Some(entry) => { let old = entry.range; entry.range = range; entry.flags = flags; Some(old) },
                None => { entries.try_reserve(1).map_err(|_| oom())?;
                    // SAFETY: only this SAME final native String allocation is
                    // weakened inward; query()/rooted() materializes all outputs.
                    entries.push(Entry { span: unsafe { what.inward_self(self as *const Self as usize) },
                        range, flags, order: entries.len() as i32 }); None },
            };
            if self.commit(revision, entries)? { return self.notify(rooted_what.span(), previous, Some(range)); }
        }
    }
    fn remove_span(&self, what: &Span, flags: i32) -> Result<(), CallbackFailure> {
        loop {
            let (revision, old) = self.snapshot();
            let Some(index) = old.iter().rposition(|entry| entry.span.same_object(what)) else { return Ok(()); };
            let rooted_what = what.rooted()?;
            let mut entries = copy_entries(&old)?;
            let retired = entries.remove(index);
            if self.commit(revision, entries)? {
                if flags & 0x200 == 0 { self.notify(rooted_what.span(), Some(retired.range), None)?; }
                return Ok(());
            }
        }
    }
}

/// Original immutable SpannedString. No mutable facet is exposed to callers.
pub struct SpannedString {
    string: SharedUtf16,
    entries: Arc<Vec<Entry>>,
}
impl SpannedString {
    /// Independently accepts this same newly constructed original buffer.
    /// Existing published values require their actual selected data input.
    pub fn new_rooted(source: &dyn Text, ignore_no_copy: bool) -> Result<TextLease, CallbackFailure> {
        Self::from_range_rooted(source, TextRange { start: 0, end: source.len()? }, ignore_no_copy)
    }
    /// Original whole-source constructor with its specified NoCopy behavior.
    pub fn new(source: &dyn Text, ignore_no_copy: bool) -> Result<Arc<Self>, CallbackFailure> {
        Self::from_range(source, TextRange { start: 0, end: source.len()? }, ignore_no_copy)
    }
    /// Original explicit source slice; no source callback is repeated.
    pub fn from_range(source: &dyn Text, range: TextRange, ignore_no_copy: bool)
        -> Result<Arc<Self>, CallbackFailure> {
        Self::construct(source, range, ignore_no_copy).map(|(value, _sources)| value)
    }
    /// Completes the new slice's source while all original accepted copy spans
    /// still live on this same constructor stack, including failure RETURN.
    pub fn from_range_rooted(source: &dyn Text, range: TextRange, ignore_no_copy: bool)
        -> Result<TextLease, CallbackFailure> {
        let (value, _sources) = Self::construct(source, range, ignore_no_copy)?;
        Ok(TextRef::new(value).rooted())
    }
    fn construct(source: &dyn Text, range: TextRange, ignore_no_copy: bool)
        -> Result<(Arc<Self>, Vec<SpanLease>), CallbackFailure> {
        let (string, entries, sources) = initial(source, range, ignore_no_copy)?;
        Ok((Arc::new(Self { string, entries: Arc::new(entries) }), sources))
    }
}
impl StyleText for SpannedString {
    fn len(&self) -> Result<i32, CallbackFailure> { Ok(self.string.as_slice().len() as i32) }
    fn char_at(&self, index: i32) -> Result<u16, CallbackFailure> { read_char(&self.string.as_slice(), index) }
    fn style_spans(&self) -> Option<&dyn StyleSpanned> { Some(self) }
}
impl SpanObject for SpannedString {
    fn as_any(&self) -> &dyn Any { self }
    fn text_value(&self) -> Option<&dyn Text> { Some(self) }
    fn object_hash(&self) -> Result<i32, CallbackFailure> {
        text_utils::hash_spanned(self, self as *const Self as usize,
            || self.entries.len(), |index| Ok(self.entries[index].span.clone()))
    }
    fn object_equals(&self, other: Option<&dyn SpanObject>) -> Result<bool, CallbackFailure> {
        text_utils::equals_spanned(self, self as *const Self as usize, other, || self.entries.len())
    }
}
impl StyleSpanned for SpannedString {
    fn span_start_by_identity(&self, identity: usize) -> Result<i32, CallbackFailure> { Ok(span_range(&self.entries, identity).map_or(-1, |range| range.start)) }
    fn span_end_by_identity(&self, identity: usize) -> Result<i32, CallbackFailure> { Ok(span_range(&self.entries, identity).map_or(-1, |range| range.end)) }
}
impl Text for SpannedString {
    fn as_any(&self) -> &dyn Any { self }
    fn as_style_text(&self) -> &dyn StyleText { self }
    fn bulk_chars(&self) -> bool { true }
    fn len(&self) -> Result<i32, CallbackFailure> { Ok(self.string.as_slice().len() as i32) }
    fn char_at(&self, index: i32) -> Result<u16, CallbackFailure> { read_char(&self.string.as_slice(), index) }
    fn get_chars(&self, range: TextRange, destination: &mut [u16], offset: i32)
        -> Result<(), CallbackFailure> { get_chars(&self.string.as_slice(), range, destination, offset) }
    fn get_chars_into(&self, range: TextRange, destination: &CharacterArray, offset: i32)
        -> Result<(), CallbackFailure> {
        let mut destination = destination.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        get_chars(&self.string.as_slice(), range, &mut destination, offset)
    }
    fn to_utf16(&self) -> Result<Vec<u16>, CallbackFailure> { copy_chars(&self.string.as_slice()) }
    fn string_value(&self) -> Result<Arc<Vec<u16>>, CallbackFailure> { Ok(self.string.clone()) }
    fn sub_sequence(&self, range: TextRange) -> Result<TextLease, CallbackFailure> {
        Self::from_range_rooted(self, range, false)
    }
    fn spanned(&self) -> Option<&dyn Spanned> { Some(self) }
}
impl Spanned for SpannedString {
    fn as_text(&self) -> &dyn Text { self }
    fn get_spans(&self, range: TextRange, kind: Option<SpanKind>, _order: bool) -> Result<Vec<Span>, CallbackFailure> {
        query(&self.entries, range, kind.ok_or_else(native_throwable_sdk::null_pointer_failure)?, true)
    }
    fn span_start(&self, span: &Span) -> Result<i32, CallbackFailure> { Ok(span_range(&self.entries, span.identity()).map_or(-1, |range| range.start)) }
    fn span_end(&self, span: &Span) -> Result<i32, CallbackFailure> { Ok(span_range(&self.entries, span.identity()).map_or(-1, |range| range.end)) }
    fn span_flags(&self, span: &Span) -> Result<i32, CallbackFailure> { Ok(self.entries.iter().rev().find(|entry| entry.span.same_object(span)).map_or(0, |entry| entry.flags)) }
    fn next_span_transition(&self, start: i32, limit: i32, kind: Option<SpanKind>) -> Result<i32, CallbackFailure> { Ok(transition(&self.entries, start, limit, kind)) }
}

/// Original Spannable.Factory class singleton, not a TextView-owned cache.
pub struct SpannableFactory { _allocation: u8 }
static FACTORY: std::sync::Mutex<Option<Arc<SpannableFactory>>> = std::sync::Mutex::new(None);
/// Same original overridable Factory method, preserving a custom null result.
pub trait SpannableFactoryObject: Send + Sync {
    /// Original nullable factory result with its actual temporary/outward roots.
    fn new_spannable(&self, source: Option<&dyn Text>) -> Result<Option<TextLease>, CallbackFailure>;
}
impl SpannableFactory {
    /// Same class-instance allocation, never a per-View substitute.
    pub fn get_instance() -> Arc<Self> {
        FACTORY.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_or_insert_with(|| Arc::new(Self { _allocation: 0 })).clone()
    }
}
impl SpannableFactoryObject for SpannableFactory {
    /// Creates the original mutable-markup String, copying original NoCopy spans.
    fn new_spannable(&self, source: Option<&dyn Text>) -> Result<Option<TextLease>, CallbackFailure> {
        let source = source.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        SpannableString::new_rooted(source, false).map(Some)
    }
}

/// Original StringOrSpannedString selection: preserve the same already-immutable
/// String/SpannedString; mutable markup is copied by the original SpannedString.
pub fn string_or_spanned_string(source: &TextRef) -> Result<TextLease, CallbackFailure> {
    let text = source.text();
    if text.as_any().is::<PlainText>() || text.as_any().is::<SpannedString>() { return Ok(source.rooted()); }
    if text.spanned().is_some() { SpannedString::new_rooted(text, false) }
    else { Ok(PlainText::from_value(text.string_value()?).rooted()) }
}
