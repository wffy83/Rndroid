// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original HashIterator next/current roots, shared by actual HashSet and maps.
use super::HashMap;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// Failure before producing the original next key, or while copying its value loan.
pub enum CursorError<E>{
    /// Original nextNode checks modCount before exhaustion.
    ConcurrentModification,
    /// Original exhausted iterator.
    NoSuchElement,
    /// Native value transport failed after the cursor advanced.
    Copy(E),
}
/// map / member / same original table and nodes / final cursor release.
/// next,current / member / original HashIterator roots / advancement or release.
pub struct KeyCursor<K,V>{map:HashMap<K,V>,expected:u32,index:usize,next:Option<usize>,current:Option<usize>}
impl<K,V> KeyCursor<K,V>{
    /// Captures the original next node and modification count without copying elements.
    pub fn new(map:HashMap<K,V>)->Self{
        let(expected,index,next)=map.write(|data|{
            let mut index=0;let mut next=None;
            if data.size>0{while index<data.bins.len(){next=data.bins[index].first;index+=1;if next.is_some(){break;}}}
            data.entries.retain(next);(data.mod_count,index,next)
        });Self{map,expected,index,next,current:None}
    }
    /// Original hasNext reads only next, without checking modCount.
    pub fn has_next(&self)->bool{self.next.is_some()}
    /// Advances the original cursor, then projects the immutable key with no
    /// map data guard. The callback is a Native value projection, not a virtual
    /// Android method; it must return transport errors without constructing CF.
    pub fn next_with<R,E>(&mut self,copy:impl FnOnce(&K)->Result<R,E>)->Result<R,CursorError<E>>{
        match self.next_key_loan(){
            Ok(key)=>copy(&key).map_err(CursorError::Copy),
            Err(CursorError::ConcurrentModification)=>Err(CursorError::ConcurrentModification),
            Err(CursorError::NoSuchElement)=>Err(CursorError::NoSuchElement),
            Err(CursorError::Copy(never))=>match never{},
        }
    }
    /// Same original immutable key loan after next/current have advanced. No
    /// String/foreign object clone or user projection executes under data guards.
    pub fn next_key_loan(&mut self)->Result<Arc<K>,CursorError<std::convert::Infallible>>{
        let result=self.advance(|key,_|Ok(key.clone()));self.map.drain();result
    }
    fn advance<R,E>(&mut self,copy:impl FnOnce(&Arc<K>,&V)->Result<R,E>)->Result<R,CursorError<E>>{
        self.map.write(|data|{
            if self.expected!=data.mod_count{return Err(CursorError::ConcurrentModification);}
            let Some(at)=self.next else{return Err(CursorError::NoSuchElement)};
            let mut next=data.entries[at].next;
            if next.is_none(){while self.index<data.bins.len(){next=data.bins[self.index].first;self.index+=1;if next.is_some(){break;}}}
            data.entries.retain(next);data.entries.retain(Some(at));
            data.entries.release(self.next);data.entries.release(self.current);
            self.next=next;self.current=Some(at);
            copy(&data.entries[at].key,&data.entries[at].value).map_err(CursorError::Copy)
        })
    }
}
impl<K:Clone,V:Clone> KeyCursor<K,V>{
    /// Retains both original fields after advancing; errors are constructed unlocked.
    pub fn next_entry(&mut self)->Result<(K,V),CallbackFailure>{
        let result=self.advance(|key,value|Ok::<_,std::convert::Infallible>((key.clone(),value.clone())));
        self.map.drain();match result{
            Ok((key,value))=>Ok(((*key).clone(),value)),Err(CursorError::ConcurrentModification)=>Err(native_throwable_sdk::concurrent_modification_failure()),
            Err(CursorError::NoSuchElement)=>Err(native_throwable_sdk::runtime_exception_declared_message("java.util.NoSuchElementException",None)),
            Err(CursorError::Copy(never))=>match never{},
        }
    }
}
impl<K,V> Drop for KeyCursor<K,V>{fn drop(&mut self){
    self.map.write(|data|{data.entries.release(self.next);data.entries.release(self.current);});self.map.drain();
}}
