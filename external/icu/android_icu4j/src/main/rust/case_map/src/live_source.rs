// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original CaseMapImpl live CharSequence/Appendable difference adapter.
//! All Unicode case mappings/properties/Greek data come from SAME mature ICU.
//! No Unicode tables, source snapshot, locale default or private cache is added.
use super::{case_locale, full_upper, upper_fast_delta, type_or_ignorable, MappingString,
    greek_letter_data, greek_diacritic_data, Edits, EditsError};

/// Same live CharSequence; each original virtual read can fail/reenter.
pub trait Source<E> {
    /// Original length call, not a captured/copied character-array length.
    fn length(&self) -> Result<i32, E>;
    /// Original UTF16 charAt, preserving order and source's own bounds failure.
    fn char_at(&self, index: i32) -> Result<u16, E>;
}
/// Same original Appendable. Its consumer binds append_sequence to the SAME
/// Source passed to uppercase, including real String/Spanned/GetChars class
/// facts; source runs are never replaced by a flattened temporary string.
pub trait Appendable<E> {
    /// Original append(char), including its actual count/prefix on failure.
    fn append_char(&self, unit: u16) -> Result<(), E>;
    /// Original UCaseProps full mapping append: SAME whole exceptions/literal
    /// immutable String and actual interval, not an equal-valued substring.
    fn append_mapping(&self, mapping: MappingString) -> Result<(), E>;
    /// Original append(source,start,end): actual callback/class fast path and
    /// partial writes are owned by this SAME actual destination, not by ICU.
    fn append_sequence(&self, range: [i32; 2]) -> Result<(), E>;
}
/// Original callback failure or actual Edits allocation/value failure. Android
/// maps these facts to its true Throwable producers, not opaque text errors.
pub enum Failure<E> {
    /// SAME source/Appendable failure, never converted to a different category.
    Callback(E),
    /// Actual backing-array allocation failure.
    Allocation,
    /// Original addUnchanged/addReplace negative-length guard and message.
    NegativeLength(String),
    /// Original Edits delta overflow after committed numChanges++.
    IndexOverflow,
    /// Original Edits backing-array growth limit.
    BufferOverflow,
    /// Actual other ICU error, not guessed as an Android checked exception.
    Icu(i32),
}
impl<E> From<EditsError> for Failure<E> {
    fn from(error: EditsError) -> Self {
        match error {
            EditsError::Allocation => Self::Allocation,
            EditsError::DeltaOverflow => Self::IndexOverflow,
            EditsError::CapacityOverflow => Self::BufferOverflow,
            EditsError::Icu(code) => Self::Icu(code),
        }
    }
}
fn add_replace<E>(edits: &mut Edits, old: i32, new: i32) -> Result<(), Failure<E>> {
    // Original Java immediate parameter failure, before the mature native call.
    // Native commit/count/delta/growth and error facts remain in SAME icu::Edits.
    if old < 0 || new < 0 {
        return Err(Failure::NegativeLength(format!(
            "addReplace({old}, {new}): both lengths must be non-negative")));
    }
    edits.add_replace(old, new).map_err(Failure::from)
}

