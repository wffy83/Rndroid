// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Pattern.compile/Pattern.matcher/Matcher.matches/group for QueryBuilder's
//! static aggregation Pattern. ICU remains the mature shared peer, not a Framework copy.

#[cfg(native_framework_libcore)]
use crate::native_regex_abi;
#[cfg(native_core_oj_image)]
use crate::native_core_oj::native_core_libart;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_core_oj::native_core_libart;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_regex_abi as abi;
use native_handler_runtime::CallbackFailure;
use crate::native_string_builder::{AppendError,Error as BuilderError,StringBuilder};
use std::{ffi::c_void, ptr::NonNull, sync::{Arc, Mutex}};

/// Original immutable compiled Pattern, owned only by CoreOj.
/// peer / member ownership / shared ICU RegexPattern / last Pattern and Matcher release.
/// _source / member ownership / original UTF-16 pattern / last Pattern and Matcher release.
pub struct Pattern {
    peer: super::Pattern,
    _source: Vec<u16>,
}
// RegexPattern is immutable; each matcher has a separate original ICU peer.
unsafe impl Send for Pattern {}
unsafe impl Sync for Pattern {}
struct MatcherPeer(NonNull<c_void>);
impl Drop for MatcherPeer {
    fn drop(&mut self) { unsafe { native_icu_matcher_release(self.0.as_ptr()); } }
}
// peer / member ownership / mutable ICU peer / Matcher destruction, before backing storage.
// _pattern / member ownership / same immutable CoreOj Pattern / after peer destruction.
// input / member ownership and capture loans / same immutable UTF-16 input / after peer and final capture loan.
// peer_input / member ownership / last successfully bound backing, including failed reset / after peer.
// groups / member ownership / original UTF-16 capture offsets / Matcher destruction.
struct MatcherState {
    // Peer must be destroyed before its immutable input or Pattern references.
    peer: MatcherPeer,
    _pattern: Arc<Pattern>,
    // Same immutable String storage, also loanable outside the private state guard.
    input: Arc<Vec<u16>>,
    peer_input: Arc<Vec<u16>>,
    groups: Vec<i32>,
    found: bool,
    mod_count: i32,
    append_pos: i32,
}
unsafe impl Send for MatcherState {}
/// Original mutable Matcher, owned only by CoreOj.
/// 0 / member ownership / original peer, Pattern, input and groups / last Matcher release.
/// Mutex protects this owner state; no guard is held across external callbacks.
pub struct Matcher(Mutex<MatcherState>);
extern "C" {
    fn native_icu_matcher_create(pattern: *const c_void, code: *mut i32, kind: *mut i32) -> *mut c_void;
    fn native_icu_matcher_release(peer: *mut c_void);
    fn native_icu_matcher_group_count(peer: *const c_void) -> i32;
    fn native_icu_matcher_set_input(peer: *mut c_void, input: *const u16, length: i32,
        code: *mut i32, kind: *mut i32) -> bool;
    fn native_icu_matcher_matches(peer: *mut c_void, groups: *mut i32) -> bool;
    fn native_icu_matcher_find(peer: *mut c_void, groups: *mut i32) -> bool;
}
unsafe fn text<'a>(value: abi::Text) -> Option<&'a [u16]> {
    if value.data.is_null() { None } else {
        Some(std::slice::from_raw_parts(value.data, value.length))
    }
}
impl Pattern {
    /// Original Pattern.pattern(): borrow this same immutable UTF-16 source.
    pub fn pattern(&self) -> &[u16] { &self._source }
    /// Original flags-zero compile; syntax tag belongs to the actual compile producer.
    pub fn compile(input: Option<&[u16]>) -> Result<Arc<Self>, (bool, CallbackFailure)> {
        let input = input.ok_or_else(|| (false, native_throwable_sdk::null_pointer_failure()))?;
        let length = i32::try_from(input.len()).map_err(|error| (false, CallbackFailure::new(error)))?;
        let (mut code, mut offset) = (0, -1);
        let raw = unsafe { super::native_icu_pattern_compile(input.as_ptr(), length, 0,
            &mut code, &mut offset) };
        let peer = match NonNull::new(raw) {
            Some(peer) => super::Pattern(peer),
            None => return Err((true, super::syntax_failure(input, code, offset))),
        };
        Ok(Arc::new(Self { peer, _source: input.to_vec() }))
    }
    /// Creates a Matcher retaining this same Pattern and its own immutable UTF-16 input.
    pub fn matcher(self: &Arc<Self>, input: Option<&[u16]>) -> Result<Arc<Matcher>, CallbackFailure> {
        // Matcher.usePattern: native peer first, then group array; reset(input) evaluates
        // input.length before the private reset's body. Null therefore throws the real NPE.
        let (mut code, mut kind) = (0, 0);
        let peer = NonNull::new(unsafe { native_icu_matcher_create(self.peer.0.as_ptr(),
            &mut code, &mut kind) }).map(MatcherPeer)
            .ok_or_else(|| super::matcher_failure(code, 1, kind))?;
        let group_count = unsafe { native_icu_matcher_group_count(peer.0.as_ptr()) };
        let groups = vec![0; ((group_count + 1) * 2) as usize];
        let input = input.ok_or_else(native_throwable_sdk::null_pointer_failure)?.to_vec();
        let length = i32::try_from(input.len()).map_err(CallbackFailure::new)?;
        if !unsafe { native_icu_matcher_set_input(peer.0.as_ptr(), input.as_ptr(), length,
            &mut code, &mut kind) } {
            // UText can already borrow input on failure. Destroy the peer BEFORE that
            // Rust backing is released, keeping the original Pattern root live as well.
            drop(peer);
            return Err(super::matcher_failure(code, 2, kind));
        }
        let input = Arc::new(input);
        Ok(Arc::new(Matcher(Mutex::new(MatcherState { peer, _pattern: self.clone(),
            peer_input: input.clone(), input, groups, found: false, mod_count: 2, append_pos:0 }))))
    }
}
// API: M:java.util.regex.Pattern#compile(String)
unsafe extern "C" fn retain_pattern(data: *const c_void) { Arc::<Pattern>::increment_strong_count(data.cast()); }
// API: M:java.util.regex.Pattern#compile(String)
unsafe extern "C" fn release_pattern(data: *const c_void) { Arc::<Pattern>::decrement_strong_count(data.cast()); }
// API: M:java.util.regex.Pattern#matcher(CharSequence)
unsafe extern "C" fn retain_matcher(data: *const c_void) { Arc::<Matcher>::increment_strong_count(data.cast()); }
// API: M:java.util.regex.Pattern#matcher(CharSequence)
unsafe extern "C" fn release_matcher(data: *const c_void) { Arc::<Matcher>::decrement_strong_count(data.cast()); }
// API: M:java.util.regex.Pattern#matcher(CharSequence)
unsafe extern "C" fn matcher(data: *const c_void, input: abi::Text, output: *mut abi::Matcher)
    -> *mut c_void {
    Arc::<Pattern>::increment_strong_count(data.cast());
    let pattern = Arc::<Pattern>::from_raw(data.cast());
    match pattern.matcher(text(input)) {
        Ok(value) => {
            output.write(abi::Matcher {
                object: abi::Object { data: Arc::into_raw(value).cast(),
                    retain: retain_matcher, release: release_matcher },
                matches, find, group, replace_all,
            });
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}
// API: M:java.util.regex.Matcher#matches()
unsafe extern "C" fn matches(data: *const c_void, output: *mut bool) -> *mut c_void {
    output.write((*data.cast::<Matcher>()).matches());
    std::ptr::null_mut()
}
// API: M:java.util.regex.Matcher#find()
unsafe extern "C" fn find(data: *const c_void, output: *mut bool) -> *mut c_void {
    output.write((*data.cast::<Matcher>()).next_match());
    std::ptr::null_mut()
}
// API: M:java.util.regex.Matcher#group(int)
unsafe extern "C" fn group(data: *const c_void, group: i32, output: *mut c_void,
    receive: abi::TextReceiver) -> *mut c_void {
    let result = (*data.cast::<Matcher>()).group(group);
    match result {
        Ok(value) => {
            let value = value.as_ref().map_or(abi::Text { data: std::ptr::null(), length: 0 },
                |value| abi::Text { data: value.as_ptr(), length: value.len() });
            receive(output, value);
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}

// These failures carry only state facts out of the short private field guard.
enum CaptureError{NoMatch,NoGroup(i32)}
fn capture_failure(error:CaptureError)->CallbackFailure{
    match error{
        CaptureError::NoMatch=>native_throwable_sdk::illegal_state_message(
            Some(&"No successful match so far".to_utf16_vec())),
        CaptureError::NoGroup(group)=>native_throwable_sdk::index_out_of_bounds_message(
            Some(&format!("No group {group}").to_utf16_vec())),
    }
}
fn builder_failure(error:BuilderError)->CallbackFailure{
    match error{
        BuilderError::Allocation(message)=>native_throwable_sdk::out_of_memory_message(
            message.as_ref().map(|text|text.to_utf16_vec()).as_deref()),
        BuilderError::StringBounds(message)=>native_throwable_sdk::string_index_out_of_bounds_message(
            Some(&message.to_utf16_vec())),
        BuilderError::Bounds(message)=>native_throwable_sdk::index_out_of_bounds_message(
            Some(&message.to_utf16_vec())),
        BuilderError::NegativeSize(size)=>native_throwable_sdk::negative_array_size_message(
            Some(&size.to_string().to_utf16_vec())),
        BuilderError::ArrayBounds{length,index}=>native_throwable_sdk::array_index_out_of_bounds_message(
            Some(&format!("length={length}; index={index}").to_utf16_vec())),
    }
}
fn append_failure(error:AppendError<CallbackFailure>)->CallbackFailure{
    match error{AppendError::Carrier(error)=>builder_failure(error),AppendError::Callback(error)=>error}
}
fn append_input(builder:&StringBuilder,input:&[u16],range:[i32;2])->Result<(),CallbackFailure>{
    builder.append_sequence(range,||Ok(input.len() as i32),|index|Ok(input[index as usize]))
        .map_err(append_failure)
}
fn original_substring(input:&[u16],range:[i32;2])->Result<Vec<u16>,CallbackFailure>{
    if range[0]<0||range[1]>input.len() as i32||range[0]>range[1]{
        return Err(native_throwable_sdk::string_index_out_of_bounds_message(Some(
            &format!("begin {}, end {}, length {}",range[0],range[1],input.len()).to_utf16_vec())));
    }
    let mut value=Vec::new();
    value.try_reserve_exact((range[1]-range[0]) as usize).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
    value.extend_from_slice(&input[range[0] as usize..range[1] as usize]);Ok(value)
}
fn unpaired_replacement()->CallbackFailure{
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
        "Unpaired: Matcher replacement syntax other than selected Utilities $1"))
}
fn strict_replacement()->Result<bool,CallbackFailure>{
    #[cfg(target_os="android")]
    {
        // SAME core-libart VMRuntime field and SAME installed Compatibility
        // delegate/report side effect. Never substitute targetSdk/Build or
        // statically instantiate another lazy VMRuntime field here.
        Ok(native_core_libart::native_vm_runtime_sdk_version::sdk_version()>=34
            &&native_compatibility_client::is_change_enabled(247079863))
    }
    #[cfg(not(target_os="android"))]
    {
        // This Android API path has no host VMRuntime field issuer. Existing
        // Pattern compile/find/group host paths remain unchanged.
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "Unpaired: host VMRuntime SDK-version issuer for Matcher replacement")))
    }
}
impl Matcher{
    /// Original reset(CharSequence): evaluate length before entering reset, publish the new
    /// input before setInput, and clear match/append state only after native reset succeeds.
    /// The same peer and group allocation survive reset. A failed UText rebind can still borrow
    /// the preceding input, so both its backing and the newly published input stay owned.
    pub fn reset_input(&self, input: Option<&[u16]>) -> Result<(), CallbackFailure> {
        let input = input.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let length = i32::try_from(input.len()).map_err(CallbackFailure::new)?;
        let input = Arc::new(input.to_vec());
        let outcome = {
            let mut state = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.input = input;
            let (mut code, mut kind) = (0, 0);
            if !unsafe { native_icu_matcher_set_input(state.peer.0.as_ptr(),
                state.input.as_ptr(), length, &mut code, &mut kind) } {
                Err((code, kind))
            } else {
                state.peer_input = state.input.clone();
                state.found = false;
                state.append_pos = 0;
                state.mod_count = state.mod_count.wrapping_add(1);
                Ok(())
            }
        };
        outcome.map_err(|(code, kind)| super::matcher_failure(code, 2, kind))
    }
    /// Same native groupCount operation, independent of whether a match succeeded.
    pub fn group_count(&self) -> i32 {
        let state = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        unsafe { native_icu_matcher_group_count(state.peer.0.as_ptr()) }
    }
    /// Original full match, committing the same groups and match state as the SDK path.
    pub fn matches(&self) -> bool {
        let mut state = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let peer = state.peer.0.as_ptr();
        let matched = unsafe { native_icu_matcher_matches(peer, state.groups.as_mut_ptr()) };
        state.found = matched;
        state.mod_count = state.mod_count.wrapping_add(1);
        matched
    }
    /// Original find operation on this same Matcher; no copy of its mutable state.
    pub fn find(&self) -> bool { self.next_match() }
    /// Original group(int): ensureMatch precedes the index check; an unmatched group is null.
    pub fn group(&self, group: i32) -> Result<Option<Vec<u16>>, CallbackFailure> {
        let (input, range) = self.capture(group).map_err(capture_failure)?;
        if range[0] == -1 || range[1] == -1 { Ok(None) }
        else { original_substring(&input, range).map(Some) }
    }

