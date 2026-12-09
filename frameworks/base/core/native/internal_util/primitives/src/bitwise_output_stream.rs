// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/util/BitwiseOutputStream.java
//   Copyright (C) 2008 The Android Open Source Project

//! frameworks/base/core/java/com/android/internal/util/BitwiseOutputStream.java.
use native_handler_runtime::CallbackFailure;
use native_utf16::EncodeUtf16;
use super::bitwise_input_stream::ByteArray;
/// Original public nested checked exception; inherited state stays in CoreOj.
/// Holding table: throwable / member / original Throwable fields / final drop.
pub struct AccessException { throwable:native_throwable_sdk::Throwable }
impl AccessException {
    /// Original AccessException(String), including the literal null for null input.
    pub fn new(message:Option<&[u16]>)->Result<Self,CallbackFailure>{
        Ok(Self{throwable:super::access_exception(
            "com.android.internal.util.BitwiseOutputStream$AccessException",
            "BitwiseOutputStream access failed: ",message)?})
    }
    /// Transfers the original shared exception without recapturing.
    pub fn into_failure(self)->CallbackFailure{self.throwable.into_callback_failure()}
}
/// Holding table: buffer / member / original growable byte array / replace or
/// stream drop. Returned to_byte_array is a defensive independent value copy.
pub struct BitwiseOutputStream { buffer: Vec<u8>, pos: i32, end: i32 }
/// Original virtual methods; a Native subclass composes the same base fields.
/// writeByteArray borrows each current source byte before the actual write.
pub trait Output{
    /// Same original base fields, with no copied output/cursor.
    fn output(&self)->&BitwiseOutputStream;
    /// Same fields on the original serialized owner.
    fn output_mut(&mut self)->&mut BitwiseOutputStream;
    /// Original defensive-copy method.
    fn to_byte_array(&self)->Result<Vec<u8>,CallbackFailure>{self.output().to_byte_array_base()}
    /// Original default write body, overridable on the actual class.
    fn write(&mut self,bits:i32,data:i32)->Result<(),CallbackFailure>{self.output_mut().write_base(bits,data)}
    /// Original live array read, with no array guard across virtual write.
    fn write_byte_array(&mut self,bits:i32,array:Option<&ByteArray>)->Result<(),CallbackFailure>{
        let array=array.ok_or_else(||native_throwable_sdk::null_pointer_message(Some(
            &"Attempt to get length of null array".to_utf16_vec())))?;
        let length={array.borrow().len()};
        for i in 0..length{
            let increment=8.min(bits.wrapping_sub((i as i32).wrapping_shl(3)));
            if increment>0{
                let byte={array.borrow()[i]};
                let shifted=(byte as i8 as i32 as u32).wrapping_shr(8i32.wrapping_sub(increment)as u32)as i8 as i32;
                self.write(increment,shifted)?;
            }
        }Ok(())
    }
    /// Original signed skip default, including private expansion.
    fn skip(&mut self,bits:i32)->Result<(),CallbackFailure>{self.output_mut().skip_base(bits)}
}
impl Output for BitwiseOutputStream{
    fn output(&self)->&Self{self}
    fn output_mut(&mut self)->&mut Self{self}
}
impl BitwiseOutputStream {
    /// Allocates the original zero-filled byte capacity; negative sizes throw.
    pub fn new(length: i32) -> Result<Self, CallbackFailure> {
        if length < 0 { return Err(native_throwable_sdk::negative_array_size_message(Some(&length.to_string().to_utf16_vec()))); }
        Ok(Self { buffer: super::allocate_zeroed(length as usize)?, pos: 0, end: length.wrapping_shl(3) })
    }
    /// Returns an independent copy, including the last partial byte.
    pub fn to_byte_array(&self) -> Result<Vec<u8>, CallbackFailure> {
        Output::to_byte_array(self)
    }
    fn to_byte_array_base(&self)->Result<Vec<u8>,CallbackFailure>{
        let len = ((self.pos as u32) >> 3) as usize + usize::from(self.pos & 7 > 0);
        let mut copy = super::allocate_zeroed(len)?;
        if len > self.buffer.len() { return Err(super::copy_bounds(self.buffer.len(),copy.len(),len)); }
        copy.copy_from_slice(&self.buffer[..len]);
        Ok(copy)
    }
    fn poss_expand(&mut self, bits: i32) -> Result<(), CallbackFailure> {
        let sum = self.pos.wrapping_add(bits);
        if sum < self.end { return Ok(()); }
        let len = ((sum as u32) >> 2) as usize;
        let mut next = super::allocate_zeroed(len)?;
        let old_len = ((self.end as u32) >> 3) as usize;
        if old_len > next.len() || old_len > self.buffer.len() { return Err(super::copy_bounds(self.buffer.len(),next.len(),old_len)); }
        next[..old_len].copy_from_slice(&self.buffer[..old_len]);
        self.buffer = next;
        self.end = (len as i32).wrapping_shl(3);
        Ok(())
    }
    /// Writes zero through eight low bits after the original expansion step.
    pub fn write(&mut self, bits: i32, data: i32) -> Result<(), CallbackFailure> {
        Output::write(self,bits,data)
    }
    fn write_base(&mut self,bits:i32,data:i32)->Result<(),CallbackFailure>{
        if !(0..=8).contains(&bits) {
            return Err(super::access("com.android.internal.util.BitwiseOutputStream$AccessException",
                format!("BitwiseOutputStream access failed: illegal write ({} bits)", bits)));
        }
        self.poss_expand(bits)?;
        let data = data as u32 & u32::MAX.wrapping_shr(32i32.wrapping_sub(bits) as u32);
        let index = ((self.pos as u32) >> 3) as usize;
        let offset = 16i32.wrapping_sub(self.pos & 7).wrapping_sub(bits);
        let data = data.wrapping_shl(offset as u32);
        // The original commits mPos before touching the array, even on bounds failure.
        self.pos = self.pos.wrapping_add(bits);
        let length=self.buffer.len();
        *self.buffer.get_mut(index).ok_or_else(|| super::bounds(length,index as i32))? |= (data >> 8) as u8;
        if offset < 8 {
            *self.buffer.get_mut(index + 1).ok_or_else(|| super::bounds(length,index.wrapping_add(1) as i32))? |= data as u8;
        }
        Ok(())
    }
    /// Writes available input bytes up to the requested number of bits.
    pub fn write_byte_array(&mut self, bits: i32, array: Option<&ByteArray>) -> Result<(), CallbackFailure> {
        Output::write_byte_array(self,bits,array)
    }
    /// Grows as the original method requires, then commits the signed offset.
    pub fn skip(&mut self, bits: i32) -> Result<(), CallbackFailure> {
        Output::skip(self,bits)
    }
    fn skip_base(&mut self,bits:i32)->Result<(),CallbackFailure>{
        self.poss_expand(bits)?;
        self.pos = self.pos.wrapping_add(bits);
        Ok(())
    }
}
