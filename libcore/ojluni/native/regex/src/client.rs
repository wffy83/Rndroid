// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless Pattern.matches SDK client; no Pattern, cache or ICU engine in APP.
#[cfg(native_framework_libcore)]
use crate::native_regex_abi;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
use native_regex_abi as abi;
extern "C" {
    fn native_regex_compile_sdk(input: abi::Text, output: *mut abi::Pattern,
        pattern_syntax: *mut bool) -> *mut c_void;
    fn native_regex_matches_sdk(pattern: *const u16, pattern_length: usize, pattern_present: bool,
        input: *const u16, input_length: usize, input_present: bool, matched: *mut bool,
        pattern_syntax: *mut bool) -> *mut c_void;
}

/// Opaque original compiled Pattern. Cloning retains the same CoreOj instance/ICU peer.
pub struct Pattern(abi::Pattern);
unsafe impl Send for Pattern {}
unsafe impl Sync for Pattern {}
impl Clone for Pattern {
    fn clone(&self) -> Self { unsafe { (self.0.object.retain)(self.0.object.data); } Self(self.0) }
}
impl Drop for Pattern {
    fn drop(&mut self) { unsafe { (self.0.object.release)(self.0.object.data); } }
}
/// Opaque original Matcher; mutable groups/input/peer belong only to CoreOj.
pub struct Matcher(abi::Matcher);
unsafe impl Send for Matcher {}
unsafe impl Sync for Matcher {}
impl Drop for Matcher {
    fn drop(&mut self) { unsafe { (self.0.object.release)(self.0.object.data); } }
}
fn text(input: Option<&[u16]>) -> abi::Text {
    input.map_or(abi::Text { data: std::ptr::null(), length: 0 },
        |input| abi::Text { data: input.as_ptr(), length: input.len() })
}
fn checked(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
impl Pattern {
    /// Compiles through the shared original Pattern owner with flags=0.
    pub fn compile(input: Option<&[u16]>) -> Result<Self, MatchError> {
        let mut output = std::mem::MaybeUninit::uninit();
        let mut syntax = false;
        let failure = unsafe { native_regex_compile_sdk(text(input), output.as_mut_ptr(), &mut syntax) };
        if failure.is_null() { Ok(Self(unsafe { output.assume_init() })) }
        else {
            let failure = unsafe { CallbackFailure::from_owned_handle(failure) };
            Err(if syntax { MatchError::PatternSyntax(failure) } else { MatchError::Other(failure) })
        }
    }
    /// Original matcher constructor; it keeps the same compiled Pattern and original input.
    pub fn matcher(&self, input: Option<&[u16]>) -> Result<Matcher, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        checked(unsafe { (self.0.matcher)(self.0.object.data, text(input), output.as_mut_ptr()) })?;
        Ok(Matcher(unsafe { output.assume_init() }))
    }
}
impl Matcher {
    /// Original reset/find/append/tail path on the same CoreOj Matcher.
    /// The selected replacement is Utilities.trim's fixed "$1"; other syntax
    /// remains an explicit owner boundary, not a second APP replacement engine.
    pub fn replace_all(&self,replacement:Option<&[u16]>)->Result<Vec<u16>,CallbackFailure>{
        // API: M:java.util.regex.Matcher#replaceAll(String)
        unsafe extern "C" fn receive(context:*mut c_void,value:abi::Text)->*mut c_void{
            let output=&mut *context.cast::<Vec<u16>>();
            if output.try_reserve_exact(value.length).is_err(){
                return native_throwable_sdk::out_of_memory_failure().into_owned_handle();
            }
            if value.length!=0{output.extend_from_slice(std::slice::from_raw_parts(value.data,value.length));}
            std::ptr::null_mut()
        }
        let mut output=Vec::new();
        checked(unsafe{(self.0.replace_all)(self.0.object.data,text(replacement),
            (&mut output as *mut Vec<u16>).cast(),receive)})?;
        Ok(output)
    }
    /// Original find(): the same shared Matcher advances and updates its own groups.
    pub fn find(&self) -> Result<bool, CallbackFailure> {
        let mut matched = false;
        checked(unsafe { (self.0.find)(self.0.object.data, &mut matched) })?;
        Ok(matched)
    }
    /// Executes full-match on this same original Matcher, preserving captured groups.
    pub fn matches(&self) -> Result<bool, CallbackFailure> {
        let mut matched = false;
        checked(unsafe { (self.0.matches)(self.0.object.data, &mut matched) })?;
        Ok(matched)
    }
    /// Reads an original capture; null denotes an unmatched group, not an empty String.
    pub fn group(&self, group: i32) -> Result<Option<Vec<u16>>, CallbackFailure> {
        // API: M:java.util.regex.Matcher#group(int)
        unsafe extern "C" fn receive(output: *mut c_void, value: abi::Text) {
            *output.cast::<Option<Option<Vec<u16>>>>() = Some(if value.data.is_null() { None }
                else { Some(std::slice::from_raw_parts(value.data, value.length).to_vec()) });
        }
        let mut result = None;
        checked(unsafe { (self.0.group)(self.0.object.data, group,
            (&mut result as *mut Option<Option<Vec<u16>>>).cast(), receive) })?;
        Ok(result.expect("synchronous original Matcher group result"))
    }
}
/// The actual compile producer's catch boundary, not classification from a message.
pub enum MatchError {
    /// Original PatternSyntaxException returned by PatternNative.compileImpl.
    PatternSyntax(CallbackFailure),
    /// A different original error, or an unclassified Native boundary failure.
    Other(CallbackFailure),
}
impl MatchError {
    /// Transfer the same owned failure, without recapture or wrapping.
    pub fn into_callback_failure(self) -> CallbackFailure {
        match self { Self::PatternSyntax(error) | Self::Other(error) => error }
    }
}
/// Original Pattern.matches, including nullable arguments and UTF-16 positions.
pub fn matches(pattern: Option<&[u16]>, input: Option<&[u16]>) -> Result<bool, MatchError> {
    let units = |value: Option<&[u16]>| value.map_or((std::ptr::null(), 0),
        |value| (value.as_ptr(), value.len()));
    let ((pattern_pointer, pattern_length), (input_pointer, input_length)) = (units(pattern), units(input));
    let mut matched = false;
    let mut pattern_syntax = false;
    let failure = unsafe { native_regex_matches_sdk(pattern_pointer, pattern_length, pattern.is_some(),
        input_pointer, input_length, input.is_some(), &mut matched, &mut pattern_syntax) };
    if failure.is_null() { Ok(matched) }
    else {
        let error = unsafe { CallbackFailure::from_owned_handle(failure) };
        Err(if pattern_syntax { MatchError::PatternSyntax(error) } else { MatchError::Other(error) })
    }
}