    fn capture(&self,group:i32)->Result<(Arc<Vec<u16>>,[i32;2]),CaptureError>{
        let state=self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !state.found{return Err(CaptureError::NoMatch);}
        if group<0||group>state.groups.len() as i32/2-1{return Err(CaptureError::NoGroup(group));}
        Ok((state.input.clone(),[state.groups[group as usize*2],state.groups[group as usize*2+1]]))
    }
    fn ensure_match(&self)->Result<(),CallbackFailure>{
        let found=self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).found;
        if found{Ok(())}else{Err(capture_failure(CaptureError::NoMatch))}
    }
    fn reset(&self)->Result<(),CallbackFailure>{
        let outcome={
            let mut state=self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let (mut code,mut kind)=(0,0);
            if !unsafe{native_icu_matcher_set_input(state.peer.0.as_ptr(),state.input.as_ptr(),
                state.input.len() as i32,&mut code,&mut kind)}{Err((code,kind))}
            else{
                state.peer_input=state.input.clone();
                state.found=false;state.append_pos=0;
                // Private reset's increment, then public reset()'s increment.
                state.mod_count=state.mod_count.wrapping_add(1);
                state.mod_count=state.mod_count.wrapping_add(1);Ok(())
            }
        };
        outcome.map_err(|(code,kind)|super::matcher_failure(code,2,kind))
    }
    fn next_match(&self)->bool{
        let mut state=self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let peer=state.peer.0.as_ptr();
        let matched=unsafe{native_icu_matcher_find(peer,state.groups.as_mut_ptr())};
        state.found=matched;state.mod_count=state.mod_count.wrapping_add(1);matched
    }
    fn append_replacement(&self,builder:&StringBuilder,replacement:Option<&[u16]>)->Result<(),CallbackFailure>{
        self.ensure_match()?;
        let expanded=StringBuilder::new().map_err(builder_failure)?;
        // Original appendReplacementInternal reads this selection BEFORE its
        // replacement helper dereferences replacement. Even "$1" must report.
        let strict=strict_replacement()?;
        let replacement=replacement.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if replacement!=[36,49]{return Err(unpaired_replacement());}
        if strict{
            // appendExpandedReplacement: '$', numeric group1, start/end(-1)
            // then append original text as CharSequence. No group String copy.
            let (input,range)=self.capture(1).map_err(capture_failure)?;
            if range[0]!=-1&&range[1]!=-1{append_input(&expanded,&input,range)?;}
        }else{
            // appendEvaluated: dollar=true, digit1, group(1); unmatched null
            // appends nothing. A matched group is its original substring String.
            let (input,range)=self.capture(1).map_err(capture_failure)?;
            if range[0]!=-1&&range[1]!=-1{
                let group=original_substring(&input,range)?;
                expanded.append_utf16(Some(&group)).map_err(builder_failure)?;
            }
        }
        let (input,range)=self.capture(0).map_err(capture_failure)?;
        let append_pos=self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).append_pos;
        append_input(builder,&input,[append_pos,range[0]])?;
        builder.append_sequence([0,expanded.len()],||Ok(expanded.len()),
            |index|expanded.char_at(index).map_err(builder_failure)).map_err(append_failure)?;
        // end() is evaluated only after both appends have succeeded.
        let (_,range)=self.capture(0).map_err(capture_failure)?;
        let mut state=self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.append_pos=range[1];state.mod_count=state.mod_count.wrapping_add(1);Ok(())
    }
    fn replace_all(&self,replacement:Option<&[u16]>)->Result<Arc<Vec<u16>>,CallbackFailure>{
        self.reset()?;
        if !self.next_match(){
            // Original text.toString(), before any builder/replacement null read.
            return Ok(self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).input.clone());
        }
        let builder=StringBuilder::new().map_err(builder_failure)?;
        loop{
            self.append_replacement(&builder,replacement)?;
            if !self.next_match(){break;}
        }
        let (input,append_pos)={
            let state=self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (state.input.clone(),state.append_pos)
        };
        // Original appendTail tests appendPos<to before creating its substring.
        if append_pos<input.len() as i32{
            let tail=original_substring(&input,[append_pos,input.len() as i32])?;
            builder.append_utf16(Some(&tail)).map_err(builder_failure)?;
        }
        builder.string_value().map_err(builder_failure)
    }
}
// API: M:java.util.regex.Matcher#replaceAll(String)
unsafe extern "C" fn replace_all(data:*const c_void,replacement:abi::Text,
    output:*mut c_void,receive:abi::FallibleTextReceiver)->*mut c_void{
    let result=(||{
        let value=(*data.cast::<Matcher>()).replace_all(text(replacement))?;
        let failure=receive(output,abi::Text{data:value.as_ptr(),length:value.len()});
        if failure.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(failure))}
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original flags-zero Pattern.compile(String), returning one owned Pattern instance.
///
/// # Safety
/// The nullable String is borrowed for the call. Output and syntax tag are writable.
/// Success transfers one Pattern lease; failure transfers the original CF and no Pattern.
// API: M:java.util.regex.Pattern#compile(String)
#[no_mangle]
pub unsafe extern "C" fn native_regex_compile_sdk(input: abi::Text, output: *mut abi::Pattern,
    pattern_syntax: *mut bool) -> *mut c_void {
    match Pattern::compile(text(input)) {
        Ok(value) => {
            output.write(abi::Pattern {
                object: abi::Object { data: Arc::into_raw(value).cast(),
                    retain: retain_pattern, release: release_pattern }, matcher,
            });
            std::ptr::null_mut()
        }
        Err((syntax, failure)) => { pattern_syntax.write(syntax); failure.into_owned_handle() }
    }
}
