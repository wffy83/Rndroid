// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Launcher IntSet: sorted IDs; wrap(IntArray) preserves duplicates.
use std::sync::Mutex;
#[derive(Debug)]
pub struct IntSet(Vec<i32>);
impl Default for IntSet{fn default()->Self{Self(Vec::new())}}
// The existing by-value Native facade copies values. Actual Android aliases
// exposed to Map are Arc<Mutex<IntSet>> and never call this value-copy method.
impl Clone for IntSet{fn clone(&self)->Self{Self(self.0.clone())}}
impl PartialEq for IntSet{fn eq(&self,other:&Self)->bool{self.0==other.0}}
impl Eq for IntSet{}
impl IntSet {
    pub fn new() -> Self { Self::default() }
    /// Original wrap(IntArray) copies then sorts, retaining duplicate IDs unlike add().
    pub fn wrap_int_array(array:&crate::util::int_array::IntArray)
        ->Result<Self,native_handler_runtime::CallbackFailure>{
        let size=array.size();
        let mut values=Vec::new();
        values.try_reserve_exact(size as usize)
            .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        for index in 0..size{values.push(array.get(index)?);}
        Ok(Self::wrap_values(values))
    }
    /// Same IntSet.wrap for an owned primitive array of saved screen IDs.
    pub(crate) fn wrap_values(mut values: Vec<i32>) -> Self {
        values.sort_unstable();
        Self(values)
    }
    /// Original IntSet.toString -> IntArray.toConcatString, using the shared
    /// Integer owner for each decimal spelling. No value array is cached here.
    pub(crate) fn to_utf16_live(value:&Mutex<Self>)->Result<Vec<u16>,native_handler_runtime::CallbackFailure>{
        let mut text=Vec::new();
        text.try_reserve_exact(8).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        text.extend("IntSet{".encode_utf16());
        let mut index=0;
        while index<value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).0.len(){
            if index!=0{
                text.try_reserve(2).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
                text.extend_from_slice(&[44,32]);
            }
            let current={value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).0[index]};
            let current=native_integer_client::to_string(current)?;
            text.try_reserve(current.len()).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
            text.extend_from_slice(&current);index+=1;
        }
        text.try_reserve(1).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;text.push(125);Ok(text)
    }
    pub fn add(&mut self, value: i32) {
        if let Err(index) = self.0.binary_search(&value) { self.0.insert(index, value); }
    }
    pub fn contains(&self, value: i32) -> bool { self.0.binary_search(&value).is_ok() }
    pub fn is_empty(&self) -> bool { self.0.is_empty() }
    pub fn len(&self) -> usize { self.0.len() }
    pub fn values(&self) -> &[i32] { &self.0 }
}
