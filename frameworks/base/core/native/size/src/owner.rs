// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/Size.java
//   Copyright (C) 2013 The Android Open Source Project

//! frameworks/base/core/java/android/util/Size.java; original Framework owner.

#[cfg(not(native_framework_libcore))]
extern crate self as native_size_owner;

/// Original immutable SizeF and its Parcelable creator in the same android.util owner.
pub mod size_f;
#[cfg(native_framework_libcore)]
use crate::native_integer;
#[cfg(not(native_framework_libcore))]
use native_integer_client as native_integer;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use crate::native_size_sdk::SizeLoan;
use std::{ffi::c_void, sync::Arc};
/// Immutable original two-int value; no reference fields or GC dependencies.
#[derive(Clone,Copy,PartialEq,Eq)]
pub struct Size {
    width: i32,
    height: i32,
}
impl Size{
    /// Original constructor stores both signed values without range checks.
    pub fn new(width:i32,height:i32)->Self{Self{width,height}}
    /// Original getWidth.
    pub fn width(&self)->i32{self.width}
    /// Original getHeight.
    pub fn height(&self)->i32{self.height}
    /// Original value equality; None includes a non-Size argument after type dispatch.
    pub fn equals(&self,other:Option<&Self>)->bool{other.is_some_and(|other|self==other)}
    /// Original signed-int rotation/XOR, including negative dimensions.
    pub fn hash_code(&self)->i32{self.height^self.width.rotate_left(16)}
    /// Original decimal WxH, returned without a UTF-8 round trip.
    pub fn to_string_native(&self)->Result<Vec<u16>,CallbackFailure>{
        let mut out=Vec::new();out.try_reserve_exact(23)
            .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        append_int(&mut out,self.width);out.push(120);append_int(&mut out,self.height);Ok(out)
    }
}
fn append_int(out:&mut Vec<u16>,value:i32){
    let mut digits=[0u16;11];let mut cursor=digits.len();let mut magnitude=value.unsigned_abs();
    loop{cursor-=1;digits[cursor]=48+(magnitude%10)as u16;magnitude/=10;if magnitude==0{break}}
    if value<0{cursor-=1;digits[cursor]=45}out.extend_from_slice(&digits[cursor..]);
}
fn invalid(input: &[u16]) -> CallbackFailure {
    let mut message: Vec<_> = "Invalid Size: \"".to_utf16_vec();
    message.extend_from_slice(input);
    message.push(u16::from(b'"'));
    native_throwable_sdk::number_format_message(Some(&message))
}
fn parse(input: Option<&[u16]>) -> Result<Arc<Size>, CallbackFailure> {
    let input = input.ok_or_else(|| {
        native_throwable_sdk::null_pointer_message(Some(
            &"string must not be null".to_utf16_vec(),
        ))
    })?;
    // '*' has priority, even when an 'x' occurs earlier in the original string.
    let separator = input
        .iter()
        .position(|value| *value == u16::from(b'*'))
        .or_else(|| input.iter().position(|value| *value == u16::from(b'x')))
        .ok_or_else(|| invalid(input))?;
    let result: Result<Arc<Size>, CallbackFailure> = (|| {
        let width = native_integer::parse_int(Some(&input[..separator]))?;
        let height = native_integer::parse_int(Some(&input[separator + 1..]))?;
        Ok(Arc::new(Size::new(width,height)))
    })();
    match result {
        Err(failure)
            if native_throwable_sdk::has_catch_membership(
                &failure,
                native_throwable_sdk::CatchMembership::NumberFormat,
            ) =>
        {
            Err(invalid(input))
        }
        result => result,
    }
}
fn loan(object: Arc<Size>) -> SizeLoan {
    SizeLoan {
        object: unsafe { Reference::from_raw_parts(
            Arc::into_raw(object).cast(),
            retain,
            release,
        ) },
        width,
        height,
    }
}
// API: M:android.util.Size#parseSize(String)
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Size>());
}
// API: M:android.util.Size#parseSize(String)
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Size>()));
}
// API: M:android.util.Size#getWidth()
unsafe extern "C" fn width(data: *const c_void) -> i32 {
    (*data.cast::<Size>()).width
}
// API: M:android.util.Size#getHeight()
unsafe extern "C" fn height(data: *const c_void) -> i32 {
    (*data.cast::<Size>()).height
}
/// Original static parseSize; only Integer.parseInt NumberFormat enters invalidSize.
/// # Safety
/// Nullable UTF-16 view is live synchronously; output is aligned and writable on success.
// API: M:android.util.Size#parseSize(String)
#[no_mangle]
pub unsafe extern "C" fn native_size_sdk_parse(
    input: *const u16,
    length: usize,
    present: bool,
    output: *mut SizeLoan,
) -> *mut c_void {
    let input = if !present {
        None
    } else {
        Some(if length == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(input, length)
        })
    };
    match parse(input) {
        Ok(value) => {
            output.write(loan(value));
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}
/// # Safety
/// Output is exclusive and receives the original same-owner object reference.
// API: C:android.util.Size#<init>(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_size_sdk_new(width:i32,height:i32,output:*mut SizeLoan){
    output.write(loan(Arc::new(Size::new(width,height))));
}
/// # Safety
/// Both nonnull inputs are live Size objects issued by this same owner.
// API: M:java.lang.Object#equals(Object)
#[no_mangle]
pub unsafe extern "C" fn native_size_sdk_equals(left:*const c_void,right:*const c_void)->bool{
    (*left.cast::<Size>()).equals(right.cast::<Size>().as_ref())
}
/// # Safety
/// Input is a retained Size issued by this same owner.
// API: M:java.lang.Object#hashCode()
#[no_mangle]
pub unsafe extern "C" fn native_size_sdk_hash_code(object:*const c_void)->i32{
    (*object.cast::<Size>()).hash_code()
}
/// # Safety
/// The same-owner Size and synchronous UTF-16 output callback stay valid through return.
// API: M:java.lang.Object#toString()
#[no_mangle]
pub unsafe extern "C" fn native_size_sdk_to_string(object:*const c_void,context:*mut c_void,
    emit:unsafe extern "C" fn(*mut c_void,*const u16,usize)->bool)->*mut c_void{
    let result=(||{
        let text=(*object.cast::<Size>()).to_string_native()?;
        if !emit(context,text.as_ptr(),text.len()){return Err(native_throwable_sdk::out_of_memory_failure())}
        Ok(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
