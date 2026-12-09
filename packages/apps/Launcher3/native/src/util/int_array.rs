// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Launcher's original IntArray class (the APP's existing copy of the platform
//! class). Logical mSize is separate from its backing int[] including failures.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
/// values / member / original backing int[] and logical prefix / array retirement.
pub struct IntArray{values:Vec<i32>,size:i32}
impl IntArray{
    pub fn new()->Result<Self,CallbackFailure>{
        let mut values=Vec::new();values.try_reserve_exact(10).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        values.resize(10,0);Ok(Self{values,size:0})
    }
    pub fn size(&self)->i32{self.size}
    /// Original toArray: empty is allocation-free; otherwise Arrays.copyOf
    /// returns a detached prefix and zero-pads if an earlier failure left size larger.
    pub fn to_array(&self)->Result<Vec<i32>,CallbackFailure>{
        if self.size==0{return Ok(Vec::new());}
        let length=usize::try_from(self.size).map_err(|_|native_throwable_sdk::negative_array_size_message(
            Some(&self.size.to_string().to_utf16_vec())))?;
        let mut values=Vec::new();
        values.try_reserve_exact(length).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        values.extend(self.values.iter().take(length).copied());
        values.resize(length,0);
        Ok(values)
    }
    pub fn get(&self,index:i32)->Result<i32,CallbackFailure>{
        check(self.size,index)?;self.values.get(index as usize).copied().ok_or_else(||array_bounds(self.values.len(),index))
    }
    pub fn index_of(&self,value:i32)->Result<i32,CallbackFailure>{
        for index in 0..self.size{if self.values.get(index as usize).copied().ok_or_else(||array_bounds(self.values.len(),index))?==value{return Ok(index);}}
        Ok(-1)
    }
    pub fn add(&mut self,index:i32,value:i32)->Result<(),CallbackFailure>{
        let current=self.size;let minimum=current.wrapping_add(1);
        if i64::from(minimum)>=self.values.len() as i64{
            let target=current.wrapping_add(if current<6{12}else{current>>1});
            let capacity=if target>minimum{target}else{minimum};
            if capacity<0{return Err(native_throwable_sdk::negative_array_size_message(Some(&capacity.to_string().to_utf16_vec())));}
            let mut values=Vec::new();values.try_reserve_exact(capacity as usize).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
            values.resize(capacity as usize,0);
            let source=self.values.get(..current as usize).ok_or_else(||array_bounds(self.values.len(),current))?;
            if source.len()>values.len(){return Err(array_bounds(values.len(),current));}
            values[..source.len()].copy_from_slice(source);self.values=values;
        }
        let right=self.size.wrapping_sub(index);
        // This is deliberately BEFORE checkBounds; failure retains mSize++.
        self.size=self.size.wrapping_add(1);check(self.size,index)?;
        let index=index as usize;let count=right as usize;
        if index.checked_add(count).map_or(true,|end|end>self.values.len())
            ||index.checked_add(1).and_then(|start|start.checked_add(count)).map_or(true,|end|end>self.values.len()){
            return Err(array_bounds(self.values.len(),index as i32));}
        if right!=0{self.values.copy_within(index..index+count,index+1);}
        let length=self.values.len();*self.values.get_mut(index).ok_or_else(||array_bounds(length,index as i32))?=value;Ok(())
    }
    pub fn clear(&mut self){self.size=0;}
    pub fn remove_index(&mut self,index:i32)->Result<(),CallbackFailure>{
        check(self.size,index)?;
        let count=self.size.wrapping_sub(index).wrapping_sub(1) as usize;let index=index as usize;
        if index.checked_add(1).and_then(|start|start.checked_add(count)).map_or(true,|end|end>self.values.len()){
            return Err(array_bounds(self.values.len(),index as i32));}
        self.values.copy_within(index+1..index+1+count,index);self.size=self.size.wrapping_sub(1);Ok(())
    }
}
fn check(size:i32,index:i32)->Result<(),CallbackFailure>{if index<0||index>=size{Err(bounds(index,size))}else{Ok(())}}
fn bounds(index:i32,size:i32)->CallbackFailure{native_throwable_sdk::array_index_out_of_bounds_message(Some(&format!("length={size}; index={index}").to_utf16_vec()))}
fn array_bounds(size:usize,index:i32)->CallbackFailure{bounds(index,size as i32)}
