// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Actual collection-jvm 1.3.0-alpha03 LongSparseArray constructor and selected
//! no-mapping first-layout queries/clear. No APP map, Frame SparseArray or
//! assumed fake-empty result replaces this library's original array fields.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
enum Slot<T>{Empty,Deleted,Value(T)}
pub struct LongSparseArray<T>{garbage:bool,keys:Vec<i64>,values:Vec<Slot<T>>,size:usize}
impl<T> LongSparseArray<T>{
    pub fn new()->Result<Self,CallbackFailure>{
        let needed=10i32.wrapping_mul(8);let mut ideal=needed;
        for shift in 4..=31{let candidate=1i32.wrapping_shl(shift).wrapping_sub(12);
            if needed<=candidate{ideal=candidate;break;}}
        let capacity=(ideal/8) as usize;
        let mut keys=Vec::new();keys.try_reserve_exact(capacity).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        keys.resize(capacity,0);
        let mut values=Vec::new();values.try_reserve_exact(capacity).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        values.resize_with(capacity,||Slot::Empty);
        Ok(Self{garbage:false,keys,values,size:0})
    }
    fn gc(&mut self){
        let mut next=0;
        for index in 0..self.size{if !matches!(self.values[index],Slot::Deleted){
            if index!=next{self.keys[next]=self.keys[index];self.values[next]=std::mem::replace(&mut self.values[index],Slot::Empty);}
            next+=1;
        }}
        self.garbage=false;self.size=next;
    }
    pub fn size(&mut self)->usize{if self.garbage{self.gc();}self.size}
    /// Original clear, keeping both arrays. Any actual value is returned for
    /// final retirement after the caller's Native storage borrow has ended.
    pub fn clear(&mut self)->Vec<T>{
        let mut retired=Vec::new();
        for index in 0..self.size{if let Slot::Value(value)=std::mem::replace(&mut self.values[index],Slot::Empty){retired.push(value);}}
        self.size=0;self.garbage=false;retired
    }
    pub fn value_at(&mut self,index:i32)->Result<Option<&T>,CallbackFailure>{
        // Kotlin require is BEFORE gc and checks both lower/upper boundaries.
        if index<0||index as usize>=self.size{return Err(native_throwable_sdk::illegal_argument_message(Some(
            &format!("Expected index to be within 0..size()-1, but was {index}").to_utf16_vec())));}
        if self.garbage{self.gc();}
        match self.values.get(index as usize){Some(Slot::Value(value))=>Ok(Some(value)),Some(_)=>Ok(None),
            None=>Err(native_throwable_sdk::array_index_out_of_bounds(index))}
    }
    pub fn remove_at(&mut self,index:i32)->Result<Option<T>,CallbackFailure>{
        let slot=self.values.get_mut(index as usize).ok_or_else(||native_throwable_sdk::array_index_out_of_bounds(index))?;
        if matches!(slot,Slot::Deleted){return Ok(None);}
        let old=std::mem::replace(slot,Slot::Deleted);self.garbage=true;
        Ok(match old{Slot::Value(value)=>Some(value),_=>None})
    }
}
