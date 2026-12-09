// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Finite read-only ViewCapture SDK. Complete MAIN-admitted receiver/source is
//! retained across the original MAIN/SA call; this is not general worker UI use.
use super::View;
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

/// A complete receiver lease for the original ViewCapture worker's finite reads.
#[derive(Clone)]
pub struct ViewCaptureRead(SharedReference);

impl ViewCaptureRead {
    fn receiver(&self) -> &View {
        // View is transparent over the same Reference. This borrow is private to
        // the getters admitted on the original capture path.
        unsafe { &*std::ptr::from_ref(self.0.as_reference()).cast::<View>() }
    }

    /// Declaring class name of the captured receiver.
    pub fn declaration_name(&self) -> Result<native_java_lang_string_sdk::Utf16String, CallbackFailure> {
        unsafe { self.receiver().declaration_name() }
    }
    /// Original object identity hash, used to match a prior capture frame.
    pub fn identity_hash_code(&self) -> Result<i32, CallbackFailure> {
        self.receiver().identity_hash_code()
    }
    /// Current resource ID of this View.
    pub fn id(&self) -> Result<i32, CallbackFailure> { self.receiver().id() }
    /// Live left, top, right and bottom fields.
    pub fn bounds(&self) -> Result<[i32; 4], CallbackFailure> { self.receiver().bounds() }
    /// Live horizontal and vertical scroll offsets.
    pub fn scroll(&self) -> Result<[i32; 2], CallbackFailure> { self.receiver().scroll() }
    /// Live horizontal RenderNode translation.
    pub fn translation_x(&self) -> Result<f32, CallbackFailure> {
        self.receiver().translation_x()
    }
    /// Live vertical RenderNode translation.
    pub fn translation_y(&self) -> Result<f32, CallbackFailure> {
        self.receiver().translation_y()
    }
    /// Live horizontal RenderNode scale.
    pub fn scale_x(&self) -> Result<f32, CallbackFailure> { self.receiver().scale_x() }
    /// Live vertical RenderNode scale.
    pub fn scale_y(&self) -> Result<f32, CallbackFailure> { self.receiver().scale_y() }
    /// Live opacity of this View.
    pub fn alpha(&self) -> Result<f32, CallbackFailure> { self.receiver().alpha() }
    /// Live RenderNode elevation for the current capture.
    pub fn elevation(&self) -> Result<f32, CallbackFailure> { unsafe { self.receiver().elevation() } }
    /// Live Android visibility value of this View.
    pub fn visibility(&self) -> Result<i32, CallbackFailure> { self.receiver().visibility() }
    /// Live drawing-suppression flag.
    pub fn will_not_draw(&self) -> Result<bool, CallbackFailure> {
        unsafe { self.receiver().will_not_draw() }
    }
}

impl View<'_> {
    /// Retains this receiver for the original ViewCapture worker's read sequence.
    /// # Safety
    /// The caller holds the complete ViewCapture receiver on its hierarchy thread
    /// and keeps the existing ViewCapture source alive through the worker callback.
    pub unsafe fn capture_read(&self) -> ViewCaptureRead {
        ViewCaptureRead(unsafe { SharedReference::from_owned(self.as_reference().clone()) })
    }

    /// Immutable actual declaration name for the original capture record.
    /// # Safety
    /// Same complete original MAIN read or admitted ViewCapture SA receiver.
    pub unsafe fn declaration_name(&self)
        -> Result<native_java_lang_string_sdk::Utf16String, CallbackFailure> {
        extern "C" {
            fn native_view_sdk_declaration_name(input: *const Reference,
                output: *mut native_java_lang_string_sdk::Utf16String) -> *mut c_void;
        }
        const _: super::class_abi::DeclarationNameApi = native_view_sdk_declaration_name;
        let mut output = std::mem::MaybeUninit::uninit();
        check(native_view_sdk_declaration_name(self.as_reference(), output.as_mut_ptr()))?;
        Ok(output.assume_init())
    }
    /// # Safety
    /// Same complete original MAIN read or admitted ViewCapture SA receiver.
    pub unsafe fn private_flags(&self)->Result<i32,CallbackFailure>{
        extern "C"{fn native_view_sdk_private_flags(input:*const Reference,output:*mut i32)->*mut c_void;}
        let mut output=0;check(native_view_sdk_private_flags(self.as_reference(),&mut output))?;Ok(output)
    }
    /// # Safety
    /// Original live HWUI staging read on the hierarchy owner or finite SA
    /// capture path; no setter/APP virtual invocation is authorized.
    pub unsafe fn elevation(&self)->Result<f32,CallbackFailure>{
        extern "C"{fn native_view_sdk_elevation(input:*const Reference,output:*mut f32)->*mut c_void;}
        let mut output=0.;check(native_view_sdk_elevation(self.as_reference(),&mut output))?;Ok(output)
    }
    /// # Safety
    /// Same complete finite original read lease as private_flags.
    pub unsafe fn will_not_draw(&self)->Result<bool,CallbackFailure>{
        extern "C"{fn native_view_sdk_will_not_draw(input:*const Reference,output:*mut bool)->*mut c_void;}
        let mut output=false;check(native_view_sdk_will_not_draw(self.as_reference(),&mut output))?;Ok(output)
    }
}
unsafe fn check(error:*mut c_void)->Result<(),CallbackFailure>{
    if error.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(error))}
}
