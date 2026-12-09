// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/util/BitwiseInputStream.java
//   Copyright (C) 2008 The Android Open Source Project

//! frameworks/base/core/java/com/android/internal/util/BitwiseInputStream.java.
use native_handler_runtime::CallbackFailure;
use std::{cell::RefCell, rc::Rc};
/// Same mutable byte-array identity, with owner-thread Rust borrowing. Ordinary
/// reads borrow it briefly; construction does not take a snapshot.
/// Native callers keep this allocation's Java-valid length fixed and may edit
/// its elements. No RefCell guard may span a stream operation or virtual call.
pub type ByteArray = Rc<RefCell<Box<[u8]>>>;
/// Original public nested checked exception; its inherited fields stay in CoreOj.
/// Holding table: throwable / member / original Throwable fields / final drop.
pub struct AccessException { throwable: native_throwable_sdk::Throwable }
impl AccessException {
    /// Original AccessException(String), including the literal null for null input.
    pub fn new(message:Option<&[u16]>)->Result<Self,CallbackFailure>{
        Ok(Self{throwable:super::access_exception(
            "com.android.internal.util.BitwiseInputStream$AccessException",
            "BitwiseInputStream access failed: ",message)?})
    }
    /// Transfers this exact exception, without another capture or wrapper.
    pub fn into_failure(self)->CallbackFailure{self.throwable.into_callback_failure()}
}
/// Holding table: buffer / member / actual source byte array / stream drop.
/// Position and end are original Java int bit offsets, including wrapping.
pub struct BitwiseInputStream { buffer: ByteArray, pos: i32, end: i32 }
/// Original overridable operations on the actual receiver. Composition keeps
/// one base state; readByteArray dispatches every read on the concrete class.
pub trait Input {
    /// Same original base fields, without cloning cursor or array state.
    fn input(&self)->&BitwiseInputStream;
    /// Same original base fields for an owner's serialized operation.
    fn input_mut(&mut self)->&mut BitwiseInputStream;
    /// Original signed remaining-bit count.
    fn available(&self)->i32{let input=self.input();input.end.wrapping_sub(input.pos)}
    /// Original default read; subclasses can override this same virtual call.
    fn read(&mut self,bits:i32)->Result<i32,CallbackFailure>{self.input_mut().read_base(bits)}
    /// Original readByteArray invokes the actual read override for every byte.
    fn read_byte_array(&mut self,bits:i32)->Result<Vec<u8>,CallbackFailure>{
        let count=((bits as u32)>>3)+u32::from(bits&7>0);
        let mut array=super::allocate_zeroed(count as usize)?;
        for i in 0..count as usize{
            let increment=8.min(bits.wrapping_sub((i as i32).wrapping_shl(3)));
            let value=self.read(increment)?.wrapping_shl(8i32.wrapping_sub(increment)as u32)as u8;
            array[i]=value;
        }Ok(array)
    }
    /// Original signed skip default.
    fn skip(&mut self,bits:i32)->Result<(),CallbackFailure>{self.input_mut().skip_base(bits)}
}
impl Input for BitwiseInputStream{
    fn input(&self)->&Self{self}
    fn input_mut(&mut self)->&mut Self{self}
}
impl BitwiseInputStream {
    /// Retains the same nonnull byte array and starts at its most significant bit.
    pub fn new(buffer: Option<ByteArray>) -> Result<Self, CallbackFailure> {
        let buffer = buffer.ok_or_else(||native_throwable_sdk::null_pointer_message(Some(
            &"Attempt to get length of null array".encode_utf16().collect::<Vec<_>>())))?;
        let end = (buffer.borrow().len() as i32).wrapping_shl(3);
        Ok(Self { buffer, pos: 0, end })
    }
    /// Original signed remaining-bit count.
    pub fn available(&self) -> i32 { Input::available(self) }
    /// Reads zero through eight bits, preserving the original shift/bounds order.
    pub fn read(&mut self, bits: i32) -> Result<i32, CallbackFailure> {
        Input::read(self,bits)
    }
    fn read_base(&mut self,bits:i32)->Result<i32,CallbackFailure>{
        let index = ((self.pos as u32) >> 3) as usize;
        let offset = 16i32.wrapping_sub(self.pos & 7).wrapping_sub(bits);
        if !(0..=8).contains(&bits) || self.pos.wrapping_add(bits) > self.end {
            return Err(super::access("com.android.internal.util.BitwiseInputStream$AccessException",
                format!("BitwiseInputStream access failed: illegal read (pos {}, end {}, bits {})", self.pos, self.end, bits)));
        }
        let bytes = {
            let array = self.buffer.borrow();
            (array.get(index).copied(), if offset < 8 { array.get(index + 1).copied() } else { Some(0) },array.len())
        };
        let high = bytes.0.ok_or_else(|| super::bounds(bytes.2,index as i32))?;
        let low = bytes.1.ok_or_else(|| super::bounds(bytes.2,index.wrapping_add(1) as i32))?;
        let data = ((u32::from(high) << 8) | u32::from(low)).wrapping_shr(offset as u32)
            & u32::MAX.wrapping_shr(32i32.wrapping_sub(bits) as u32);
        self.pos = self.pos.wrapping_add(bits);
        Ok(data as i32)
    }
    /// Reads a fresh byte array; successful earlier reads survive a later error.
    pub fn read_byte_array(&mut self, bits: i32) -> Result<Vec<u8>, CallbackFailure> {
        Input::read_byte_array(self,bits)
    }
    /// Moves by the original signed offset, rejecting only movement past end.
    pub fn skip(&mut self, bits: i32) -> Result<(), CallbackFailure> {
        Input::skip(self,bits)
    }
    fn skip_base(&mut self,bits:i32)->Result<(),CallbackFailure>{
        if self.pos.wrapping_add(bits) > self.end {
            return Err(super::access("com.android.internal.util.BitwiseInputStream$AccessException",
                format!("BitwiseInputStream access failed: illegal skip (pos {}, end {}, bits {})", self.pos, self.end, bits)));
        }
        self.pos = self.pos.wrapping_add(bits);
        Ok(())
    }
}
