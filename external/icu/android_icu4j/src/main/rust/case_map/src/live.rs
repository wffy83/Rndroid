// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original live CharSequence case-data and synchronous context callbacks.
//! The Android loop/Appendable/Edits remain at their original Rust consumers;
//! the same ICU4C engine owns every Unicode table and full mapping algorithm.
use std::{any::Any, ffi::c_void, panic::{catch_unwind, AssertUnwindSafe, resume_unwind},
    sync::{Arc, Mutex}};
extern "C" {
    // ABI-INTEROP: ucase_getSingleton
    fn native_icu_case_upper_fast(lead: u16, case_locale: i32, delta: *mut i32) -> bool;
    // ABI-INTEROP: ucase_getTypeOrIgnorable
    fn native_icu_case_type(c: i32) -> i32;
    // ABI-INTEROP: ucase_toFullUpper
    fn native_icu_case_upper_full(c: i32, case_locale: i32, context: *mut c_void,
        iterator: Option<unsafe extern "C" fn(*mut c_void, i8) -> i32>,
        mapping: unsafe extern "C" fn(*mut c_void, *const u16, i32, i32, i32, u8) -> bool) -> i32;
    // ABI-INTEROP: getLetterData
    fn native_icu_greek_letter_data(c: i32) -> u32;
    // ABI-INTEROP: getDiacriticData
    fn native_icu_greek_diacritic_data(c: i32) -> u32;
}
/// Original fast-table/trie decision; None enters the original slow path,
/// Some(0) skips unchanged text without changing virtual source-read order.
pub fn upper_fast_delta(lead: u16, case_locale: u8) -> Option<i32> {
    let mut delta = 0;
    // SAFETY: original immutable engine tables; scalar output is stack-bounded.
    unsafe { native_icu_case_upper_fast(lead, i32::from(case_locale), &mut delta) }.then_some(delta)
}
/// Original UCaseProps NONE/LOWER/UPPER/TITLE plus IGNORABLE bit, same shared data.
pub fn type_or_ignorable(c: i32) -> i32 { unsafe { native_icu_case_type(c) } }
/// Original GreekUpper letter-data bits, exactly matching the ICU4J baseline
/// UPPER_MASK/HAS_VOWEL/YPOGEGRAMMENI/ACCENT/DIALYTIKA constants.
pub fn greek_letter_data(c: i32) -> u32 { unsafe { native_icu_greek_letter_data(c) } }
/// Original Greek combining-diacritic facts from the same engine's table.
pub fn greek_diacritic_data(c: i32) -> u32 { unsafe { native_icu_greek_diacritic_data(c) } }

// These are the original UCaseProps.exceptions immutable String and the two
// original upper-case Armenian literal Strings. This is their ONE language
// representation, not an algorithm/data lookup cache or a mapping substring.
static EXCEPTIONS_STRING: Mutex<Option<Arc<Vec<u16>>>> = Mutex::new(None);
static ARMENIAN_EAST_STRING: Mutex<Option<Arc<Vec<u16>>>> = Mutex::new(None);
static ARMENIAN_DEFAULT_STRING: Mutex<Option<Arc<Vec<u16>>>> = Mutex::new(None);

