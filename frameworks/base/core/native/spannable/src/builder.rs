// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SpannableStringBuilder gap buffer and shared span table.
//! Java interval-tree shape is folded; stored gap offsets, stable array order,
//! priority/insertion order and every original callback/partial commit remain.
#[cfg(native_framework_libcore)]
use crate::native_canvas;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::{CharacterArray, Editable, InputFilter, PlainText,
    Span, SpanChange, SpanKind, SpanLease, SpanObject, Spannable, Spanned, Text,
    TextChange, TextRange, TextRef, TextLease};
use crate::native_text_style_interfaces::{StyleSpanned, StyleText};
use std::any::Any;
use std::sync::{Arc, Mutex, Weak};

const ADDED: i32 = 0x800;
const START_START: i32 = 0x1000;
const START_END: i32 = 0x2000;
const END_START: i32 = 0x4000;
const END_END: i32 = 0x8000;
const ENDPOINT_BITS: i32 = 0xf000;
fn oom() -> CallbackFailure { native_throwable_sdk::out_of_memory_failure() }
fn iob(message: String) -> CallbackFailure {
    native_throwable_sdk::index_out_of_bounds_message(Some(&message.to_utf16_vec()))
}
fn copy_check(source: usize, from: i32, destination: usize, to: i32, count: i32)
    -> Result<(), CallbackFailure> {
    if from < 0 || to < 0 || count < 0 || from as usize > source
        || to as usize > destination || count as usize > source - from as usize
        || count as usize > destination - to as usize {
        return Err(native_throwable_sdk::array_index_out_of_bounds_message(Some(
            &format!("src.length={source} srcPos={from} dst.length={destination} dstPos={to} length={count}")
                .to_utf16_vec())));
    }
    Ok(())
}
fn chars(size: i32) -> Result<CharacterArray, CallbackFailure> {
    if size < 0 { return Err(native_throwable_sdk::negative_array_size_message(Some(
        &size.to_string().to_utf16_vec()))); }
    let mut value = Vec::new();
    value.try_reserve_exact(size as usize).map_err(|_| oom())?;
    value.resize(size as usize, 0);
    Ok(Arc::new(Mutex::new(value.into_boxed_slice())))
}
fn grow(size: i32) -> Result<i32, CallbackFailure> {
    // Original GrowingArrayUtils.growSize uses Java int multiplication, not
    // a new OOM precondition. A wrapped negative capacity reaches new char[].
    if size <= 4 { Ok(8) } else { Ok(size.wrapping_mul(2)) }
}
#[derive(Clone)]
struct Entry { span: Span, start: i32, end: i32, flags: i32, order: i32 }
struct Fields {
    text: CharacterArray,
    capacity: i32,
    gap_start: i32,
    gap_length: i32,
    spans: Vec<Entry>,
    insertion: i32,
    depth: i32,
    filters: Arc<[Option<Arc<dyn InputFilter>>]>,
    revision: u64,
}
impl Fields {
    fn length(&self) -> i32 { self.capacity - self.gap_length }
    fn resolve(&self, point: i32) -> i32 { if point > self.gap_start { point - self.gap_length } else { point } }
    fn range(&self, entry: &Entry) -> TextRange {
        TextRange { start: self.resolve(entry.start), end: self.resolve(entry.end) }
    }
    fn stored(&self, point: i32, flag: i32) -> i32 {
        if point > self.gap_start || (point == self.gap_start
            && (flag == 2 || (flag == 3 && point == self.length()))) { point + self.gap_length }
        else { point }
    }
    fn restore(&mut self) {
        // Original stable insertion sort, including transient unsorted state when
        // setSpan(false) intentionally leaves restoreInvariants to its caller.
        for index in 1..self.spans.len() {
            let mut target = index;
            while target != 0 && self.spans[target].start < self.spans[target - 1].start {
                self.spans.swap(target, target - 1); target -= 1;
            }
        }
    }
}
/// Same original mutable builder allocation returned by Editable.Factory.
pub struct SpannableStringBuilder {
    fields: Mutex<Fields>,
    same: Weak<Self>,
}
impl SpannableStringBuilder {
    /// Constructs the new original buffer and completes its independent source
    /// before returning it; no published receiver uses a fresh Birth witness.
    pub fn new_rooted(source: &dyn Text) -> Result<TextLease, CallbackFailure> {
        Self::from_range_rooted(source, TextRange { start: 0, end: source.len()? })
    }
    /// Original no-argument constructor delegates to this("", 0, 0). The
    /// literal is read only while this SAME builder copies into its own gap
    /// buffer; it is not stored or exposed as a replacement Editable object.
    pub fn new_empty() -> Result<Arc<Self>, CallbackFailure> {
        let empty = super::PlainText::from_owned(Vec::new());
        Self::from_range(empty.text(), TextRange { start: 0, end: 0 })
    }
    /// Original whole-source constructor (NoCopy spans are not copied).
    pub fn new(source: &dyn Text) -> Result<Arc<Self>, CallbackFailure> {
        Self::from_range(source, TextRange { start: 0, end: source.len()? })
    }
    /// Original explicit source slice. Its actual destination char[] is shared
    /// with a custom GetChars callback, rather than copied after the callback.
    pub fn from_range(source: &dyn Text, range: TextRange) -> Result<Arc<Self>, CallbackFailure> {
        Self::construct(source, range).map(|(value, _sources)| value)
    }
    /// Completes only this private new slice while its original accepted copy
    /// spans remain held through source completion.
    pub fn from_range_rooted(source: &dyn Text, range: TextRange) -> Result<TextLease, CallbackFailure> {
        let (value, _sources) = Self::construct(source, range)?;
        Ok(TextRef::new(value).rooted())
    }
    fn construct(source: &dyn Text, range: TextRange) -> Result<(Arc<Self>, Vec<SpanLease>), CallbackFailure> {
        let length = range.end.wrapping_sub(range.start);
        if length < 0 { return Err(native_throwable_sdk::string_index_out_of_bounds_message(None)); }
        let capacity = grow(length)?;
        let text = chars(capacity)?;
        source.get_chars_into(range, &text, 0)?;
        let value = Arc::new_cyclic(|same| Self { same: same.clone(), fields: Mutex::new(Fields { text, capacity,
            gap_start: length, gap_length: capacity - length, spans: Vec::new(), insertion: 0,
            depth: 0, filters: Arc::from([]), revision: 0 }) });
        let mut snapshot = Vec::new();
        let result: Result<(), CallbackFailure> = (|| {
            if let Some(spanned) = source.spanned() {
                snapshot = spanned.get_spans_rooted(range, Some(SpanKind::All), true)?;
                for span in &snapshot {
                    if span.span().matches(SpanKind::NoCopy) { continue; }
                    let start = (spanned.span_start(span.span())? - range.start).clamp(0, length);
                    let end = (spanned.span_end(span.span())? - range.start).clamp(0, length);
                    let flags = spanned.span_flags(span.span())?;
                    value.set_span_internal(span.span().clone(), TextRange { start, end }, flags, false, false)?;
                }
                value.restore();
            }
            Ok(())
        })();
        match result {
            Ok(()) => Ok((value, snapshot)),
            Err(error) => Err(error),
        }
    }
    /// Retains the exact callback argument when a listener has replaced its
    /// own reference to this buffer during a reentrant edit.
    pub fn rooted_receiver(&self) -> TextLease {
        TextRef::new(self.same.upgrade().expect("live builder callback receiver")).rooted()
    }
    /// Original valueOf keeps the actual Builder allocation instead of copying it.
    pub fn value_of(source: &TextRef) -> Result<TextLease, CallbackFailure> {
        if source.text().as_any().is::<Self>() { Ok(source.rooted()) }
        else { Self::new_rooted(source.text()) }
    }
    /// Pure original length field, without an insertion-gap snapshot allocation.
    pub fn len(&self) -> usize {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).length() as usize
    }
    /// Original empty length comparison.
    pub fn is_empty(&self) -> bool { self.len() == 0 }
    fn check_range(&self, operation: &str, range: TextRange) -> Result<(), CallbackFailure> {
        let reason = if range.end < range.start { "has end before start".to_owned() }
            else { let length = self.len() as i32;
                if range.start > length || range.end > length { format!("ends beyond length {length}") }
                else if range.start < 0 || range.end < 0 { "starts before 0".to_owned() }
                else { return Ok(()); } };
        Err(iob(format!("{operation} ({} ... {}) {reason}", range.start, range.end)))
    }
    fn restore(&self) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.restore(); fields.revision = fields.revision.wrapping_add(1);
    }
    fn entries(&self) -> Result<(u64, Vec<Entry>), CallbackFailure> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut entries = Vec::new();
        entries.try_reserve_exact(fields.spans.len()).map_err(|_| oom())?;
        entries.extend_from_slice(&fields.spans);
        Ok((fields.revision, entries))
    }
    fn publish(&self, revision: u64, entries: Vec<Entry>, insertion: Option<i32>, restore: bool)
        -> Result<bool, CallbackFailure> {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.revision != revision { drop(fields); return Ok(false); }
        let old = std::mem::replace(&mut fields.spans, entries);
        if let Some(insertion) = insertion { fields.insertion = insertion; }
        if restore { fields.restore(); }
        fields.revision = fields.revision.wrapping_add(1);
        drop(fields); drop(old);
        Ok(true)
    }
    fn paragraph_check(&self, range: TextRange, flags: i32, enforce: bool)
        -> Result<bool, CallbackFailure> {
        for (name, point, flag) in [("start", range.start, (flags >> 4) & 0xf),
            ("end", range.end, flags & 0xf)] {
            if flag == 3 && point != 0 && point != self.len() as i32 {
                let previous = Text::char_at(self, point - 1)?;
                if previous != b'\n' as u16 {
                    if !enforce { return Ok(false); }
                    let mut message = format!("PARAGRAPH span must {name} at paragraph boundary ({point} follows ")
                        .to_utf16_vec();
                    message.push(previous); message.push(b')' as u16);
                    return Err(native_throwable_sdk::runtime_exception_message(Some(&message)));
                }
            }
        }
        Ok(true)
    }
    fn set_span_internal(&self, what: Span, range: TextRange, flags: i32, send: bool, enforce: bool)
        -> Result<(), CallbackFailure> {
        self.check_range("setSpan", range)?;
        if !self.paragraph_check(range, flags, enforce)? { return Ok(()); }
        if (flags >> 4) & 0xf == 2 && flags & 0xf == 1 && range.start == range.end {
            if send { crate::native_log_output::error_nullable(0, Some(&"SpannableStringBuilder".to_utf16_vec()),
                Some(&"SPAN_EXCLUSIVE_EXCLUSIVE spans cannot have a zero length".to_utf16_vec()))?; }
            return Ok(());
        }
        let rooted_what = what.rooted()?;
        loop {
            let (revision, mut entries) = self.entries()?;
            let (start, end, insertion, gap_start, gap_length) = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if fields.revision != revision { continue; }
                (fields.stored(range.start, (flags >> 4) & 0xf), fields.stored(range.end, flags & 0xf),
                    fields.insertion, fields.gap_start, fields.gap_length)
            };
            let resolve = |point| if point > gap_start { point - gap_length } else { point };
            let old = if let Some(entry) = entries.iter_mut().find(|entry| entry.span.same_object(&what)) {
                let old = TextRange { start: resolve(entry.start), end: resolve(entry.end) };
                entry.start = start; entry.end = end; entry.flags = flags; Some(old)
            } else {
                entries.try_reserve(1).map_err(|_| oom())?;
                // SAFETY: only the containing final Builder itself is weakened;
                // query materializes the SAME object before any outward publication.
                entries.push(Entry { span: unsafe { what.inward_self(self as *const Self as usize) },
                    start, end, flags, order: insertion }); None
            };
            let next_insertion = if old.is_none() { Some(insertion.wrapping_add(1)) } else { None };
            if self.publish(revision, entries, next_insertion, send)? {
                if send { self.notify(rooted_what.span(), old, Some(range))?; }
                return Ok(());
            }
        }
    }
    fn remove_at(&self, index: usize, flags: i32) -> Result<(), CallbackFailure> {
        loop {
            let (revision, mut entries) = self.entries()?;
            let entry = entries.get(index).cloned().ok_or_else(|| iob(format!("Index {index} out of bounds for length {}", entries.len())))?;
            let range = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if fields.revision != revision { continue; }
                fields.range(&entry)
            };
            // Keep the original removed object/enclosing root through publication
            // and its ensuing SpanWatcher array, including an error unwind.
            let what = entry.span.rooted()?;
            entries.remove(index);
            if self.publish(revision, entries, None, true)? {
                if flags & 0x200 == 0 { self.notify(what.span(), Some(range), None)?; }
                return Ok(());
            }
        }
    }
    fn notify(&self, what: &Span, old: Option<TextRange>, new: Option<TextRange>)
        -> Result<(), CallbackFailure> {
        let range = match (old, new) {
            (Some(old), Some(new)) => TextRange { start: old.start.min(new.start),
                end: old.end.max(new.end).min(self.len() as i32) },
            (Some(range), _) | (_, Some(range)) => range,
            _ => return Ok(()),
        };
        let snapshot = self.get_spans_rooted(range, Some(SpanKind::SpanWatcher), true)?;
        for rooted in &snapshot {
            rooted.call_in_borrow(|span, borrow| {
                let watcher = span.span_watcher().expect("actual SpanWatcher class facet");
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
    fn move_gap(&self, where_to: i32) -> Result<(), CallbackFailure> {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if where_to == fields.gap_start { return Ok(()); }
        let at_end = where_to == fields.length();
        let mut data = fields.text.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let (from, to, count) = if where_to < fields.gap_start {
            let count = fields.gap_start - where_to;
            (where_to, fields.gap_start + fields.gap_length - count, count)
        } else {
            let count = where_to - fields.gap_start;
            (where_to + fields.gap_length - count, fields.gap_start, count)
        };
        copy_check(data.len(), from, data.len(), to, count)?;
        data.copy_within(from as usize..(from + count) as usize, to as usize);
        drop(data);
        let old_start = fields.gap_start; let gap = fields.gap_length;
        for entry in &mut fields.spans {
            for (point, flag) in [(&mut entry.start, (entry.flags >> 4) & 0xf), (&mut entry.end, entry.flags & 0xf)] {
                if *point > old_start { *point -= gap; }
                if *point > where_to || (*point == where_to && (flag == 2 || (at_end && flag == 3))) { *point += gap; }
            }
        }
        fields.gap_start = where_to; fields.revision = fields.revision.wrapping_add(1);
        Ok(())
    }
    fn resize_for(&self, size: i32) -> Result<(), CallbackFailure> {
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if size.wrapping_add(1) <= fields.capacity { return Ok(()); }
            let capacity = grow(size)?;
            let next = chars(capacity)?;
            let mut output = next.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let input = fields.text.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let start = fields.gap_start as usize;
            output[..start].copy_from_slice(&input[..start]);
            let after = fields.capacity - fields.gap_start - fields.gap_length;
            output[(capacity - after) as usize..].copy_from_slice(&input[(fields.capacity - after) as usize..]);
            drop(input); drop(output);
            let delta = capacity - fields.capacity;
            let old = std::mem::replace(&mut fields.text, next);
            fields.capacity = capacity; fields.gap_length += delta;
            let gap_start = fields.gap_start;
            for entry in &mut fields.spans {
                if entry.start > gap_start { entry.start += delta; }
                if entry.end > gap_start { entry.end += delta; }
            }
            fields.revision = fields.revision.wrapping_add(1);
            old
        };
        drop(retired);
        Ok(())
    }
    fn text_callbacks(&self, snapshot: &[SpanLease], change: TextChange, phase: u8)
        -> Result<(), CallbackFailure> {
        { let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.depth = fields.depth.wrapping_add(1); }
        for rooted in snapshot {
            rooted.call_in_borrow(|span, borrow| {
                let watcher = span.text_watcher().expect("actual queried TextWatcher facet");
                match phase { 0 => watcher.before_text_changed_in_borrow(self, change, borrow),
                    1 => watcher.on_text_changed_in_borrow(self, change, borrow), _ => watcher.after_text_changed_in_borrow(self, borrow) }
            })?;
        }
        // Original has NO finally: callback failure intentionally leaves depth++.
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.depth = fields.depth.wrapping_sub(1);
        Ok(())
    }
    fn change(&self, destination: TextRange, source: &dyn Text, source_range: TextRange)
        -> Result<(), CallbackFailure> {
        let replaced = destination.end.wrapping_sub(destination.start);
        let replacement = source_range.end.wrapping_sub(source_range.start);
        let delta = replacement.wrapping_sub(replaced);
        let count = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).spans.len();
        let mut changed = false;
        for index in (0..count).rev() {
            let (span, mut range, flags) = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let entry = &fields.spans[index]; (entry.span.materialize()?, fields.range(entry), entry.flags)
            };
            if flags & 0x33 == 0x33 {
                let previous = range;
                let length = self.len() as i32;
                for point in [&mut range.start, &mut range.end] {
                    if *point > destination.start && *point <= destination.end {
                        *point = destination.end;
                        while *point < length {
                            if *point > destination.end && Text::char_at(self, *point - 1)? == b'\n' as u16 { break; }
                            *point += 1;
                        }
                    }
                }
                if range != previous {
                    self.set_span_internal(span, range, flags, false, true)?; changed = true;
                }
            }
            let mut flags = 0;
            if range.start == destination.start { flags |= START_START; }
            else if range.start == destination.end.wrapping_add(delta) { flags |= START_END; }
            if range.end == destination.start { flags |= END_START; }
            else if range.end == destination.end.wrapping_add(delta) { flags |= END_END; }
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.spans[index].flags |= flags;
            fields.revision = fields.revision.wrapping_add(1);
        }
        if changed { self.restore(); }
        self.move_gap(destination.end)?;
        let resize = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (delta >= fields.gap_length).then_some(fields.capacity.wrapping_add(delta).wrapping_sub(fields.gap_length))
        };
        if let Some(size) = resize { self.resize_for(size)?; }
        let removed = replacement == 0;
        if replaced > 0 {
            loop {
                let index = {
                    let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    // Inorder traversal of the original interval tree is actual
                    // array order. Restart after EACH remove and callback.
                    fields.spans.iter().position(|entry| entry.flags & 0x21 == 0x21
                        && entry.start >= destination.start && entry.start < fields.gap_start + fields.gap_length
                        && entry.end >= destination.start && entry.end < fields.gap_start + fields.gap_length
                        && (removed || entry.start > destination.start || entry.end < fields.gap_start))
                };
                let Some(index) = index else { break; };
                self.remove_at(index, 0)?;
            }
        }
        // Original prefix is committed BEFORE virtual source.getChars. The
        // target is the actual array evaluated now; reentrant resize may replace
        // mText but cannot redirect this old array argument or undo partial writes.
        let destination_array = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.gap_start = fields.gap_start.wrapping_add(delta);
            fields.gap_length = fields.gap_length.wrapping_sub(delta);
            fields.revision = fields.revision.wrapping_add(1);
            fields.text.clone()
        };
        source.get_chars_into(source_range, &destination_array, destination.start)?;
        if replaced > 0 {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let gap_start = fields.gap_start; let gap_length = fields.gap_length;
            let at_end = gap_start + gap_length == fields.capacity;
            for entry in &mut fields.spans {
                entry.start = updated_bound(entry.start, destination.start, delta, (entry.flags >> 4) & 0xf,
                    [gap_start, gap_length], at_end, removed);
                entry.end = updated_bound(entry.end, destination.start, delta, entry.flags & 0xf,
                    [gap_start, gap_length], at_end, removed);
            }
            fields.restore(); fields.revision = fields.revision.wrapping_add(1);
        }
        if let Some(spanned) = source.spanned() {
            let snapshot = spanned.get_spans_rooted(source_range, Some(SpanKind::All), true)?;
            for span in &snapshot {
                let start = spanned.span_start(span.span())?.max(source_range.start);
                let end = spanned.span_end(span.span())?.min(source_range.end);
                if self.span_start(span.span())? < 0 {
                    let flags = spanned.span_flags(span.span())? | ADDED;
                    self.set_span_internal(span.span().clone(), TextRange {
                        start: start.wrapping_sub(source_range.start).wrapping_add(destination.start),
                        end: end.wrapping_sub(source_range.start).wrapping_add(destination.start) }, flags, false, false)?;
                }
            }
            self.restore();
        }
        Ok(())
    }
    fn send_to_span_watchers(&self, range: TextRange, delta: i32) -> Result<(), CallbackFailure> {
        let new_end = range.end.wrapping_add(delta);
        let mut index = 0;
        loop {
            let Some((span, current, flags)) = ({
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.spans.get(index).map(|entry| (entry.span.clone(), fields.range(entry), entry.flags))
            }) else { break; };
            if flags & ADDED == 0 {
                let mut previous = current; let mut changed = false;
                for (point, old, at_start, at_end) in [(current.start, &mut previous.start, START_START, START_END),
                    (current.end, &mut previous.end, END_START, END_END)] {
                    if point > new_end {
                        if delta != 0 { *old = old.wrapping_sub(delta); changed = true; }
                    } else if point >= range.start
                        && (point != range.start || flags & at_start != at_start)
                        && (point != new_end || flags & at_end != at_end) { changed = true; }
                }
                if changed {
                    let rooted = span.rooted()?;
                    self.notify(rooted.span(), Some(previous), Some(current))?;
                }
                // The original writes mSpanFlags[i] AFTER the callback, not a
                // stale object-index lookup. A reentrant remove/add can change i.
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some(entry) = fields.spans.get_mut(index) { entry.flags &= !ENDPOINT_BITS; }
                fields.revision = fields.revision.wrapping_add(1);
            }
            index += 1;
        }
        index = 0;
        loop {
            let entry = {
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let Some(entry) = fields.spans.get(index) else { break; };
                let result = if entry.flags & ADDED != 0 { Some((entry.span.clone(), fields.range(entry))) } else { None };
                if result.is_some() { fields.spans[index].flags &= !ADDED; fields.revision = fields.revision.wrapping_add(1); }
                result
            };
            if let Some((span, range)) = entry { let rooted = span.rooted()?; self.notify(rooted.span(), None, Some(range))?; }
            index += 1;
        }
        Ok(())
    }
    /// Original insert overload; same replace/filter/watcher component.
    pub fn insert(&self, where_to: i32, text: &dyn Text, range: TextRange) -> Result<(), CallbackFailure> {
        self.replace(TextRange { start: where_to, end: where_to }, text, range)
    }
    /// Original append overload.
    pub fn append(&self, text: &dyn Text, range: TextRange) -> Result<(), CallbackFailure> {
        let length = self.len() as i32; self.insert(length, text, range)
    }
    /// Original append(CharSequence,Object,flags) submits the span only after replace.
    pub fn append_with_span(&self, text: &dyn Text, what: Span, flags: i32) -> Result<(), CallbackFailure> {
        let start = self.len() as i32; self.append(text, TextRange { start: 0, end: text.len()? })?;
        self.set_span(what, TextRange { start, end: self.len() as i32 }, flags)
    }
    /// Original delete, including its normal-only final resizeFor call.
    pub fn delete(&self, range: TextRange) -> Result<(), CallbackFailure> {
        let empty = PlainText::from_owned(Vec::new());
        self.replace(range, empty.text(), TextRange { start: 0, end: 0 })?;
        let shrink = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.gap_length > fields.length().wrapping_mul(2)
        };
        if shrink { self.resize_for(self.len() as i32)?; }
        Ok(())
    }
    /// Original substring allocates its output BEFORE checking the source range.
    pub fn substring(&self, range: TextRange) -> Result<Arc<Vec<u16>>, CallbackFailure> {
        let array = chars(range.end.wrapping_sub(range.start))?;
        self.get_chars_into(range, &array, 0)?;
        let data = array.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut output = Vec::new(); output.try_reserve_exact(data.len()).map_err(|_| oom())?;
        output.extend_from_slice(&data);
        Ok(Arc::new(output))
    }
}

