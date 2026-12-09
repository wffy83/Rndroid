// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original declared-object HashMap nodes. Foreign equality and final release
//! run outside the short owner storage lock; original caller monitors remain.
use super::{boundary, object, result, AtomicOrdering, CallbackFailure, Object, Reference, Storage};
use std::{cmp::Ordering, ffi::c_void, mem::ManuallyDrop, sync::Arc};
type Receive=unsafe extern "C" fn(*mut c_void,*const Reference);
type Equals=unsafe extern "C" fn(*const c_void,*const Reference,*mut bool)->*mut c_void;

/// Original declared key's canonical object, virtual operations and image code.
#[repr(C)]
pub struct Key{
    /// Same complete original allocation.
    pub object:Reference,
    /// This operation's original virtual hashCode.
    pub hash:i32,
    /// Original synchronous, non-unwinding equals override.
    pub equals:Equals,
}
pub(super) struct DeclaredKey{object:ManuallyDrop<Reference>,hash:i32,equals:Equals}
impl Drop for DeclaredKey{fn drop(&mut self){unsafe{
    ManuallyDrop::drop(&mut self.object);
}}}
// The inherited Node's immutable key loan now owns these SAME fields. The
// former second Arc<DeclaredKey> envelope is unnecessary and is withdrawn.
pub(super) struct MapKey(Option<DeclaredKey>);
impl crate::native_integer_hash_map::inherited::StoredKey for MapKey{
    fn comparable(&self,_:&Self)->Result<Option<i32>,CallbackFailure>{Ok(None)}
    fn tie_break(&self,other:&Self)->Result<Ordering,CallbackFailure>{
        Ok(if BorrowedQuery::from_stored(self).direction(other){Ordering::Less}else{Ordering::Greater})
    }
}
pub(super) struct Value{object:ManuallyDrop<Reference>,source:ManuallyDrop<Option<Reference>>}
impl Value{
    fn new(object:&Reference)->Self{Self{object:ManuallyDrop::new(object.clone()),
        source:ManuallyDrop::new(None)}}
}
impl Drop for Value{fn drop(&mut self){unsafe{
    ManuallyDrop::drop(&mut self.object);ManuallyDrop::drop(&mut self.source);
}}}
pub(super) type Map=crate::native_integer_hash_map::TableMap<MapKey,Option<Arc<Value>>>;
fn new_map()->Map{Map::new()}
fn ensure_declared(object:&Object)->Result<(),CallbackFailure>{
    let wrong={let mut storage=object.map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match &*storage{Storage::Empty=>{*storage=Storage::Declared(new_map());false},Storage::Declared(_)=>false,Storage::Strings(_)=>true}};
    if wrong{Err(boundary("mixed String/declared HashMap keys are not selected"))}else{Ok(())}
}
// Operation metadata is borrowed. Only a real original newNode stores it.
struct BorrowedQuery<'a>{object:Option<&'a Reference>,hash:i32,equals:Option<Equals>}
impl<'a> BorrowedQuery<'a>{
    unsafe fn from_key(key:*const Key)->Self{match key.as_ref(){
        None=>Self{object:None,hash:0,equals:None},
        Some(key)=>Self{object:Some(&key.object),hash:key.hash,equals:Some(key.equals)},
    }}
    fn from_stored(key:&'a MapKey)->Self{match &key.0{
        None=>Self{object:None,hash:0,equals:None},
        Some(key)=>Self{object:Some(&key.object),hash:key.hash,equals:Some(key.equals)},
    }}
    fn spread(&self)->i32{crate::native_integer_hash_map::spread_hash(self.hash)}
    fn stored(&self)->MapKey{MapKey(self.object.map(|object|DeclaredKey{
        object:ManuallyDrop::new(object.clone()),hash:self.hash,equals:self.equals.expect("declared key operation"),
        
    }))}
    fn matches(&self,key:&MapKey)->Result<bool,CallbackFailure>{match(self.object,&key.0){
        (None,None)=>Ok(true),(Some(query),Some(key))=>{
            if query.as_ptr()==key.object.as_ptr()&&query.retain_operation() as usize==key.object.retain_operation() as usize
                &&query.release_operation() as usize==key.object.release_operation() as usize{return Ok(true);}
            let mut equal=false;let failure=unsafe{(self.equals.expect("declared key operation"))(query.as_ptr(),&*key.object,&mut equal)};
            if failure.is_null(){Ok(equal)}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
        },_=>Ok(false),
    }}
    fn direction(&self,key:&MapKey)->bool{
        let query=self.object.map_or(0,|key|key.as_ptr() as usize as i32);
        let stored=key.0.as_ref().map_or(0,|key|key.object.as_ptr() as usize as i32);query<=stored
    }
}
use crate::native_integer_hash_map::inherited::{Owner,Query,Scope,TreeFailure};
struct Declared<'a>(&'a Object);
impl<'a> Declared<'a>{fn new(object:&'a Object)->Result<Self,CallbackFailure>{
    let wrong={let storage=object.map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);matches!(&*storage,Storage::Strings(_))};
    if wrong{Err(boundary("mixed String/declared HashMap keys are not selected"))}else{Ok(Self(object))}
}}
unsafe impl Owner for Declared<'_>{
    type Key=MapKey;type Value=Option<Arc<Value>>;type Input=Option<Arc<Value>>;type Output=Option<Arc<Value>>;
    fn read<R>(&self,f:impl FnOnce(Option<&Map>)->R)->R{
        let storage=self.0.map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        f(match &*storage{Storage::Declared(map)=>Some(map),_=>None})
    }
    fn write<R>(&self,f:impl FnOnce(Option<&mut Map>)->R)->R{
        let mut storage=self.0.map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        f(match &mut*storage{Storage::Declared(map)=>Some(map),_=>None})
    }
    fn changed(&self){self.0.mod_count.fetch_add(1,AtomicOrdering::Relaxed);}
    fn new_value(&self,_:&MapKey,value:&Self::Input,_:bool)->Result<Self::Value,CallbackFailure>{Ok(value.clone())}
    fn replacement_value(&self,_:&MapKey,value:&Self::Value,_:bool)->Result<Self::Value,CallbackFailure>{Ok(value.clone())}
    fn replace(&self,index:usize,value:&Self::Input)->Self::Output{
        self.write(|map|std::mem::replace(&mut map.expect("declared original map").entries[index].value,value.clone()))
    }
    fn value(&self,value:&Self::Value)->Self::Output{value.clone()}
    fn accessed(&self,_:&Self::Value){}
    fn removed(&self,_:&Self::Value){}
    fn inserted(&self,_:bool)->Result<(),CallbackFailure>{Ok(())}
    fn tree_failure(&self,error:TreeFailure)->CallbackFailure{crate::native_integer_hash_map::map::tree_failure(error)}
}
impl Query<MapKey> for BorrowedQuery<'_>{
    fn spread_hash(&self)->i32{self.spread()}
    fn matches(&self,key:&MapKey)->Result<bool,CallbackFailure>{BorrowedQuery::matches(self,key)}
    fn comparable(&self,_:&MapKey)->Result<Option<i32>,CallbackFailure>{Ok(None)}
    fn tie_break(&self,key:&MapKey)->Result<Ordering,CallbackFailure>{Ok(if self.direction(key){Ordering::Less}else{Ordering::Greater})}
    fn stored(&self)->MapKey{BorrowedQuery::stored(self)}
}
type NodeScope<'a>=Scope<'a,Declared<'a>>;
fn drain_retired(object:&Object){loop{
    let node={let mut storage=object.map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match &mut*storage{Storage::Declared(map)=>{map.refresh_tree_ownership();map.pop_retired()},_=>None}};
    let Some(node)=node else{break;};drop(node);
}}
fn scoped<T>(object:&Object,run:impl FnOnce(&NodeScope<'_>)->Result<T,CallbackFailure>)->Result<T,CallbackFailure>{
    let owner=Declared::new(object)?;let scope=Scope::new(&owner);run(&scope)
}
fn get_value(object:&Object,query:&BorrowedQuery<'_>)->Result<Option<Arc<Value>>,CallbackFailure>{
    scoped(object,|scope|scope.get(query,|value|value.flatten()))
}
fn put(object:&Object,query:&BorrowedQuery<'_>,value:Option<Arc<Value>>)->Result<Option<Arc<Value>>,CallbackFailure>{
    ensure_declared(object)?;let owner=Declared::new(object)?;let result=Scope::new(&owner).put(query,&value,true).map(Option::flatten);result
}
fn remove_value(object:&Object,query:&BorrowedQuery<'_>)->Result<Option<Arc<Value>>,CallbackFailure>{
    scoped(object,|scope|scope.remove(query).map(Option::flatten))
}
struct NodeIterator{map:Arc<Object>,expected:u32,index:usize,next:Option<usize>,current:Option<usize>}
impl NodeIterator{
    fn new(map:Arc<Object>)->Self{
        let (expected,index,next)={let mut storage=map.map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let expected=map.mod_count.load(AtomicOrdering::Relaxed);let mut index=0;let mut next=None;
            if let Storage::Declared(map)=&mut*storage{if map.size>0{
                while index<map.bins.len(){next=map.bins[index].first;index+=1;if next.is_some(){break;}}
                map.entries.retain(next);
            }}else if matches!(&*storage,Storage::Strings(_)){unreachable!("declared original iterator family");}
            (expected,index,next)};
        Self{map,expected,index,next,current:None}
    }
    fn has_next(&self)->bool{self.next.is_some()}
    fn next_entry(&mut self)->Result<(Arc<MapKey>,Option<Arc<Value>>),CallbackFailure>{
        let entry={let mut storage=self.map.map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if self.expected!=self.map.mod_count.load(AtomicOrdering::Relaxed){None}
            else if let Some(index)=self.next{
                let Storage::Declared(map)=&mut*storage else{unreachable!("rooted original iterator")};
                let entry=(map.entries[index].key.clone(),map.entries[index].value.clone());
                let mut next=map.entries[index].next;
                if next.is_none(){while self.index<map.bins.len(){next=map.bins[self.index].first;self.index+=1;if next.is_some(){break;}}}
                map.entries.retain(next);map.entries.retain(Some(index));
                map.entries.release(self.next);map.entries.release(self.current);
                self.next=next;self.current=Some(index);Some(Ok(entry))
            }else{Some(Err(()))}};
        drain_retired(&self.map);
        match entry{None=>Err(native_throwable_sdk::concurrent_modification_failure()),
            Some(Err(()))=>Err(native_throwable_sdk::runtime_exception_declared_message("java.util.NoSuchElementException",None)),
            Some(Ok(entry))=>Ok(entry)}
    }
}
impl Drop for NodeIterator{fn drop(&mut self){
    {let mut storage=self.map.map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Storage::Declared(map)=&mut*storage{map.entries.release(self.next);map.entries.release(self.current);}}
    drain_retired(&self.map);
}}
/// Same actual Core HashMap used by HashSet, preserving its caller's MAIN domain.
pub struct OriginalMap{object:Arc<Object>,_main:std::marker::PhantomData<std::rc::Rc<()>>}
/// Same nullable key and independent supplying code through release RETURN.
pub struct OriginalKey{
    /// Actual original key object.
    pub object:Option<Reference>,
}
/// Original HashMap.KeyIterator, owning the original next/current nodes.
pub struct KeyIterator{inner:NodeIterator,_main:std::marker::PhantomData<std::rc::Rc<()>>}
impl OriginalMap{
    /// Original lazy-table HashMap constructor.
    pub fn new()->Self{Self{object:Arc::new(Object{map:std::sync::Mutex::new(Storage::Empty),
        mod_count:std::sync::atomic::AtomicU32::new(0)}),_main:std::marker::PhantomData}}
    /// # Safety
    /// Actual key/value/code belong to the caller's serialized object domain;
    /// independent code covers every foreign call and final object release RETURN.
    pub unsafe fn put_original(&self,key:Option<&Key>,value:&Reference)->Result<bool,CallbackFailure>{
        let query=BorrowedQuery::from_key(key.map_or(std::ptr::null(),|key|key));
        put(&self.object,&query,Some(Arc::new(Value::new(value)))).map(|old|old.is_none())
    }
    /// # Safety
    /// Same serialized original key domain and complete object/code loans.
    pub unsafe fn remove_original(&self,key:Option<&Key>)->Result<bool,CallbackFailure>{
        let query=BorrowedQuery::from_key(key.map_or(std::ptr::null(),|key|key));
        // HashSet's PRESENT is nonnull for every real member, including null key.
        remove_value(&self.object,&query).map(|value|value.is_some())
    }
    /// Original keySet iterator, without snapshotting keys or values.
    pub fn key_iterator(&self)->KeyIterator{KeyIterator{inner:NodeIterator::new(self.object.clone()),_main:std::marker::PhantomData}}
}
impl Default for OriginalMap{fn default()->Self{Self::new()}}
impl KeyIterator{
    /// Original next!=null check, without a modCount check.
    pub fn has_next(&self)->bool{self.inner.has_next()}
    /// Returns the same original key after modCount and exhaustion checks.
    pub fn next_key(&mut self)->Result<OriginalKey,CallbackFailure>{
        let (key,_value)=self.inner.next_entry()?;Ok(match &key.0{
            None=>OriginalKey{object:None},Some(key)=>OriginalKey{object:Some((*key.object).clone())},
        })
    }
}
fn receive_value(value:Option<Arc<Value>>,context:*mut c_void,receive:Receive){unsafe{
    receive(context,value.as_ref().map_or(std::ptr::null(),|value|&*value.object));
}}
/// Original containsKey, including null-valued mappings.
/// # Safety
/// Same serialized original map/key domain and synchronous output storage.
// API: M:java.util.Map#containsKey(Object)
#[no_mangle]
pub unsafe extern "C" fn native_hash_map_sdk_contains_object(reference:*const Reference,key:*const Key,out:*mut bool)->*mut c_void{
    result((||{let object=object(reference)?;let query=BorrowedQuery::from_key(key);
        out.write(scoped(object,|scope|Ok(scope.find(&query)?.is_some()))?);Ok(())})())
}
/// Original get reads the same found node's current value.
/// # Safety
/// Receiver/key/code stay live; collector synchronously retains escaping roots.
// API: M:java.util.Map#get(Object)
#[no_mangle]
pub unsafe extern "C" fn native_hash_map_sdk_get_object(reference:*const Reference,key:*const Key,context:*mut c_void,receive:Receive)->*mut c_void{
    result((||{let object=object(reference)?;let query=BorrowedQuery::from_key(key);receive_value(get_value(object,&query)?,context,receive);Ok(())})())
}
/// Original put, preserving first equal key and same-node replacement.
/// # Safety
/// Serialized actual map/key/value/code; collector is synchronous/non-unwinding.
// API: M:java.util.Map#put(K,V)
#[no_mangle]
pub unsafe extern "C" fn native_hash_map_sdk_put_object(reference:*const Reference,key:*const Key,value:*const Reference,
    context:*mut c_void,receive:Receive)->*mut c_void{
    result((||{let object=object(reference)?;let query=BorrowedQuery::from_key(key);
        let value=match value.as_ref(){None=>None,Some(value)=>Some(Arc::new(Value::new(value)))};
        receive_value(put(object,&query,value)?,context,receive);Ok(())})())
}
/// Original remove continues with its captured table, predecessor and node.
/// # Safety
/// Same serialized actual receiver/key and synchronous result collector.
// API: M:java.util.Map#remove(Object)
#[no_mangle]
pub unsafe extern "C" fn native_hash_map_sdk_remove_object(reference:*const Reference,key:*const Key,context:*mut c_void,receive:Receive)->*mut c_void{
    result((||{let object=object(reference)?;let query=BorrowedQuery::from_key(key);receive_value(remove_value(object,&query)?,context,receive);Ok(())})())
}

/// Original computeIfAbsent: pre-resize, original lookup/mapping boundary,
/// same-node nullable replacement and head insertion before scalar commit.
/// # Safety
/// Original serialized map/key/code. Mapping/collector are synchronous and
/// non-unwinding; a present mapping output transfers one owned Reference.
// API: M:java.util.Map#computeIfAbsent(K,java.util.function.Function<?superK,?extendsV>)
#[no_mangle]
pub unsafe extern "C" fn native_hash_map_sdk_compute_if_absent_object(reference:*const Reference,key:*const Key,
    mapping_context:*mut c_void,mapping:Option<unsafe extern "C" fn(*mut c_void,*const Reference,*mut bool,*mut Reference)->*mut c_void>,
    context:*mut c_void,receive:Receive)->*mut c_void{
    result((||{
        let object=object(reference)?;
        let mapping=mapping.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let query=BorrowedQuery::from_key(key);
        
        ensure_declared(object)?;let owner=Declared::new(object)?;let mut scope=Scope::new(&owner);
        let run=(||{
            scope.prepare(true)?;
            let (first,tree,old,count)=scope.computed_lookup(&query)?;
            if let Some(value)=old.and_then(|index|scope.with_read(|map|map.entries[index].value.clone())){receive_value(Some(value),context,receive);return Ok(());}
            let mc=object.mod_count.load(AtomicOrdering::Relaxed);let mut present=false;let mut output=std::mem::MaybeUninit::uninit();
            let failure=mapping(mapping_context,query.object.map_or(std::ptr::null(),|key|key),&mut present,output.as_mut_ptr());
            if !failure.is_null(){return Err(CallbackFailure::from_owned_handle(failure));}
            let value=if present{Some(output.assume_init())}else{None};
            if mc!=object.mod_count.load(AtomicOrdering::Relaxed){return Err(native_throwable_sdk::concurrent_modification_failure());}
            let Some(value)=value else{receive(context,std::ptr::null());return Ok(());};
            let value=Arc::new(Value::new(&value));
            if let Some(index)=old{
                let retired=scope.with_write(|map|std::mem::replace(&mut map.entries[index].value,Some(value.clone())));drop(retired);
            }else{
                scope.computed_insert(&query,&Some(value.clone()),first,tree,count)?;
                scope.with_write(|map|{object.mod_count.store(mc.wrapping_add(1),AtomicOrdering::Relaxed);map.mod_count=map.mod_count.wrapping_add(1);map.size=map.size.wrapping_add(1);});
            }
            receive_value(Some(value),context,receive);Ok(())
        })();run
    })())
}
/// Original merge with the actual pure keep-first remapping lambda. Existing
/// nonnull values stay the same object; null replacement invokes no remapping.
/// # Safety
/// Same serialized actual map/key/value and independent supplying code.
// API: M:java.util.Map#merge(K,V,java.util.function.BiFunction<?superV,?superV,?extendsV>)
#[no_mangle]
pub unsafe extern "C" fn native_hash_map_sdk_merge_first_object(reference:*const Reference,key:*const Key,incoming:*const Reference)->*mut c_void{
    result((||{
        let object=object(reference)?;let incoming=incoming.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let query=BorrowedQuery::from_key(key);
        let incoming=Arc::new(Value::new(incoming));ensure_declared(object)?;let owner=Declared::new(object)?;let mut scope=Scope::new(&owner);
        let run=(||{
            scope.prepare(true)?;let (first,tree,old,count)=scope.computed_lookup(&query)?;
            if let Some(index)=old{
                if scope.with_read(|map|map.entries[index].value.clone()).is_none(){
                    let retired=scope.with_write(|map|std::mem::replace(&mut map.entries[index].value,Some(incoming.clone())));drop(retired);
                }
            }else{
                scope.computed_insert(&query,&Some(incoming.clone()),first,tree,count)?;
                scope.with_write(|map|{object.mod_count.fetch_add(1,AtomicOrdering::Relaxed);map.mod_count=map.mod_count.wrapping_add(1);map.size=map.size.wrapping_add(1);});
            }Ok(())
        })();run
    })())
}
unsafe fn original_arc(object:&Object)->Arc<Object>{
    let ptr=object as *const Object;Arc::increment_strong_count(ptr);Arc::from_raw(ptr)
}
/// Immediate entrySet projection in original node order. Each collector copies
/// its same node's current key/value; no whole-table snapshot is allocated.
/// # Safety
/// Original caller prevents structural changes, collector copies references
/// synchronously without unwind and returns false only for allocation failure.
// API: M:java.util.Map#entrySet()
#[no_mangle]
pub unsafe extern "C" fn native_hash_map_sdk_object_entries(reference:*const Reference,context:*mut c_void,
    receive:unsafe extern "C" fn(*mut c_void,*const Reference,*const Reference)->bool)->*mut c_void{
    result((||{
        let object=object(reference)?;
        {let storage=object.map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if matches!(&*storage,Storage::Strings(_)){return Err(boundary("mixed String/declared HashMap keys are not selected"));}}
        let mut entries=NodeIterator::new(original_arc(object));
        while entries.has_next(){let (key,value)=entries.next_entry()?;
            if !receive(context,key.0.as_ref().map_or(std::ptr::null(),|key|&*key.object),
                
                value.as_ref().map_or(std::ptr::null(),|value|&*value.object)){
                return Err(native_throwable_sdk::out_of_memory_failure());}
        }Ok(())
    })())
}
/// Original clear commits modCount, signed size and every table slot before
/// final key/value releases. Table capacity and threshold remain unchanged.
/// # Safety
/// Same serialized actual map; final foreign releases may reenter after unlock.
// API: M:java.util.Map#clear()
#[no_mangle]
pub unsafe extern "C" fn native_hash_map_sdk_clear_objects(reference:*const Reference)->*mut c_void{
    result((||{let object=object(reference)?;
        let strings={
            let mut storage=object.map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            object.mod_count.fetch_add(1,AtomicOrdering::Relaxed);
            match &mut*storage{
                Storage::Strings(map)=>{map.mod_count=map.mod_count.wrapping_add(1);map.clear_membership();true},
                Storage::Declared(map)=>{map.mod_count=map.mod_count.wrapping_add(1);map.clear_membership();false},
                Storage::Empty=>false,
            }
        };
        if strings{
            // Same String-key nodes and allocation-free retirement as the
            // declared profile. No foreign release crosses this storage loan.
            loop{
                let retired={
                    let mut storage=object.map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    let Storage::Strings(map)=&mut*storage else{unreachable!("same String map family")};
                    map.refresh_tree_ownership();map.pop_retired()
                };
                match retired{Some(node)=>drop(node),None=>break}
            }
        }else{drain_retired(object);}
        Ok(())})())
}
unsafe fn put_map_entries(target:&Object,source:*const Reference)->Result<(),CallbackFailure>{
    if source.is_null(){return Err(native_throwable_sdk::null_pointer_failure());}
    let source=object(source)?;
    let count={let storage=source.map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match &*storage{Storage::Empty=>0,Storage::Declared(map)=>map.size,
            Storage::Strings(_)=>return Err(boundary("mixed String/declared HashMap keys are not selected"))}};
    if count<=0{return Ok(());}
    ensure_declared(target)?;
    // Presize follows source.size before constructing its live entry iterator.
    let owner=Declared::new(target)?;let scope=Scope::new(&owner);
    scope.with_write(|map|{
        if map.bins.is_empty(){let ft=count as f32/0.75f32+1.0f32;
            let t=if ft<(1u32<<30)as f32{ft as usize}else{1usize<<30};
            if t>map.threshold{map.threshold=t.clamp(1,1usize<<30).next_power_of_two();}
        }
    });
    while scope.with_read(|map|!map.bins.is_empty()&&count>map.threshold as i32&&map.bins.len()<(1usize<<30)){
        let table=scope.resize()?;scope.with_write(|map|{map.release_table(&table);drop(table);});
    }
    drop(scope);
    let mut iterator=NodeIterator::new(original_arc(source));
    while iterator.has_next(){let (key,value)=iterator.next_entry()?;let query=BorrowedQuery::from_stored(&key);
        drop(put(target,&query,value)?);}
    Ok(())
}
/// Original putMapEntries presizes once then reads each live source node before put.
/// # Safety
/// Both actual maps are serialized; this C/SDK projection's selected keys are
/// immutable, so their stored hash remains the original virtual hashCode.
// API: M:java.util.Map#putAll(java.util.Map<?extendsK,?extendsV>)
#[no_mangle]
pub unsafe extern "C" fn native_hash_map_sdk_put_all_objects(reference:*const Reference,source:*const Reference)->*mut c_void{
    result((||{let target=object(reference)?;put_map_entries(target,source)})())
}
/// Original HashMap(Map) owns a distinct map and retains the same entry objects.
/// # Safety
/// Source is canonical with the same immutable C/SDK key family and serialized;
/// output is writable owned-reference storage.
// API: C:java.util.HashMap#<init>(java.util.Map<?extendsK,?extendsV>)
#[no_mangle]
pub unsafe extern "C" fn native_hash_map_sdk_new_from_objects(source:*const Reference,output:*mut Reference)->*mut c_void{
    result((||{let value=Arc::new(Object{map:std::sync::Mutex::new(Storage::Empty),mod_count:std::sync::atomic::AtomicU32::new(0)});
        put_map_entries(&value,source)?;
        output.write(unsafe { Reference::from_raw_parts(Arc::into_raw(value).cast(),super::retain,super::release) });Ok(())})())
}

// Same-Core ordinary resident profile; its producer verifies actual Send+Sync
// references. C/SDK callers keep their actual key domain; OriginalMap keeps
// HashSet's existing MAIN-family type, without gating general Map APIs.
#[path="resident_map.rs"]
mod resident;
/// Ordinary resident references on this SAME Core table and node iterator.
pub use resident::{ResidentEntry,ResidentEntryIterator,ResidentKey,ResidentMap,ResidentValue};
