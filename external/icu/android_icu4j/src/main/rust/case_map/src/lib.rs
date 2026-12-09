// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ICU4J CaseMap.toUpper + Edits fine data for Android TextUtils.
//! Reuses this platform's shared ICU4C engine/data; no independent default,
//! numeric locale state, cached Unicode tables or copied case-mapping engine.
#![deny(warnings)]
#![deny(missing_docs)]
use std::ffi::c_void;
mod live;
pub use live::*;
pub mod live_source;
mod edits;
pub use edits::{Edits, EditsError, FineIterator};

/// Actual fine edit, in original UTF-16 source and destination coordinates.
#[derive(Clone, Copy, Debug)]
pub struct FineEdit {
    /// First source unit in this piece.
    pub source: i32,
    /// First destination unit.
    pub destination: i32,
    /// Original piece length.
    pub old_length: i32,
    /// Replacement piece length.
    pub new_length: i32,
    /// Real ICU Edits.hasChange for this fine piece.
    pub changed: bool,
}
/// Original new result contents plus the SAME real fine mapping facts.
pub struct UpperResult {
    /// Uppercased UTF-16, including unchanged isolated surrogates.
    pub text: Vec<u16>,
    /// Actual Edits.hasChanges, not guessed content inequality.
    pub changed: bool,
    /// All fine pieces, including unchanged ones.
    pub edits: Vec<FineEdit>,
}
/// Failures from this actual language/engine boundary. The Android consumer
/// maps Allocation to its existing OOM producer, never fabricates IO/IAE for ICU.
#[derive(Debug)]
pub enum Error {
    /// Native/Rust/ICU allocation failure.
    Allocation,
    /// Actual positive ICU UErrorCode; retains unpaired errors as opaque Native.
    Icu(i32),
}
impl std::fmt::Display for Error {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Allocation => output.write_str("CaseMap allocation failed"),
            Self::Icu(code) => write!(output, "CaseMap ICU failure {code}") }
    }
}
impl std::error::Error for Error {}
extern "C" {
    // ABI-INTEROP: CaseMap::toUpper
    fn native_icu_case_map_upper(locale: u8, text: *const u16, length: i32,
        context: *mut c_void,
        text_output: unsafe extern "C" fn(*mut c_void, *const u16, i32, bool) -> bool,
        edit_output: unsafe extern "C" fn(*mut c_void, i32, i32, i32, i32, bool) -> bool) -> i32;
}
/// Original case-locale category from the SAME Locale.getLanguage value. This
/// does not read general/FORMAT/ICU defaults; actual Android caller resolves it.
pub fn case_locale(language: &[u16]) -> u8 {
    // UCaseProps.getCaseLocale(Locale) reads ONLY getLanguage, compares exactly
    // these original two/three-letter forms and otherwise selects root. Locale
    // defaults are resolved by the real Android caller, not ICU4C global state.
    let is = |value: &str| language.iter().copied().eq(value.bytes().map(u16::from));
    if is("tr") || is("az") || is("tur") || is("aze") { 2 }
    else if is("lt") || is("lit") { 3 }
    else if is("el") || is("ell") { 4 }
    else if is("nl") || is("nld") { 5 }
    else if is("hy") || is("hye") { 6 }
    else { 1 }
}
struct Output { value: UpperResult, failed: bool }
// ABI-INTEROP: CaseMap::toUpper
unsafe extern "C" fn receive_text(context: *mut c_void, text: *const u16, length: i32,
    changed: bool) -> bool {
    let output = &mut *context.cast::<Output>();
    if output.value.text.try_reserve_exact(length as usize).is_err() { output.failed = true; return false; }
    if length != 0 { output.value.text.extend_from_slice(std::slice::from_raw_parts(text, length as usize)); }
    output.value.changed = changed;
    true
}
// ABI-INTEROP: CaseMap::toUpper
unsafe extern "C" fn receive_edit(context: *mut c_void, source: i32, destination: i32,
    old_length: i32, new_length: i32, changed: bool) -> bool {
    let output = &mut *context.cast::<Output>();
    if output.value.edits.try_reserve(1).is_err() { output.failed = true; return false; }
    output.value.edits.push(FineEdit { source, destination, old_length, new_length, changed });
    true
}
/// CaseMap.toUpper default-options primitive family. language is from the SAME
/// actual Locale (or original general Locale.getDefault resolved by the caller),
/// never a locale tag reconstructed by ICU or an engine-global default.
pub fn to_upper_utf16(language: &[u16], text: &[u16]) -> Result<UpperResult, Error> {
    let length = i32::try_from(text.len()).map_err(|_| Error::Allocation)?;
    let mut output = Output { value: UpperResult { text: Vec::new(), changed: false, edits: Vec::new() }, failed: false };
    // SAFETY: bounded immutable UTF-16 and two same-stack synchronous callbacks;
    // output/Edits are copied while alive. No Rust callback unwinds or saves peers.
    let code = unsafe { native_icu_case_map_upper(case_locale(language), text.as_ptr(), length,
        (&mut output as *mut Output).cast(), receive_text, receive_edit) };
    if output.failed || code == 7 { return Err(Error::Allocation); }
    if code > 0 { return Err(Error::Icu(code)); }
    Ok(output.value)
}
