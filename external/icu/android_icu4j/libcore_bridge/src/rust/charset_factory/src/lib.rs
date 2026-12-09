/* Copyright (C) 2020 The Android Open Source Project
 * Copyright (C) 1996-2006, International Business Machines Corporation and others.
 * All Rights Reserved. See CharsetFactory.java, NativeConverter and ICU licenses. */
//! NativeConverter.charsetForName metadata. No Charset cache, provider fallback or coder cache
//! is owned here; the original Charset constructor still validates the returned names.
#![allow(missing_docs)]
use std::{collections::TryReserveError, ffi::{c_char, c_void, CStr}};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct IcuFailure {
    pub code: i32,
    /// 1 openStandardNames, 2 StringEnumeration::count, 3 StringEnumeration::snext.
    pub stage: i32,
    /// Same original IcuUtilities declaration, selected by the C++ operation.
    pub declaration: native_icu_charset_encoder_abi::IcuFailure,
}
impl Default for IcuFailure {
    fn default() -> Self { Self { code:0,stage:0,
        declaration:native_icu_charset_encoder_abi::IcuFailure::success() } }
}
impl std::fmt::Debug for IcuFailure {
    fn fmt(&self, out:&mut std::fmt::Formatter<'_>)->std::fmt::Result {
        out.debug_struct("IcuFailure").field("code",&self.code).field("stage",&self.stage).finish()
    }
}
#[derive(Default)]
pub struct Metadata {
    /// Original NewStringUTF input bytes, not unchecked Rust UTF-8 strings.
    pub java_name: Vec<u8>,
    pub aliases: Vec<Vec<u8>>,
    pub icu_name: Vec<u8>,
}
#[derive(Debug)]
pub enum LookupError {
    Icu(IcuFailure),
    Allocation(TryReserveError),
}
extern "C" {
    fn native_charset_converter_lookup(name: *const c_char,
        receive: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize) -> bool,
        context: *mut c_void, failure: *mut IcuFailure) -> i32;
}
#[derive(Default)]
struct ResultBuilder { metadata: Metadata, allocation: Option<TryReserveError> }
unsafe extern "C" fn receive(context: *mut c_void, kind: i32,
    bytes: *const u8, length: usize) -> bool {
    let builder = &mut *context.cast::<ResultBuilder>();
    let result = (|| {
        let mut value = Vec::new();
        value.try_reserve_exact(length)?;
        value.extend_from_slice(std::slice::from_raw_parts(bytes, length));
        match kind {
            0 => builder.metadata.java_name = value,
            1 => {
                builder.metadata.aliases.try_reserve(1)?;
                builder.metadata.aliases.push(value);
            }
            2 => builder.metadata.icu_name = value,
            _ => unreachable!("NativeConverter field kind"),
        }
        Ok(())
    })();
    match result {
        Ok(()) => true,
        Err(error) => { builder.allocation = Some(error); false }
    }
}
/// name is the original ScopedUtfChars input, including modified UTF-8 when applicable.
/// None means the original ICU factory found no supported charset, not final Charset.forName
/// failure: its provider/boot gate and name validation remain the libcore caller's responsibility.
pub fn lookup(name: &CStr) -> Result<Option<Metadata>, LookupError> {
    let mut builder = ResultBuilder::default();
    let mut failure = IcuFailure::default();
    let status = unsafe { native_charset_converter_lookup(name.as_ptr(), receive,
        (&mut builder as *mut ResultBuilder).cast(), &mut failure) };
    match status {
        0 => Ok(None),
        1 => Ok(Some(builder.metadata)),
        -1 => Err(LookupError::Icu(failure)),
        -2 => Err(LookupError::Allocation(builder.allocation.expect("callback allocation failure"))),
        _ => unreachable!("NativeConverter lookup status"),
    }
}