fn updated_bound(mut point: i32, start: i32, delta: i32, flag: i32,
    gap: [i32; 2], at_end: bool, removed: bool) -> i32 {
    let [gap_start, gap_length] = gap;
    if point >= start && point < gap_start + gap_length {
        if flag == 2 {
            if removed || point > start { point = gap_start + gap_length; }
        } else if flag == 3 {
            if at_end { point = gap_start + gap_length; }
        } else if removed || point < gap_start - delta { point = start; }
        else { point = gap_start; }
    }
    point
}

impl SpanObject for SpannableStringBuilder {
    fn as_any(&self) -> &dyn Any { self }
    fn text_value(&self) -> Option<&dyn Text> { Some(self) }
    fn object_hash(&self) -> Result<i32, CallbackFailure> {
        crate::native_spannable::text_utils::hash_spanned(self, self as *const Self as usize,
            || self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).spans.len(),
            |index| self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).spans.get(index)
                .map(|entry| entry.span.clone()).ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(None)))
    }
    fn object_equals(&self, other: Option<&dyn SpanObject>) -> Result<bool, CallbackFailure> {
        crate::native_spannable::text_utils::equals_spanned(self, self as *const Self as usize, other,
            || self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).spans.len())
    }
}
impl StyleText for SpannableStringBuilder {
    fn len(&self) -> Result<i32, CallbackFailure> { Ok(self.len() as i32) }
    fn char_at(&self, index: i32) -> Result<u16, CallbackFailure> { Text::char_at(self, index) }
    fn style_spans(&self) -> Option<&dyn StyleSpanned> { Some(self) }
}
impl StyleSpanned for SpannableStringBuilder {
    fn span_start_by_identity(&self, identity: usize) -> Result<i32, CallbackFailure> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(fields.spans.iter().find(|entry| entry.span.identity() == identity).map_or(-1, |entry| fields.resolve(entry.start)))
    }
    fn span_end_by_identity(&self, identity: usize) -> Result<i32, CallbackFailure> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(fields.spans.iter().find(|entry| entry.span.identity() == identity).map_or(-1, |entry| fields.resolve(entry.end)))
    }
}
impl Text for SpannableStringBuilder {
    fn as_any(&self) -> &dyn Any { self }
    fn as_style_text(&self) -> &dyn StyleText { self }
    fn len(&self) -> Result<i32, CallbackFailure> { Ok(self.len() as i32) }
    fn char_at(&self, index: i32) -> Result<u16, CallbackFailure> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let length = fields.length();
        if index < 0 { return Err(iob(format!("charAt: {index} < 0"))); }
        if index >= length { return Err(iob(format!("charAt: {index} >= length {length}"))); }
        let physical = if index >= fields.gap_start { index + fields.gap_length } else { index };
        let value = fields.text.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[physical as usize];
        Ok(value)
    }
    fn bulk_chars(&self) -> bool { true }
    fn graphics_operations(&self) -> Option<&dyn crate::native_canvas::text::CanvasGraphicsOperations> { Some(self) }
    fn get_chars(&self, range: TextRange, destination: &mut [u16], offset: i32) -> Result<(), CallbackFailure> {
        self.check_range("getChars", range)?;
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let data = fields.text.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for (from, to, count) in segments(range, offset, fields.gap_start, fields.gap_length) {
            copy_check(data.len(), from, destination.len(), to, count)?;
            destination[to as usize..(to + count) as usize].copy_from_slice(&data[from as usize..(from + count) as usize]);
        }
        Ok(())
    }
    fn get_chars_into(&self, range: TextRange, destination: &CharacterArray, offset: i32) -> Result<(), CallbackFailure> {
        self.check_range("getChars", range)?;
        let (source, start, gap) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.text.clone(), fields.gap_start, fields.gap_length)
        };
        if Arc::ptr_eq(&source, destination) {
            let mut data = source.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            for (from, to, count) in segments(range, offset, start, gap) {
                copy_check(data.len(), from, data.len(), to, count)?;
                data.copy_within(from as usize..(from + count) as usize, to as usize);
            }
        } else {
            // No callback in arraycopy. The original two copies stay sequential,
            // including a first-copy prefix when the second destination fails.
            let copy = |input: &[u16], output: &mut [u16]| -> Result<(), CallbackFailure> {
                for (from, to, count) in segments(range, offset, start, gap) {
                    copy_check(input.len(), from, output.len(), to, count)?;
                    output[to as usize..(to + count) as usize].copy_from_slice(&input[from as usize..(from + count) as usize]);
                }
                Ok(())
            };
            if Arc::as_ptr(&source) < Arc::as_ptr(destination) {
                let input = source.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let mut output = destination.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                copy(&input, &mut output)?;
            } else {
                let mut output = destination.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let input = source.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                copy(&input, &mut output)?;
            }
        }
        Ok(())
    }
    fn to_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        let length = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).length();
        let array = chars(length)?;
        self.get_chars_into(TextRange { start: 0, end: length }, &array, 0)?;
        let data = array.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut output = Vec::new(); output.try_reserve_exact(data.len()).map_err(|_| oom())?;
        output.extend_from_slice(&data);
        Ok(output)
    }
    fn sub_sequence(&self, range: TextRange) -> Result<TextLease, CallbackFailure> { Self::from_range_rooted(self, range) }
    fn spanned(&self) -> Option<&dyn Spanned> { Some(self) }
    fn spannable(&self) -> Option<&dyn Spannable> { Some(self) }
    fn editable(&self) -> Option<&dyn Editable> { Some(self) }
}
fn segments(range: TextRange, offset: i32, start: i32, gap: i32)
    -> impl Iterator<Item = (i32, i32, i32)> {
    let (items, count) = if range.end <= start {
        ([(range.start, offset, range.end - range.start), (0, 0, 0)], 1)
    } else if range.start >= start {
        ([(range.start + gap, offset, range.end - range.start), (0, 0, 0)], 1)
    } else {
        ([(range.start, offset, start - range.start),
            (start + gap, offset + start - range.start, range.end - start)], 2)
    };
    items.into_iter().take(count)
}
impl Spanned for SpannableStringBuilder {
    fn as_text(&self) -> &dyn Text { self }
    fn get_spans(&self, range: TextRange, kind: Option<SpanKind>, insertion: bool) -> Result<Vec<Span>, CallbackFailure> {
        let Some(kind) = kind else { return Ok(Vec::new()); };
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut selected = Vec::new();
        for entry in &fields.spans {
            let span = fields.range(entry);
            if span.start <= range.end && span.end >= range.start
                && (span.start == span.end || range.start == range.end || (span.start != range.end && span.end != range.start))
                && entry.span.matches(kind) {
                selected.try_reserve(1).map_err(|_| oom())?; selected.push(entry.clone());
            }
        }
        drop(fields);
        selected.sort_by(|left, right| (right.flags & 0xff0000).cmp(&(left.flags & 0xff0000))
            .then_with(|| if insertion { left.order.cmp(&right.order) } else { std::cmp::Ordering::Equal }));
        let mut spans = Vec::new(); spans.try_reserve_exact(selected.len()).map_err(|_| oom())?;
        for entry in selected { spans.push(entry.span.materialize()?); }
        Ok(spans)
    }
    fn span_start(&self, span: &Span) -> Result<i32, CallbackFailure> { self.span_start_by_identity(span.identity()) }
    fn span_end(&self, span: &Span) -> Result<i32, CallbackFailure> { self.span_end_by_identity(span.identity()) }
    fn span_flags(&self, span: &Span) -> Result<i32, CallbackFailure> {
        Ok(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).spans.iter()
            .find(|entry| entry.span.same_object(span)).map_or(0, |entry| entry.flags))
    }
    fn next_span_transition(&self, start: i32, mut limit: i32, kind: Option<SpanKind>) -> Result<i32, CallbackFailure> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let kind = kind.unwrap_or(SpanKind::All);
        for entry in &fields.spans {
            // Original nextSpanTransition uses kind.isInstance, unlike getSpans'
            // Object.class short circuit; null therefore never contributes.
            if !entry.span.is_null() && entry.span.matches(kind) {
                let range = fields.range(entry);
                if range.start > start && range.start < limit { limit = range.start; }
                if range.end > start && range.end < limit { limit = range.end; }
            }
        }
        Ok(limit)
    }
}
impl Spannable for SpannableStringBuilder {
    fn as_spanned(&self) -> &dyn Spanned { self }
    fn set_span(&self, what: Span, range: TextRange, flags: i32) -> Result<(), CallbackFailure> {
        self.set_span_internal(what, range, flags, true, true)
    }
    fn remove_span(&self, what: &Span, flags: i32) -> Result<(), CallbackFailure> {
        let index = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).spans.iter()
            .position(|entry| entry.span.same_object(what));
        if let Some(index) = index { self.remove_at(index, flags)?; }
        Ok(())
    }
}