/// SAME original immutable full String and interval passed to Appendable.
/// The mature engine/data provide all characters and original start/end facts.
#[derive(Clone, Copy)]
pub struct MappingString {
    units: &'static [u16],
    range: [i32; 2],
    kind: u8,
}
impl MappingString {
    /// Original append(String, start, end) interval, never rebased to a substring.
    pub fn range(&self) -> [i32; 2] { self.range }
    /// Retains the same immutable mapping value. The original field's lock is
    /// released before Appendable/filter/watcher/character/user callbacks.
    pub fn string_value(&self) -> Result<Arc<Vec<u16>>, super::Error> {
        let field = match self.kind {
            0 => &EXCEPTIONS_STRING,
            1 => &ARMENIAN_EAST_STRING,
            2 => &ARMENIAN_DEFAULT_STRING,
            _ => unreachable!("mature UCaseProps full String kind"),
        };
        let mut field = field.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(value) = field.as_ref() { return Ok(value.clone()); }
        let mut units = Vec::new();
        units.try_reserve_exact(self.units.len()).map_err(|_| super::Error::Allocation)?;
        units.extend_from_slice(self.units);
        let object = Arc::new(units);
        *field = Some(object.clone());
        Ok(object)
    }
}
enum Failure<E> { Callback(E), Panic(Box<dyn Any + Send>) }
struct Context<'iter, 'map, E> {
    iterator: Option<&'iter mut dyn FnMut(i8) -> Result<i32, E>>,
    mapping: &'map mut dyn FnMut(MappingString) -> Result<(), E>,
    failure: Option<Failure<E>>,
}
// ABI-INTEROP: UCaseContextIterator
unsafe extern "C" fn iterate<E>(context: *mut c_void, direction: i8) -> i32 {
    let context = &mut *context.cast::<Context<'_, '_, E>>();
    if context.failure.is_some() { return -1; }
    let callback = context.iterator.as_mut().expect("actual nonnull original ContextIterator");
    match catch_unwind(AssertUnwindSafe(|| callback(direction))) {
        Ok(Ok(c)) => c,
        Ok(Err(error)) => { context.failure = Some(Failure::Callback(error)); -1 }
        Err(panic) => { context.failure = Some(Failure::Panic(panic)); -1 }
    }
}
// ABI-INTEROP: ucase_toFullUpper
unsafe extern "C" fn mapped<E>(context: *mut c_void, text: *const u16, length: i32,
    start: i32, end: i32, kind: u8) -> bool {
    let context = &mut *context.cast::<Context<'_, '_, E>>();
    if context.failure.is_some() { return false; }
    // SAME immutable process-resident engine data/literal survives every alias;
    // length and interval are computed by its original mapping producer.
    let text = MappingString { units: std::slice::from_raw_parts(text, length as usize),
        range: [start, end], kind };
    match catch_unwind(AssertUnwindSafe(|| (context.mapping)(text))) {
        Ok(Ok(())) => true,
        Ok(Err(error)) => { context.failure = Some(Failure::Callback(error)); false }
        Err(panic) => { context.failure = Some(Failure::Panic(panic)); false }
    }
}
/// Original UCaseProps.toFullUpper over the caller's SAME live source context.
/// iterator receives original direction -1/+1/0 and returns a code point or -1;
/// source reads remain virtual and can fail at their original point. None keeps
/// original null-iterator behavior (including Greek's non-letter fallback).
/// mapping receives the SAME full exceptions/literal String plus its original
/// interval for the Appendable call BEFORE returning its length. The Android
/// adapter retains its original IOException wrapping. No substring is published.
/// Return is original ~self, scalar>31, or string length0..31. There is no
/// whole-source snapshot, mapping-copy allocation, pending-error getter or queue.
pub fn full_upper<E>(c: i32, case_locale: u8,
    iterator: Option<&mut dyn FnMut(i8) -> Result<i32, E>>,
    mapping: &mut dyn FnMut(MappingString) -> Result<(), E>) -> Result<i32, E> {
    let has_iterator = iterator.is_some();
    let mut context = Context { iterator, mapping, failure: None };
    // SAFETY: same-stack callbacks/borrows survive the entire synchronous engine
    // call. Every callback catches Rust panic and suppresses later external calls
    // after the first failure; no owned E/panic crosses the C ABI or is discarded.
    let result = unsafe { native_icu_case_upper_full(c, i32::from(case_locale),
        (&mut context as *mut Context<'_, '_, E>).cast(),
        if has_iterator { Some(iterate::<E>) } else { None }, mapped::<E>) };
    match context.failure {
        None => Ok(result),
        Some(Failure::Callback(error)) => Err(error),
        // Resume only after C++ returned. Existing outer Native callback panic
        // boundary receives the actual panic, never Rust unwinding through C++.
        Some(Failure::Panic(panic)) => resume_unwind(panic),
    }
}
