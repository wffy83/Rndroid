// Copyright (C) 2010 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! This original class's byte[] methods project the SAME Core fixed storage.
//! No second array allocation/header or independent primitive-array owner.
use crate::native_byte_array_storage;
use native_handler_runtime::CallbackFailure;
use crate::native_byte_array_storage::{ByteArray as Storage,NewError,Pair};
/// Fixed array alias; all coder/stream/receiver projections retain its Core allocation.
/// - storage / same original byte[] / live elements / last array or coder holder.
#[derive(Clone)]
pub struct ByteArray(Storage);
impl ByteArray{
    /// Original zero-initialized byte array.
    pub fn new(length:i32)->Result<Self,CallbackFailure>{Storage::new(length).map(Self).map_err(allocation)}
    /// Takes original fixed byte storage without copying it.
    pub fn from_vec(bytes:Vec<u8>)->Result<Self,CallbackFailure>{Storage::from_vec(bytes).map(Self).map_err(allocation)}
    /// Same Core array passed to an actual stream virtual operation.
    pub fn storage(&self)->&Storage{&self.0}
    /// Projects an existing Core array without creating another array object.
    pub fn from_storage(storage:Storage)->Self{Self(storage)}
    /// Original immutable array length.
    pub fn len(&self)->i32{self.0.len()}
    /// Original reference comparison, including empty arrays.
    pub fn same_allocation(&self,other:&Self)->bool{self.0.same_allocation(&other.0)}
    /// Original defensive value readback; never substituted for a stream array.
    pub fn snapshot(&self)->Result<Vec<u8>,CallbackFailure>{self.0.to_vec().map_err(allocation)}
    /// One live alias-visible store.
    pub fn set(&self,index:i32,value:u8)->Result<(),CallbackFailure>{self.0.set(index,value).map_err(|e|Fault::from(e).original())}
    pub(super) fn ascii_units(&self)->Result<Vec<u16>,CallbackFailure>{
        let result=self.0.with_bytes(|bytes|{
            let mut text=Vec::new();text.try_reserve_exact(bytes.len()).map(|()|{
                text.extend(bytes.iter().copied().map(u16::from));text
            })
        });result.map_err(|_|native_throwable_sdk::out_of_memory_failure())
    }
}
fn allocation(error:NewError)->CallbackFailure{match error{
    NewError::Negative(length)=>native_throwable_sdk::negative_array_size_message(Some(
        &length.to_string().encode_utf16().collect::<Vec<_>>())),
    NewError::Allocation=>native_throwable_sdk::out_of_memory_failure(),
}}
pub(super) enum Fault {
    NullRead,
    NullWrite,
    Bounds { length: i32, index: i32 },
}
impl Fault {
    pub(super) fn original(self) -> CallbackFailure {
        match self {
            // Original ART byte-array access messages (common_throws.cc).
            Self::NullRead => native_throwable_sdk::null_pointer_message(Some(
                &"Attempt to read from null array"
                    .encode_utf16()
                    .collect::<Vec<_>>(),
            )),
            Self::NullWrite => native_throwable_sdk::null_pointer_message(Some(
                &"Attempt to write to null array"
                    .encode_utf16()
                    .collect::<Vec<_>>(),
            )),
            Self::Bounds { length, index } => {
                native_throwable_sdk::array_index_out_of_bounds_message(Some(
                    &format!("length={length}; index={index}")
                        .encode_utf16()
                        .collect::<Vec<_>>(),
                ))
            }
        }
    }
}

impl From<crate::native_byte_array_storage::Fault> for Fault{
    fn from(error:native_byte_array_storage::Fault)->Self{use crate::native_byte_array_storage::Fault as F;
        match error{F::NullRead=>Self::NullRead,F::NullWrite=>Self::NullWrite,
            F::Index{length,index}=>Self::Bounds{length,index}}
    }
}
/// Primitive transform loan only; no virtual call or Throwable construction here.
pub(super) struct Memory<'a,'b>{pair:&'a mut Pair<'b>}
pub(super) fn with_memory<T>(input:Option<&ByteArray>,output:Option<&ByteArray>,
    body:impl FnOnce(&mut Memory<'_,'_>)->T)->T{
    Storage::with_pair(input.map(ByteArray::storage),output.map(ByteArray::storage),
        |pair|body(&mut Memory{pair}))
}
impl Memory<'_,'_>{
    pub(super) fn input(&self,index:i32)->Result<i32,Fault>{self.pair.input(index).map_err(Fault::from)}
    pub(super) fn output(&mut self,index:i32,value:i32)->Result<(),Fault>{self.pair.output(index,value).map_err(Fault::from)}
    pub(super) fn push(&mut self,op:&mut i32,value:i32)->Result<(),Fault>{
        let index=*op;*op=op.wrapping_add(1);self.output(index,value)
    }
}