impl Editable for SpannableStringBuilder {
    fn as_spannable(&self) -> &dyn Spannable { self }
    fn replace(&self, range: TextRange, input: &dyn Text, input_range: TextRange) -> Result<(), CallbackFailure> {
        self.check_range("replace", range)?;
        let filter_count = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).filters.len();
        let mut replacement: Option<TextLease> = None;
        let mut source_range = input_range;
        for index in 0..filter_count {
            let filter = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.filters.get(index).cloned().ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(Some(
                    &format!("length={}; index={index}", fields.filters.len()).to_utf16_vec())))?
            };
            // Original mFilters[i].filter dereference. setFilters accepts null
            // entries; this actual invocation fails after any earlier filters.
            let filter = filter.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let source = match &replacement { Some(source) => source.text(), None => input };
            let root = crate::native_spannable::require_source(filter.has_source_root(), filter.source_root()?)?;
            let native;
            let accepted = match &root {
                Some(root) => root,
                None => {
                    // SAFETY: this exact original filter declared no enclosing source.
                    // Keep its physical Native target, with no fabricated View receipt.
                    native = unsafe { native_application_abi::fields::CallbackSource::new(
                        native_application_abi::SourceLease::Rust(Arc::new(filter.clone())), Vec::new()) };
                    &native
                },
            };
            let borrow = unsafe { native_application_abi::fields::CallbackBorrow::from_source(
                Arc::as_ptr(&filter) as *const () as usize, accepted) };
            let result = filter.filter_in_borrow(source, source_range, self, range, &borrow)?;
            // The currently executing filter drops before its actual supplying code.
            drop(filter); drop(root);
            if let Some(result) = result {
                source_range = TextRange { start: 0, end: result.text().len()? };
                replacement = Some(result);
            }
        }
        let source = match &replacement { Some(source) => source.text(), None => input };
        let before = range.end.wrapping_sub(range.start);
        let after = source_range.end.wrapping_sub(source_range.start);
        if before == 0 && after == 0 {
            let mut non_exclusive = false;
            if let Some(spanned) = source.spanned() {
                let snapshot = spanned.get_spans_rooted(TextRange { start: source_range.start, end: source_range.start }, Some(SpanKind::All), true)?;
                for span in &snapshot { if spanned.span_flags(span.span())? != 0x21 { non_exclusive = true; break; } }
            }
            if !non_exclusive { return Ok(()); }
        }
        let snapshot = self.get_spans_rooted(range, Some(SpanKind::TextWatcher), true)?;
        let change = TextChange { start: range.start, before, after };
        self.text_callbacks(&snapshot, change, 0)?;
        let adjust = before != 0 && after != 0;
        let (selection_start, selection_end) = if adjust {
            (crate::native_spannable::selection::get_selection_start(Some(self))?, crate::native_spannable::selection::get_selection_end(Some(self))?)
        } else { (0, 0) };
        self.change(range, source, source_range)?;
        if adjust {
            let mut changed = false;
            for (point, marker) in [(selection_start, crate::native_spannable::selection::start_marker()),
                (selection_end, crate::native_spannable::selection::end_marker())] {
                if point > range.start && point < range.end {
                    let difference = i64::from(point - range.start);
                    let offset = difference * i64::from(after) / i64::from(before);
                    let offset = i32::try_from(offset).map_err(|_| native_throwable_sdk::arithmetic_message(
                        Some(&"integer overflow".to_utf16_vec())))?;
                    let point = range.start.wrapping_add(offset);
                    self.set_span_internal(marker, TextRange { start: point, end: point }, 0x22, false, true)?;
                    changed = true;
                }
            }
            if changed { self.restore(); }
        }
        self.text_callbacks(&snapshot, change, 1)?;
        self.text_callbacks(&snapshot, change, 2)?;
        self.send_to_span_watchers(range, after.wrapping_sub(before))
    }
    fn clear(&self) -> Result<(), CallbackFailure> {
        let empty = PlainText::from_owned(Vec::new());
        self.replace(TextRange { start: 0, end: self.len() as i32 }, empty.text(), TextRange { start: 0, end: 0 })?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insertion = 0;
        Ok(())
    }
    fn clear_spans(&self) -> Result<(), CallbackFailure> {
        let count = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).spans.len();
        for index in (0..count).rev() {
            loop {
                let (revision, mut entries) = self.entries()?;
                let entry = entries.get(index).cloned().ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(Some(
                    &format!("length={}; index={index}", entries.len()).to_utf16_vec())))?;
                let range = {
                    let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    if fields.revision != revision { continue; } fields.range(&entry)
                };
                let rooted = entry.span.rooted()?;
                entries.truncate(index);
                if self.publish(revision, entries, None, false)? { self.notify(rooted.span(), Some(range), None)?; break; }
            }
        }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insertion = 0;
        Ok(())
    }
    fn set_filters(&self, filters: Option<Arc<[Option<Arc<dyn InputFilter>>]>>) -> Result<(), CallbackFailure> {
        let filters = filters.ok_or_else(|| native_throwable_sdk::illegal_argument_message(None))?;
        let old = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.revision = fields.revision.wrapping_add(1);
            std::mem::replace(&mut fields.filters, filters)
        };
        drop(old);
        Ok(())
    }
    fn filters(&self) -> Result<crate::native_spannable::FilterArrayLease, CallbackFailure> {
        let array = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).filters.clone();
        crate::native_spannable::FilterArrayLease::new(array)
    }
    fn text_watcher_depth(&self) -> i32 {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).depth
    }
}

