// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/util/BitUtils.java
//   Copyright (C) 2017 The Android Open Source Project

//! frameworks/base/core/java/com/android/internal/util/BitUtils.java.
//! All methods are stateless; ByteBuffer calls use the original CoreOj owner.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use native_core_oj::native_direct_buffer::ByteBufferAccess;
use native_handler_runtime::CallbackFailure;
use native_utf16::EncodeUtf16;

/// Original maskedEquals(long,long,long).
pub fn masked_equals_long(a: i64, b: i64, mask: i64) -> bool { a & mask == b & mask }
/// Original maskedEquals(byte,byte,byte), including sign-extended byte operands.
pub fn masked_equals_byte(a: i8, b: i8, mask: i8) -> bool { a & mask == b & mask }
/// Nullable arrays; size checks keep their original order and messages.
pub fn masked_equals_bytes(a: Option<&[u8]>, b: Option<&[u8]>, mask: Option<&[u8]>)
    -> Result<bool, CallbackFailure> {
    let (a,b) = match (a,b) { (None,None) => return Ok(true), (Some(a),Some(b)) => (a,b), _ => return Ok(false) };
    if a.len()!=b.len() { return Err(native_throwable_sdk::illegal_argument_message(
        Some(&"Inputs must be of same size".to_utf16_vec()))); }
    let Some(mask)=mask else { return Ok(a==b); };
    if a.len()!=mask.len() { return Err(native_throwable_sdk::illegal_argument_message(
        Some(&"Mask must be of same size as inputs".to_utf16_vec()))); }
    Ok(a.iter().zip(b).zip(mask).all(|((&a,&b),&m)|a&m==b&m))
}
/// UUID values are the original (most-significant, least-significant) words.
pub fn masked_equals_uuid(a: Option<(i64,i64)>, b: Option<(i64,i64)>, mask: Option<(i64,i64)>)
    -> Result<bool,CallbackFailure> {
    let Some(mask)=mask else {return Ok(a==b);};
    let a=a.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let b=b.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    Ok(masked_equals_long(a.1,b.1,mask.1)&&masked_equals_long(a.0,b.0,mask.0))
}
/// Ascending set-bit positions, with Java's unsigned long shift.
pub fn unpack_bits(mut value:i64)->Result<Vec<i32>,CallbackFailure>{
    let mut out=Vec::new();out.try_reserve_exact(value.count_ones() as usize)
        .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
    let mut pos=0;
    while value!=0 {if value&1!=0 {out.push(pos);}value=((value as u64)>>1)as i64;pos+=1;}
    Ok(out)
}
/// Original Java shift-distance masking, including negative and >63 positions.
pub fn pack_bits(bits:Option<&[i32]>)->Result<i64,CallbackFailure>{
    let bits=bits.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    Ok(bits.iter().fold(0i64,|value,&bit|value|1i64.wrapping_shl(bit as u32)))
}
/// Zero-extends an original signed byte.
pub fn uint8(value:i8)->i32{i32::from(value as u8)}
/// Zero-extends an original signed short.
pub fn uint16(value:i16)->i32{i32::from(value as u16)}
/// Composes high and low bytes in the original order.
pub fn uint16_bytes(high:i8,low:i8)->i32{(uint8(high)<<8)|uint8(low)}
/// Zero-extends an original signed int.
pub fn uint32(value:i32)->i64{i64::from(value as u32)}
/// Reads the first four bytes in big endian order; trailing bytes are ignored.
pub fn bytes_to_be_int(bytes:Option<&[u8]>)->Result<i32,CallbackFailure>{
    let bytes=bytes.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let mut value=0u32;
    for i in 0..4 {value=(value<<8)|u32::from(*bytes.get(i).ok_or_else(||native_throwable_sdk::array_index_out_of_bounds(i as i32))?);}
    Ok(value as i32)
}
/// Reverses the original big endian int, preserving its array/null error order.
pub fn bytes_to_le_int(bytes:Option<&[u8]>)->Result<i32,CallbackFailure>{bytes_to_be_int(bytes).map(i32::swap_bytes)}
fn from_core<T>(value:Result<T,native_core_oj::native_throwable_sdk::ConstructorResult>)->Result<T,CallbackFailure>{
    value.map_err(|failure|unsafe{native_throwable_sdk::constructor_failure(failure)})
}
/// Original unsigned absolute byte read, without moving the buffer position.
pub fn get_uint8<B:ByteBufferAccess+?Sized>(buffer:Option<&B>,position:i32)->Result<i32,CallbackFailure>{
    from_core(buffer.ok_or_else(native_throwable_sdk::null_pointer_failure)?.get_uint8(position))
}
/// Original unsigned absolute short read, using the buffer's own byte order.
pub fn get_uint16<B:ByteBufferAccess+?Sized>(buffer:Option<&B>,position:i32)->Result<i32,CallbackFailure>{
    from_core(buffer.ok_or_else(native_throwable_sdk::null_pointer_failure)?.get_uint16(position))
}
/// Original unsigned absolute int read, using the buffer's own byte order.
pub fn get_uint32<B:ByteBufferAccess+?Sized>(buffer:Option<&B>,position:i32)->Result<i64,CallbackFailure>{
    from_core(buffer.ok_or_else(native_throwable_sdk::null_pointer_failure)?.get_uint32(position))
}
/// Saves position, sets the destination, writes, then restores only on success.
/// A put failure keeps the new position/mark state, as the original does.
/// # Safety
/// Holds the original buffer's exclusive writable-array/storage loan through put.
pub unsafe fn put<B:ByteBufferAccess+?Sized>(buffer:Option<&B>,position:i32,bytes:Option<&[u8]>)->Result<(),CallbackFailure>{
    let buffer=buffer.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let original=buffer.position();from_core(buffer.set_position(position))?;
    let bytes=bytes.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    from_core(buffer.put_bytes(bytes))?;from_core(buffer.set_position(original))
}
/// Original isBitSet, with long shift-distance masking.
pub fn is_bit_set(flags:i64,index:i32)->bool{flags&bit_at(index)!=0}
/// Original 1L << bitIndex.
pub fn bit_at(index:i32)->i64{1i64.wrapping_shl(index as u32)}
/// Calls getFlagName in ascending bit order; null names append the literal null.
pub fn flags_to_string(mut flags:i32,mut name:Option<&mut dyn FnMut(i32)->Result<Option<Vec<u16>>,CallbackFailure>>)
    ->Result<Vec<u16>,CallbackFailure>{
    let mut out=Vec::new();out.try_reserve(16).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
    let mut count=0;
    while flags!=0{
        let flag=1i32.wrapping_shl(flags.trailing_zeros());flags&=!flag;
        if count>0 {out.try_reserve(2).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;out.extend([44,32]);}
        let text=name.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?(flag)?;
        let text=text.as_deref().unwrap_or(&[110,117,108,108]);
        out.try_reserve(text.len()).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;out.extend_from_slice(text);count+=1;
    }
    out.try_reserve(2).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;out.insert(0,91);out.push(93);Ok(out)
}
/// Original ByteBuffer.allocate(8).putLong(value).array(), big endian by default.
pub fn to_bytes(value:i64)->[u8;8]{value.to_be_bytes()}
/// Combines positive flags through lastFlag; nonpositive input returns zero.
pub fn flags_up_to(mut last:i32)->i32{let mut out=0;while last>0{out|=last;last>>=1;}out}
/// Original inclusive bit-range formula, including its nonpositive inputs.
pub fn flags_within(first:i32,last:i32)->i32{(flags_up_to(last)&!flags_up_to(first))|first}
