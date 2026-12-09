// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TextDirectionHeuristics algorithms, including isolate skipping and
//! Character's UNDEFINED fallback. No second Unicode database/default locale.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;

/// Original TextDirectionHeuristics selection on the supplied UTF-16 text.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TextDirection {
    /// Unconditionally left-to-right.
    Ltr,
    /// Unconditionally right-to-left.
    Rtl,
    /// First strong character, with left-to-right fallback.
    FirstStrongLtr,
    /// First strong character, with right-to-left fallback.
    FirstStrongRtl,
    /// Any strong right-to-left character, otherwise left-to-right.
    AnyRtlLtr,
    /// Original Locale.getDefault / TextUtils direction strategy.
    Locale,
}

impl TextDirection {
    /// Evaluates this same heuristic, including original isolate skipping and UNDEFINED rules.
    pub fn is_rtl(self, text: &[u16]) -> Result<bool, CallbackFailure> {
        self.evaluate(&SliceSource(text), 0, text.len() as i32)
    }
    /// Original built-in heuristic's CharSequence overload. The range guards
    /// call the actual virtual length only at the original short-circuit point;
    /// the algorithm reads the live source, not a String or copied char array.
    pub fn is_rtl_text(self, text: Option<&dyn crate::native_spannable::Text>, start: i32, count: i32)
        -> Result<bool, CallbackFailure> {
        let text = text.ok_or_else(|| native_throwable_sdk::illegal_argument_message(None))?;
        if start < 0 || count < 0 || text.len()?.wrapping_sub(count) < start {
            return Err(native_throwable_sdk::illegal_argument_message(None));
        }
        self.evaluate(&TextSource(text), start, count)
    }
    /// Original char[] overload: CharBuffer.wrap first dereferences the array,
    /// then the same CharSequence range and heuristic logic runs. Every array
    /// element access is short-lived; no guard spans locale or virtual calls.
    pub fn is_rtl_array(self, text: Option<&crate::native_measured_text::CharArray>, start: i32, count: i32)
        -> Result<bool, CallbackFailure> {
        let text = text.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let source = ArraySource(text);
        if start < 0 || count < 0 || source.len()?.wrapping_sub(count) < start {
            return Err(native_throwable_sdk::illegal_argument_message(None));
        }
        self.evaluate(&source, start, count)
    }
    fn evaluate(self, text: &dyn Source, start: i32, count: i32) -> Result<bool, CallbackFailure> {
        match self {
            Self::Ltr => return Ok(false),
            Self::Rtl => return Ok(true),
            Self::Locale => {
                let locale = native_locale_client::LocaleValue::default_value().map_err(default_failure)?;
                let units = locale.language_tag_units_classified().map_err(|error| match error {
                    native_locale_client::FieldsError::Allocation => native_throwable_sdk::out_of_memory_failure(),
                    error => CallbackFailure::new(error),
                })?;
                let tag = String::from_utf16(&units).map_err(CallbackFailure::new)?;
                let direction = crate::native_text_utils_layout_direction::layout_direction(&tag, locale.is_root())
                    .map_err(|detail| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, detail)))?;
                return Ok(direction == 1);
            }
            _ => {}
        }
        let mut index = start;
        let end = start.wrapping_add(count);
        let mut open_isolates: i32 = 0;
        while index < end {
            // Character.codePointAt(CharSequence, i) checks cs.length AFTER the
            // first virtual charAt, and may read the trailing surrogate beyond
            // this heuristic range (but never beyond the live sequence).
            let mut code = u32::from(text.char_at(index)?);
            let next = index.wrapping_add(1);
            if (0xd800..=0xdbff).contains(&code) && next < text.len()? {
                let low = text.char_at(next)?;
                if (0xdc00..=0xdfff).contains(&low) {
                    code = 0x10000 + ((code - 0xd800) << 10) + u32::from(low - 0xdc00);
                }
            }
            if (0x2066..=0x2068).contains(&code) {
                open_isolates = open_isolates.wrapping_add(1);
            } else if code == 0x2069 {
                if open_isolates > 0 { open_isolates -= 1; }
            } else if open_isolates == 0 {
                if let Some(rtl) = strong_direction(code) {
                    if self != Self::AnyRtlLtr || rtl { return Ok(rtl); }
                }
            }
            index = index.wrapping_add(if code >= 0x10000 { 2 } else { 1 });
        }
        Ok(self == Self::FirstStrongRtl)
    }
}

// Only the original CharSequence reads shared by the built-in algorithms.
// These borrowed language projections add no text allocation or state owner.
trait Source {
    fn len(&self) -> Result<i32, CallbackFailure>;
    fn char_at(&self, index: i32) -> Result<u16, CallbackFailure>;
}
struct SliceSource<'a>(&'a [u16]);
impl Source for SliceSource<'_> {
    fn len(&self) -> Result<i32, CallbackFailure> { Ok(self.0.len() as i32) }
    fn char_at(&self, index: i32) -> Result<u16, CallbackFailure> {
        self.0.get(index as usize).copied().ok_or_else(|| array_index(index, self.0.len()))
    }
}
struct ArraySource<'a>(&'a crate::native_measured_text::CharArray);
impl Source for ArraySource<'_> {
    fn len(&self) -> Result<i32, CallbackFailure> { Ok(self.0.elements().len() as i32) }
    fn char_at(&self, index: i32) -> Result<u16, CallbackFailure> {
        // A real CharBuffer.get(index) has a Buffer.checkIndex failure, not the
        // ArrayIndexOutOfBoundsException of a direct char[] element expression.
        self.0.elements().get(index as usize).copied()
            .ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(None))
    }
}
struct TextSource<'a>(&'a dyn crate::native_spannable::Text);
impl Source for TextSource<'_> {
    fn len(&self) -> Result<i32, CallbackFailure> { self.0.len() }
    fn char_at(&self, index: i32) -> Result<u16, CallbackFailure> { self.0.char_at(index) }
}
fn array_index(index: i32, length: usize) -> CallbackFailure {
    native_throwable_sdk::array_index_out_of_bounds_message(Some(
        &format!("length={length}; index={index}").to_utf16_vec()))
}

fn default_failure(mut error: native_locale_client::DefaultError) -> CallbackFailure {
    if let Some(readout) = error.exception_readout() {
        if let Some(original) = error.take_original_failure() {
            return unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
                error: native_thread_abi::Failure { payload: original.payload, destroy: original.destroy,
                    describe: original.describe }, thread_death: readout.operations.thread_death,
                print_stack: readout.operations.print_stack, readout,
            }) };
        }
    }
    CallbackFailure::new(error)
}

fn strong_direction(code: u32) -> Option<bool> {
    match crate::native_character_client::directionality(code as i32) {
        0 => Some(false),
        1 | 2 => Some(true),
        -1 => {
            if (0x0590..=0x08ff).contains(&code) || (0xfb1d..=0xfdcf).contains(&code)
                || (0xfdf0..=0xfdff).contains(&code) || (0xfe70..=0xfeff).contains(&code)
                || (0x10800..=0x10fff).contains(&code) || (0x1e800..=0x1efff).contains(&code) {
                Some(true)
            } else if (0x2065..=0x2069).contains(&code) || (0xfff0..=0xfff8).contains(&code)
                || (0xe0000..=0xe0fff).contains(&code) || (0xfdd0..=0xfdef).contains(&code)
                || code & 0xfffe == 0xfffe || (0x20a0..=0x20cf).contains(&code)
                || (0xd800..=0xdfff).contains(&code) { None } else { Some(false) }
        }
        _ => None,
    }
}