impl crate::native_canvas::text::CanvasGraphicsOperations for SpannableStringBuilder {
    fn paint_cursor(&self) -> &dyn crate::native_graphics_paint::PaintGraphicsCursor { self }
    unsafe fn measure_text(&self,range:[i32;2],paint:Option<&mut crate::native_graphics_paint::Paint>)
        ->Result<f32,CallbackFailure>{
        let [start,end]=range;
        self.check_range("measureText",TextRange{start,end})?;
        let (array,gap_start,gap_length)={
            let fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.text.clone(),fields.gap_start,fields.gap_length)
        };
        let copied=end>gap_start&&start<gap_start;
        let (array,index)=if end<=gap_start{(array,start)}
            else if start>=gap_start{(array,start.wrapping_add(gap_length))}
            else{let array=super::text_utils::obtain(end.wrapping_sub(start))?;
                self.get_chars_into(TextRange{start,end},&array,0)?;(array,0)};
        let paint=paint.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let elements=array.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let result=crate::native_graphics_paint::measure_text(paint.as_native_handle(),Some(&elements),[index,end.wrapping_sub(start)]);
        drop(elements);
        let result=result?;
        if copied{super::text_utils::recycle(array);}
        Ok(result)
    }
    unsafe fn text_widths(&self,range:[i32;2],widths:Option<&mut[f32]>,paint:Option<&mut crate::native_graphics_paint::Paint>)
        ->Result<i32,CallbackFailure>{
        let [start,end]=range;
        self.check_range("getTextWidths",TextRange{start,end})?;
        let (array,gap_start,gap_length)={
            let fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.text.clone(),fields.gap_start,fields.gap_length)
        };
        let copied=end>gap_start&&start<gap_start;
        let (array,index)=if end<=gap_start{(array,start)}
            else if start>=gap_start{(array,start.wrapping_add(gap_length))}
            else{let array=super::text_utils::obtain(end.wrapping_sub(start))?;
                self.get_chars_into(TextRange{start,end},&array,0)?;(array,0)};
        let paint=paint.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let elements=array.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let result=crate::native_graphics_paint::text_widths(paint.as_native_handle(),Some(&elements),[index,end.wrapping_sub(start)],widths);
        drop(elements);
        let result=result?;
        if copied{super::text_utils::recycle(array);}
        Ok(result)
    }
    unsafe fn text_run_advances(&self,request:native_canvas::text::GraphicsRunAdvances<'_>,
        paint:Option<&mut crate::native_graphics_paint::Paint>)->Result<f32,CallbackFailure>{
        let [start,end]=request.run;let [context_start,context_end]=request.context;
        let (array,gap_start,gap_length)={
            let fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.text.clone(),fields.gap_start,fields.gap_length)
        };
        // Original getTextRunAdvances chooses by run end/start, not the drawing
        // overload's context end/start. No extra Builder.checkRange is added.
        let copied=end>gap_start&&start<gap_start;
        let (array,index,context_index)=if end<=gap_start{(array,start,context_start)}
            else if start>=gap_start{(array,start.wrapping_add(gap_length),context_start.wrapping_add(gap_length))}
            else{let array=super::text_utils::obtain(context_end.wrapping_sub(context_start))?;
                self.get_chars_into(TextRange{start:context_start,end:context_end},&array,0)?;
                (array,start.wrapping_sub(context_start),0)};
        let paint=paint.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let elements=array.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let result=crate::native_graphics_paint::text_run_advances(paint.as_native_handle(),crate::native_graphics_paint::TextRunAdvances{
            chars:Some(&elements),run:[index,end.wrapping_sub(start)],
            context:[context_index,context_end.wrapping_sub(context_start)],rtl:request.rtl,
            advances:request.advances,advances_index:request.advances_index});
        drop(elements);
        let result=result?;
        if copied{super::text_utils::recycle(array);}
        Ok(result)
    }
    unsafe fn text_run_cursor(&self,request:native_canvas::text::GraphicsRunCursor,
        paint:Option<&mut crate::native_graphics_paint::Paint>)->Result<i32,CallbackFailure>{
        let [start,end]=request.context;
        let (array,gap_start,gap_length)={
            let fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.text.clone(),fields.gap_start,fields.gap_length)
        };
        let copied=end>gap_start&&start<gap_start;
        let (array,index,offset)=if end<=gap_start{(array,start,request.offset)}
            else if start>=gap_start{(array,start.wrapping_add(gap_length),request.offset.wrapping_add(gap_length))}
            else{let array=super::text_utils::obtain(end.wrapping_sub(start))?;
                self.get_chars_into(TextRange{start,end},&array,0)?;(array,0,request.offset.wrapping_sub(start))};
        let paint=paint.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let elements=array.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let result=crate::native_graphics_paint::text_run_cursor(paint.as_native_handle(),crate::native_graphics_paint::TextRunCursor{
            chars:Some(&elements),context:[index,end.wrapping_sub(start)],rtl:request.rtl,offset,option:request.option});
        drop(elements);
        let result=result?;
        // Original Builder applies this arithmetic even to CURSOR_AT's -1.
        let result=if end<=gap_start{result}else if start>=gap_start{result.wrapping_sub(gap_length)}
            else{result.wrapping_add(start)};
        if copied{super::text_utils::recycle(array);}
        Ok(result)
    }
    unsafe fn draw_text_with_owner_paint(&self, canvas:&dyn crate::native_canvas::BaseCanvas, range:[i32;2],
        position:[f32;2], paint:*const std::ffi::c_void)
        ->Result<(),CallbackFailure>{
        let [start,end]=range;
        self.check_range("drawText",TextRange{start,end})?;
        let (array,gap_start,gap_length,capacity)={
            let fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.text.clone(),fields.gap_start,fields.gap_length,fields.capacity)
        };
        let count=end-start;
        let copied=end>gap_start&&start<gap_start;
        let (array,index,length)=if end<=gap_start{(array,start,capacity)}
            else if start>=gap_start{(array,start+gap_length,capacity)}
            else{let copied=super::text_utils::obtain(count)?;
                self.get_chars_into(TextRange{start,end},&copied,0)?;
                let length=copied.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len() as i32;
                (copied,0,length)};
        crate::native_canvas::text::draw_array_with_owner_paint(canvas,length,[index,count,index,count],position,None,paint,
            &mut|draw|{let elements=array.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let result=draw(&elements);drop(elements);result})?;
        if copied{super::text_utils::recycle(array);}
        Ok(())
    }
    unsafe fn draw_text_run(&self, canvas:&dyn crate::native_canvas::BaseCanvas, range:[i32;2],context:[i32;2],
        position:[f32;2],rtl:bool,paint:Option<&mut crate::native_graphics_paint::Paint>)
        ->Result<(),CallbackFailure>{
        let [start,end]=range;let [context_start,context_end]=context;
        self.check_range("drawTextRun",TextRange{start,end})?;
        let context_count=context_end.wrapping_sub(context_start);let count=end-start;
        let (array,gap_start,gap_length,capacity)={
            let fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.text.clone(),fields.gap_start,fields.gap_length,fields.capacity)
        };
        let (array,index,context_index,length)=if context_end<=gap_start{(array,start,context_start,capacity)}
            else if context_start>=gap_start{(array,start.wrapping_add(gap_length),context_start.wrapping_add(gap_length),capacity)}
            else{let copied=super::text_utils::obtain(context_count)?;
                self.get_chars_into(TextRange{start:context_start,end:context_end},&copied,0)?;
                let length=copied.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len() as i32;
                (copied,start.wrapping_sub(context_start),0,length)};
        crate::native_canvas::text::draw_array_with(canvas,length,[index,count,context_index,context_count],position,Some(rtl),paint,
            &mut|draw|{let elements=array.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let result=draw(&elements);drop(elements);result})?;
        if context_end>gap_start&&context_start<gap_start{super::text_utils::recycle(array);}
        Ok(())
    }
}

impl crate::native_graphics_paint::PaintGraphicsCursor for SpannableStringBuilder {
    unsafe fn text_run_cursor(&self, request: crate::native_graphics_paint::SequenceCursor,
        paint: Option<&mut crate::native_graphics_paint::Paint>) -> Result<i32, CallbackFailure> {
        crate::native_canvas::text::CanvasGraphicsOperations::text_run_cursor(self,
            crate::native_canvas::text::GraphicsRunCursor { context: request.context, rtl: request.rtl,
                offset: request.offset, option: request.option }, paint)
    }
}
