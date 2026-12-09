// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Core HashMap<String, Integer> concrete platform value family.
//! State and all hashing/bucket/tree/iteration algorithms remain in CoreOj;
//! a SystemServer consumer never instantiates the generic map into services.
use native_handler_runtime::CallbackFailure;
/// Original independent Core String-key map with primitive Integer values.
/// Its constructed V is i32: Clone is a data copy for the whole map lifetime.
pub struct StringIntMap(super::StringMap<i32>);
impl StringIntMap{
    /// Original lazy HashMap() constructor, without table preallocation.
    pub fn new()->Self{Self(unsafe { super::StringMap::new() })}
    /// Inserts/replaces in this same Core map and preserves its allocation error.
    pub fn put(&mut self,key:&str,value:i32)->Result<Option<i32>,CallbackFailure>{
        self.0.put(key.to_owned(),value)
    }
    /// Original live entry iteration; the actual immutable descriptor consumer
    /// does not structurally modify this map. The same key is borrowed only to
    /// callback RETURN and failure stops before the next entry.
    pub fn for_each(&self,body:&mut dyn FnMut(&str,i32)->Result<(),CallbackFailure>)
        ->Result<(),CallbackFailure>{
        for entry in self.0.iter(){let(key,value)=entry?;body(&key,value)?;}Ok(())
    }
}
impl Default for StringIntMap{fn default()->Self{Self::new()}}
