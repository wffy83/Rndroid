// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless original IDisplayWindowInsetsController class and callback loans.
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_display_window_insets_sdk;
#[cfg(not(native_framework_libcore))]
extern crate native_insets_source_control_sdk;

use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
/// Same immutable subclass and original five oneway override operations.
#[repr(C)]
#[derive(Clone)]
pub struct Callbacks {
    /// Actual APP subclass object; its enclosing component edge is inward.
    pub object: Reference,
    /// Immutable actual declaration bytes, kept live by object/source.
    pub class_name: *const u8,
    /// Byte length of the declaration.
    pub class_name_length: usize,
    /// Outward virtual invocation/peer lease of the SAME PerDisplay and enclosing
    /// controller. The resident Stub backedge alone stays inward and weak.
    pub root: unsafe extern "C" fn(*const c_void, *mut Reference) -> *mut c_void,
    /// Original nullable ComponentName object loan and requested visible types.
    pub focused: unsafe extern "C" fn(*const c_void, *const Reference, i32) -> *mut c_void,
    /// Original nullable SAME InsetsState allocation, not a snapshot.
    pub changed: unsafe extern "C" fn(*const c_void, *const Reference) -> *mut c_void,
    /// Original nullable SAME state and control array, retained by the recipient.
    pub control_changed: unsafe extern "C" fn(*const c_void, *const Reference, *const ControlArrayLoan) -> *mut c_void,
    /// Original show types/fromIme/nullable same ImeTracker.Token.
    pub show: unsafe extern "C" fn(*const c_void, i32, bool, *const Reference) -> *mut c_void,
    /// Original hide types/fromIme/nullable same ImeTracker.Token.
    pub hide: unsafe extern "C" fn(*const c_void, i32, bool, *const Reference) -> *mut c_void,
}
// Constructor contract protects class/operations through original source metadata.
unsafe impl Send for Callbacks {}
unsafe impl Sync for Callbacks {}
/// Same Frame class object, with no APP Binder/Parcel or implementation state.
#[derive(Clone)]
pub struct Controller(SharedReference);
impl Controller {
    /// Original generated Stub superclass at PerDisplay field initialization.
    /// # Safety
    /// The callback metadata and all operations are same-version immutable APP
    /// code; object/source keep them valid through every final foreign release.
    pub unsafe fn new(callbacks: Callbacks, source: &SourceBinding) -> Result<Self, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_display_window_insets_sdk_new(&callbacks, source, output.as_mut_ptr()) };
        if failure.is_null() { Ok(Self(unsafe { SharedReference::from_owned(output.assume_init()) })) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Same class identity at original IWindowManager setter/asBinder demand.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
}
/// Original ComponentName object, opaque to the selected no-listener branches.
#[derive(Clone)]
pub struct Component(SharedReference);
impl Component {
    /// Retain the same immutable local object or remote CREATOR result.
    /// # Safety
    /// value is a live same-version Reference through clone/release callbacks.
    pub unsafe fn from_borrowed_reference(value: &Reference) -> Self { Self(SharedReference::from_owned(value.clone())) }
    /// Same object reference for a reached original callback.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
}
/// Same original nullable control-array loan, opaque to unselected readers.
#[repr(C)]
#[derive(Clone)]
pub struct ControlArrayLoan {
    /// Same mutable fixed-length array owner, retained without copying its elements.
    pub object: SharedReference,
    /// Original immutable Java-array length, not an early element snapshot.
    pub length: usize,
    /// Original reached array element read; success transfers an actual nullable
    /// InsetsSourceControl reference. The issuing Frame owner alone reads storage.
    pub element: unsafe extern "C" fn(*const Reference, usize, *mut Reference, *mut bool) -> *mut c_void,
}
/// Retained same-array callback argument; indexing is its original API argument
/// projection, not a new public array manager or consumer-local control owner.
#[derive(Clone)]
pub struct ControlArray(ControlArrayLoan);
impl ControlArray {
    /// Retain the exact issuing owner without casting its contents.
    /// # Safety
    /// value is a live same-version Reference through clone/release callbacks.
    pub unsafe fn from_borrowed_loan(value: &ControlArrayLoan) -> Self { Self(value.clone()) }
    /// Borrow its original owner reference for a reached consumer.
    pub fn as_reference(&self) -> &Reference { self.0.object.as_reference() }
    /// Original final array length, including zero-length arrays distinct from null.
    pub fn len(&self) -> usize { self.0.length }
    /// Original zero-length array test; nullable absence remains outside this object.
    pub fn is_empty(&self) -> bool { self.0.length == 0 }
    /// Read this same array's live element at the reached original for-loop iteration.
    pub fn element(&self, index: usize) -> Result<Option<crate::native_insets_source_control_sdk::InsetsSourceControl>, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit(); let mut present = false;
        complete(unsafe { (self.0.element)(self.as_reference(), index, output.as_mut_ptr(), &mut present) })?;
        Ok(if present { Some(unsafe { crate::native_insets_source_control_sdk::InsetsSourceControl::from_reference(&output.assume_init()) }) } else { None })
    }
}
/// Same original nullable request-tracking token, not reconstructed Binder/tag state.
#[derive(Clone)]
pub struct StatsToken(SharedReference);
impl StatsToken {
    /// Retain the same token through callback/accepted runnable/foreign release.
    /// # Safety
    /// value is a live same-version Reference through clone/release callbacks.
    pub unsafe fn from_borrowed_reference(value: &Reference) -> Self {
        Self(unsafe { SharedReference::from_owned(value.clone()) })
    }
    /// Borrow this same original token for ImeTracker's shared logging owner.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
    /// Original nullable UTF-16 Token tag, preserving null rather than substituting a label.
    pub fn tag(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        // API: M:android.view.inputmethod.ImeTracker.Token#getTag()
        unsafe extern "C" fn receive(output: *mut c_void, text: *const u16, length: usize, present: bool) {
            *output.cast::<Option<Vec<u16>>>() = if present { Some(if length == 0 { Vec::new() } else { std::slice::from_raw_parts(text, length).to_vec() }) } else { None };
        }
        let mut output = None; complete(unsafe { native_ime_tracker_sdk_token_tag(self.as_reference(), receive, (&mut output as *mut Option<Vec<u16>>).cast()) })?; Ok(output)
    }
}
/// Original forLogging class initialization precedes nullable-token progress.
pub fn on_progress(token: Option<&StatsToken>, phase: i32) -> Result<(), CallbackFailure> {
    complete(unsafe { native_ime_tracker_sdk_on_progress(
        token.map_or(std::ptr::null(), |value| value.as_reference() as *const Reference), phase) })
}
/// Original forLogging class initialization precedes nullable-token failure.
pub fn on_failed(token: Option<&StatsToken>, phase: i32) -> Result<(), CallbackFailure> {
    complete(unsafe { native_ime_tracker_sdk_on_failed(
        token.map_or(std::ptr::null(), |value| value.as_reference() as *const Reference), phase) })
}
/// Same original class flag, not a second SystemProperties read.
pub fn debug_ime_visibility() -> Result<bool, CallbackFailure> {
    let mut output = false; complete(unsafe { native_ime_tracker_sdk_debug_visibility(&mut output) })?; Ok(output)
}
/// Original nullable-token cancelled phase.
pub fn on_cancelled(token: Option<&StatsToken>, phase: i32) -> Result<(), CallbackFailure> {
    complete(unsafe { native_ime_tracker_sdk_on_cancelled(token.map_or(std::ptr::null(), |value| value.as_reference() as *const Reference), phase) })
}
/// Original nullable-token shown completion.
pub fn on_shown(token: Option<&StatsToken>) -> Result<(), CallbackFailure> {
    complete(unsafe { native_ime_tracker_sdk_on_shown(token.map_or(std::ptr::null(), |value| value.as_reference() as *const Reference)) })
}
/// Original nullable-token hidden completion.
pub fn on_hidden(token: Option<&StatsToken>) -> Result<(), CallbackFailure> {
    complete(unsafe { native_ime_tracker_sdk_on_hidden(token.map_or(std::ptr::null(), |value| value.as_reference() as *const Reference)) })
}
fn complete(value: *mut c_void) -> Result<(), CallbackFailure> {
    if value.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(value) }) }
}
extern "C" {
    fn native_ime_tracker_sdk_debug_visibility(output: *mut bool) -> *mut c_void;
    fn native_ime_tracker_sdk_on_cancelled(token: *const Reference, phase: i32) -> *mut c_void;
    fn native_ime_tracker_sdk_on_shown(token: *const Reference) -> *mut c_void;
    fn native_ime_tracker_sdk_on_hidden(token: *const Reference) -> *mut c_void;
    fn native_ime_tracker_sdk_token_tag(token: *const Reference, receive: unsafe extern "C" fn(*mut c_void, *const u16, usize, bool), output: *mut c_void) -> *mut c_void;
    fn native_display_window_insets_sdk_new(callbacks: *const Callbacks, source: *const SourceBinding,
        output: *mut Reference) -> *mut c_void;
    fn native_ime_tracker_sdk_on_progress(token: *const Reference, phase: i32) -> *mut c_void;
    fn native_ime_tracker_sdk_on_failed(token: *const Reference, phase: i32) -> *mut c_void;
}