/// Same original CaseMapImpl.toUpper. Locale category comes only from the
/// caller's Locale.getLanguage; Edits resets BEFORE any source read. The error
/// adapter wraps only positively classified IOException, using SAME cause.
pub fn uppercase<E>(language: &[u16], source: &dyn Source<E>, destination: &dyn Appendable<E>,
    edits: &mut Edits, wrap_io: &mut dyn FnMut(E) -> E) -> Result<(), Failure<E>> {
    edits.reset();
    let locale = case_locale(language);
    let result = if locale == 4 { greek(source, destination, edits, wrap_io) }
        else { ordinary(locale, source, destination, edits, wrap_io) };
    result.map_err(|error| match error { Failure::Callback(error) => Failure::Callback(wrap_io(error)), other => other })
}
fn append_unchanged<E>(source_start: i32, length: i32, destination: &dyn Appendable<E>, edits: &mut Edits)
    -> Result<(), Failure<E>> {
    if length > 0 {
        edits.add_unchanged(length).map_err(Failure::from)?;
        destination.append_sequence([source_start, source_start.wrapping_add(length)]).map_err(Failure::Callback)?;
    }
    Ok(())
}
fn append_code_point<E>(destination: &dyn Appendable<E>, cp: i32) -> Result<i32, Failure<E>> {
    if cp <= 0xffff { destination.append_char(cp as u16).map_err(Failure::Callback)?; Ok(1) }
    else {
        destination.append_char((0xd7c0 + (cp >> 10)) as u16).map_err(Failure::Callback)?;
        destination.append_char((0xdc00 + (cp & 0x3ff)) as u16).map_err(Failure::Callback)?; Ok(2)
    }
}
fn append_result<E>(result: i32, length: i32, destination: &dyn Appendable<E>, edits: &mut Edits)
    -> Result<(), Failure<E>> {
    if result < 0 { edits.add_unchanged(length).map_err(Failure::from)?; append_code_point(destination, !result)?; }
    else if result <= 31 { add_replace(edits, length, result)?; }
    else { let count = append_code_point(destination, result)?; add_replace(edits, length, count)?; }
    Ok(())
}
struct Context<'a, E> { source: &'a dyn Source<E>, cp_start: i32, cp_limit: i32, index: i32, direction: i8 }
impl<E> Context<'_, E> {
    fn next(&mut self, direction: i8) -> Result<i32, E> {
        if direction != 0 {
            self.direction = direction;
            self.index = if direction > 0 { self.cp_limit } else { self.cp_start };
        }
        if self.direction > 0 && self.index < self.source.length()? {
            let cp = code_point_at(self.source, self.index)?; self.index = self.index.wrapping_add(char_count(cp)); Ok(cp)
        } else if self.direction < 0 && self.index > 0 {
            let cp = code_point_before(self.source, self.index)?; self.index = self.index.wrapping_sub(char_count(cp)); Ok(cp)
        } else { Ok(-1) }
    }
}
fn ordinary<E>(locale: u8, source: &dyn Source<E>, destination: &dyn Appendable<E>, edits: &mut Edits,
    wrap_io: &mut dyn FnMut(E) -> E) -> Result<(), Failure<E>> {
    let mut context: Option<Context<'_, E>> = None;
    let mut previous: i32 = 0;
    let mut index: i32 = 0;
    let length = source.length().map_err(Failure::Callback)?;
    while index < length {
        let lead = source.char_at(index).map_err(Failure::Callback)?;
        if let Some(delta) = upper_fast_delta(lead, locale) {
            index = index.wrapping_add(1);
            if delta == 0 { continue; }
            append_unchanged(previous, index - 1 - previous, destination, edits)?;
            destination.append_char(i32::from(lead).wrapping_add(delta) as u16).map_err(Failure::Callback)?;
            add_replace(edits, 1, 1)?; previous = index; continue;
        }
        let cp_start = index; index = index.wrapping_add(1);
        let cp = if high(lead) && index < length {
            let trail = source.char_at(index).map_err(Failure::Callback)?;
            if low(trail) { index = index.wrapping_add(1); code_point(lead, trail) } else { i32::from(lead) }
        } else { i32::from(lead) };
        match context.as_mut() {
            None => {
                // Original StringContextIterator ctor reads length even though
                // this particular next() uses a LIVE length on forward reads.
                let _limit = source.length().map_err(Failure::Callback)?;
                context = Some(Context { source, cp_start, cp_limit: index, index: 0, direction: 0 });
            }
            Some(context) => { context.cp_start = cp_start; context.cp_limit = index; context.direction = 0; }
        }
        append_unchanged(previous, cp_start - previous, destination, edits)?;
        previous = cp_start;
        let mut iterate = |direction| context.as_mut().expect("actual initialized context").next(direction);
        let mut mapping = |mapping| destination.append_mapping(mapping).map_err(&mut *wrap_io);
        let result = full_upper(cp, locale, Some(&mut iterate), &mut mapping).map_err(Failure::Callback)?;
        if result >= 0 { append_result(result, index - cp_start, destination, edits)?; previous = index; }
    }
    append_unchanged(previous, index - previous, destination, edits)
}
fn high(c: u16) -> bool { (0xd800..=0xdbff).contains(&c) }
fn low(c: u16) -> bool { (0xdc00..=0xdfff).contains(&c) }
fn code_point(lead: u16, trail: u16) -> i32 { ((i32::from(lead) - 0xd800) << 10) + i32::from(trail) - 0xdc00 + 0x10000 }
fn char_count(cp: i32) -> i32 { if cp >= 0x10000 { 2 } else { 1 } }
fn code_point_at<E>(source: &dyn Source<E>, index: i32) -> Result<i32, E> {
    let lead = source.char_at(index)?;
    if high(lead) && index + 1 < source.length()? {
        let trail = source.char_at(index + 1)?;
        if low(trail) { return Ok(code_point(lead, trail)); }
    }
    Ok(i32::from(lead))
}
fn code_point_before<E>(source: &dyn Source<E>, index: i32) -> Result<i32, E> {
    let trail = source.char_at(index - 1)?;
    if low(trail) && index > 1 {
        let lead = source.char_at(index - 2)?;
        if high(lead) { return Ok(code_point(lead, trail)); }
    }
    Ok(i32::from(trail))
}
const VOWEL: u32 = 0x1000;
const YPOGEGRAMMENI: u32 = 0x2000;
const ACCENT: u32 = 0x4000;
const DIALYTIKA: u32 = 0x8000;
const COMBINING_DIALYTIKA: u32 = 0x10000;
const EITHER_DIALYTIKA: u32 = DIALYTIKA | COMBINING_DIALYTIKA;
fn followed_by_cased<E>(source: &dyn Source<E>, mut index: i32) -> Result<bool, E> {
    while index < source.length()? {
        let cp = code_point_at(source, index)?;
        let kind = type_or_ignorable(cp);
        if kind & 4 != 0 { index += char_count(cp); }
        else { return Ok(kind != 0); }
    }
    Ok(false)
}
fn greek<E>(source: &dyn Source<E>, destination: &dyn Appendable<E>, edits: &mut Edits,
    wrap_io: &mut dyn FnMut(E) -> E) -> Result<(), Failure<E>> {
    let mut state = 0;
    let mut index = 0;
    while index < source.length().map_err(Failure::Callback)? {
        let cp = code_point_at(source, index).map_err(Failure::Callback)?;
        let mut next = index + char_count(cp);
        let kind = type_or_ignorable(cp);
        let mut next_state = if kind & 4 != 0 { state & 1 } else if kind != 0 { 1 } else { 0 };
        let mut data = greek_letter_data(cp);
        if data != 0 {
            let mut upper = (data & 0x3ff) as u16;
            if data & VOWEL != 0 && state & 2 != 0 && (upper == 0x0399 || upper == 0x03a5) { data |= DIALYTIKA; }
            let mut ypogegrammeni = i32::from(data & YPOGEGRAMMENI != 0);
            while next < source.length().map_err(Failure::Callback)? {
                let diacritic = greek_diacritic_data(i32::from(source.char_at(next).map_err(Failure::Callback)?));
                if diacritic == 0 { break; }
                data |= diacritic; if diacritic & YPOGEGRAMMENI != 0 { ypogegrammeni += 1; } next += 1;
            }
            if data & (VOWEL | ACCENT | DIALYTIKA) == (VOWEL | ACCENT) { next_state |= 2; }
            let mut tonos = false;
            if upper == 0x0397 && data & ACCENT != 0 && ypogegrammeni == 0 && state & 1 == 0
                && !followed_by_cased(source, next).map_err(Failure::Callback)? {
                // Preserve this tree's actual i==next condition, not a guessed
                // intended cp-length test or changed C++ optimization.
                if index == next { upper = 0x0389; } else { tonos = true; }
            } else if data & DIALYTIKA != 0 {
                if upper == 0x0399 { upper = 0x03aa; data &= !EITHER_DIALYTIKA; }
                else if upper == 0x03a5 { upper = 0x03ab; data &= !EITHER_DIALYTIKA; }
            }
            let mut changed = source.char_at(index).map_err(Failure::Callback)? != upper || ypogegrammeni > 0;
            let mut at = index + 1;
            if data & EITHER_DIALYTIKA != 0 {
                changed |= at >= next || source.char_at(at).map_err(Failure::Callback)? != 0x0308; at += 1;
            }
            if tonos { changed |= at >= next || source.char_at(at).map_err(Failure::Callback)? != 0x0301; at += 1; }
            let old = next - index;
            let new = at - index + ypogegrammeni;
            changed |= old != new;
            if changed { add_replace(edits, old, new)?; } else { edits.add_unchanged(old).map_err(Failure::from)?; }
            // This original overload has Edits and no OMIT_UNCHANGED_TEXT, so
            // BOTH changed and unchanged Greek runs append their real chars.
            destination.append_char(upper).map_err(Failure::Callback)?;
            if data & EITHER_DIALYTIKA != 0 { destination.append_char(0x0308).map_err(Failure::Callback)?; }
            if tonos { destination.append_char(0x0301).map_err(Failure::Callback)?; }
            while ypogegrammeni > 0 { destination.append_char(0x0399).map_err(Failure::Callback)?; ypogegrammeni -= 1; }
        } else {
            let mut mapping = |mapping| destination.append_mapping(mapping).map_err(&mut *wrap_io);
            let result = full_upper(cp, 4, None, &mut mapping).map_err(Failure::Callback)?;
            append_result(result, next - index, destination, edits)?;
        }
        index = next; state = next_state;
    }
    Ok(())
}
