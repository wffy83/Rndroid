// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original selected LinkedHashMap profiles and required ordered node hooks.
//! Table, lookup, tree mutation and resize remain the one inherited Core HashMap.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
pub mod sdk_owner;
mod ordered;
pub use ordered::{Key, LinkedMap};
#[cfg(not(native_framework_libcore))]
pub use ordered::EntryIterator;
enum Inherited{Objects(LinkedMap<IdentityKey,Option<Arc<Reference>>>),Integers(LinkedMap<i32,Option<Arc<Reference>>>)}
#[derive(Clone)]
/// Original non-Comparable Object key and its declaring owner's identity/hash/code.
pub struct IdentityKey{
    /// Same canonical original key object.
    pub object:Reference,
    /// Complete original allocation identity, not a temporary capability address.
    pub identity:u64,
    /// Original default Object hash, before Core HashMap spreading.
    pub hash:i32,
}
impl PartialEq for IdentityKey{fn eq(&self,other:&Self)->bool{self.identity==other.identity}}
impl Eq for IdentityKey{}
impl ordered::Key for IdentityKey{
    fn hash_code(&self)->Result<i32,CallbackFailure>{Ok(self.hash)}
    fn equals(&self,other:&Self)->Result<bool,CallbackFailure>{Ok(self.identity==other.identity)}
    fn compare_to(&self,_:&Self)->Result<Option<i32>,CallbackFailure>{Ok(None)}
    fn tie_break(&self,other:&Self)->Result<std::cmp::Ordering,CallbackFailure>{
        Ok(if self.hash<=other.hash{std::cmp::Ordering::Less}else{std::cmp::Ordering::Greater})
    }
}
impl ordered::Key for i32{
    fn hash_code(&self)->Result<i32,CallbackFailure>{Ok(*self)}
    fn equals(&self,other:&Self)->Result<bool,CallbackFailure>{Ok(self==other)}
    fn compare_to(&self,other:&Self)->Result<Option<i32>,CallbackFailure>{Ok(Some(match self.cmp(other){
        std::cmp::Ordering::Less=>-1,std::cmp::Ordering::Equal=>0,std::cmp::Ordering::Greater=>1}))}
    fn tie_break(&self,other:&Self)->Result<std::cmp::Ordering,CallbackFailure>{Ok(self.cmp(other))}
}
/// Same returned original value with its independent code lifetime.
pub struct ObjectLoan{
    /// Original canonical value, released before its independent code.
    pub object:Reference,
}
/// One original map/table and linked order. Constructor selects its actual
/// key profile once; no second cache or alternate ordering implementation exists.
/// Both profiles store Option<Arc<Reference>>: field Clone only retains the
/// resident holder; the actual foreign Reference is cloned after field loans.
pub struct LinkedHashMap{inherited:Inherited}
impl Default for LinkedHashMap{fn default()->Self{Self::new()}}
impl LinkedHashMap{
    /// Original default insertion-order constructor.
    pub fn new()->Self{Self{inherited:Inherited::Objects(unsafe { LinkedMap::new_default() })}}
    /// Original LinkedHashMap(0,.75,true) constructor.
    pub fn new_integer_access_order()->Self{Self{inherited:Inherited::Integers(unsafe { LinkedMap::new(0,true) })}}
    /// Original LinkedHashMap(initialCapacity) constructor.
    pub fn new_integer_capacity(capacity:usize)->Self{Self{inherited:Inherited::Integers(unsafe { LinkedMap::new(capacity,false) })}}
    /// Original containsKey, without access-order movement.
    pub fn contains_identity(&self,key:&IdentityKey)->Result<bool,CallbackFailure>{match &self.inherited{
        Inherited::Objects(map)=>map.contains_key(key),_=>Err(boundary("LinkedHashMap identity key family mismatch")),
    }}
    /// Original put and node hooks, retaining the same nullable previous object.
    pub fn put_identity(&self,key:&IdentityKey,value:Option<&Reference>)->Result<Option<ObjectLoan>,CallbackFailure>{match &self.inherited{
        Inherited::Objects(map)=>map.put(key.clone(),value.map(|value|Arc::new(value.clone()))).map(|value|value.flatten().map(|object|ObjectLoan{object:(*object).clone()})),
        _=>Err(boundary("LinkedHashMap identity key family mismatch")),
    }}
    /// Original removeNode and afterNodeRemoval.
    pub fn remove_identity(&self,key:&IdentityKey)->Result<Option<ObjectLoan>,CallbackFailure>{match &self.inherited{
        Inherited::Objects(map)=>map.remove(key).map(|value|value.flatten().map(|object|ObjectLoan{object:(*object).clone()})),
        _=>Err(boundary("LinkedHashMap identity key family mismatch")),
    }}
    /// Size of the same inherited map.
    pub fn size(&self)->i32{match &self.inherited{Inherited::Objects(map)=>map.size(),Inherited::Integers(map)=>map.size()}}
    /// Original getNode, access-order hook, then current Node.value.
    pub fn get_integer(&self,key:i32)->Result<Option<Reference>,CallbackFailure>{match &self.inherited{
        Inherited::Integers(map)=>map.get(&key).map(|value|value.flatten().map(|value|(*value).clone())),
        _=>Err(boundary("LinkedHashMap integer reader has a different original key family")),
    }}
    /// Original Integer-key put with LinkedHashMap's access/insertion hooks.
    pub fn put_integer(&self, key: i32, value: Option<&Reference>)
        -> Result<Option<Reference>, CallbackFailure> {
        match &self.inherited {
            Inherited::Integers(map) => map.put(key, value.map(|value| Arc::new(value.clone())))
                .map(|value| value.flatten().map(|object| (*object).clone())),
            _ => Err(boundary("LinkedHashMap integer writer has a different original key family")),
        }
    }
    /// First key in the original entrySet traversal order.
    pub fn first_integer_key(&self) -> Result<Option<i32>, CallbackFailure> {
        match &self.inherited {
            Inherited::Integers(map) => {
                let mut entries = map.iterator();
                if entries.has_next() { Ok(Some(entries.next_entry()?.0)) } else { Ok(None) }
            }
            _ => Err(boundary("LinkedHashMap integer iterator has a different original key family")),
        }
    }
    /// Original integer-key remove and linked-node retirement.
    pub fn remove_integer(&self,key:i32)->Result<Option<Reference>,CallbackFailure>{match &self.inherited{
        Inherited::Integers(map)=>map.remove(&key).map(|value|value.flatten().map(|value|(*value).clone())),
        _=>Err(boundary("LinkedHashMap integer reader has a different original key family")),
    }}
    /// Original super.clear followed by head/tail clear, including occupied maps.
    pub fn clear(&self)->Result<(),CallbackFailure>{match &self.inherited{
        Inherited::Objects(map)=>map.clear(),Inherited::Integers(map)=>map.clear(),
    }}
}
fn boundary(message:&'static str)->CallbackFailure{CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,message))}
