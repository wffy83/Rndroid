// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Finite resident ComponentName/Integer key lowerings of the SAME Core HashMap.
//! Only this CoreOj crate instantiates its table algorithm. Callers retain each
//! actual key/value object; immutable key facts are supplied by its original
//! allocating owner, not another object table or caller-owned map algorithm.
use crate::native_integer_hash_map::{HashMap,Key};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{cmp::Ordering,mem::ManuallyDrop,sync::Arc};

struct Object{reference:ManuallyDrop<Reference>}
impl Object{
    fn new(reference:&Reference)->Self{Self{
        reference:ManuallyDrop::new(reference.clone())}}
}
impl Drop for Object{fn drop(&mut self){unsafe{
    ManuallyDrop::drop(&mut self.reference);
}}}
// Retained original key and its code are lifetime fields, not a hash/equality input.
struct Component{_object:Object,package:Vec<u16>,class:Vec<u16>,hash:i32}
#[derive(Clone)]
struct ComponentKey(Arc<Component>);
impl PartialEq for ComponentKey{fn eq(&self,other:&Self)->bool{
    self.0.package==other.0.package&&self.0.class==other.0.class
}}
impl Eq for ComponentKey{}
impl Key for ComponentKey{
    fn class_hash(&self)->i32{self.0.hash}
    fn compare(&self,other:&Self)->Ordering{
        self.0.package.cmp(&other.0.package).then_with(||self.0.class.cmp(&other.0.class))
    }
    fn comparable_order(&self,other:&Self)->Option<Ordering>{Some(self.compare(other))}
}
#[derive(Clone,PartialEq,Eq)]
struct NullableComponentKey(Option<ComponentKey>);
impl Key for NullableComponentKey{
    fn class_hash(&self)->i32{self.0.as_ref().map_or(0,Key::class_hash)}
    fn compare(&self,other:&Self)->Ordering{match(&self.0,&other.0){
        (None,None)=>Ordering::Equal,(None,Some(_))=>Ordering::Less,(Some(_),None)=>Ordering::Greater,
        (Some(first),Some(second))=>first.compare(second),
    }}
    fn comparable_order(&self,other:&Self)->Option<Ordering>{if self.0.is_some()&&other.0.is_some(){Some(self.compare(other))}else{None}}
}
/// A synchronously rooted value loan; both references retain their SAME objects.
pub struct Value(Arc<Object>);
impl Value{
    /// Borrows the same original object while this complete value/code loan lives.
    pub fn as_reference(&self)->&Reference{&self.0.reference}
}
impl Clone for Value{fn clone(&self)->Self{Self(self.0.clone())}}
/// Same original HashMap instance, specialized for actual Comparable ComponentName keys.
/// V is only Arc<Object>; its Clone increments a resident counter, never Reference::retain.
pub struct ComponentMap(HashMap<NullableComponentKey,Arc<Object>>);
impl ComponentMap{
    /// Original HashMap() with a lazy table; no key/value storage is prefilled.
    pub fn new()->Self{Self(unsafe { HashMap::new() })}
    /// Original null key for HashSet's map-backed null membership. This is not
    /// a fabricated ComponentName or another side table/set.
    pub fn null_key()->ComponentInput{ComponentInput(NullableComponentKey(None))}
    /// # Safety
    /// Strings/hash describe exactly this original immutable ComponentName.
    /// Its resident counters are Send+Sync, and code covers release RETURN.
    pub unsafe fn key(object:&Reference,package:&[u16],class:&[u16],hash:i32)->Result<ComponentInput,CallbackFailure>{
        let mut retained_package=Vec::new();retained_package.try_reserve_exact(package.len())
            .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        retained_package.extend_from_slice(package);
        let mut retained_class=Vec::new();retained_class.try_reserve_exact(class.len())
            .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        retained_class.extend_from_slice(class);
        Ok(ComponentInput(NullableComponentKey(Some(ComponentKey(Arc::new(Component{_object:Object::new(object),
            package:retained_package,class:retained_class,hash}))))))
    }
    /// Same original table probe with this canonical immutable key.
    pub fn contains_key(&self,key:&ComponentInput)->bool{
        self.0.get_key(&key.0).is_some()
    }
    /// Same original put. A distinct incoming object/code guard remains live
    /// through table growth, duplicate retirement, error construction and unlock.
    pub fn put(&self,key:&ComponentInput,value:&Reference)
        ->Result<Option<Value>,CallbackFailure>{
        let incoming=Arc::new(Object::new(value));
        // Caller key and local incoming remain strong outside the guard. Growth
        // only clones resident Arcs; neither failed put nor old backing-array
        // retirement can make a foreign release final under this storage loan.
        let result=self.0.put(key.0.clone(),incoming.clone());
        let result=result.map(|old|old.map(Value));
        // This is not a redundant clone: it prevents final release during put.
        // Preserve that original guard through failure creation, after unlock.
        drop(incoming);
        result
    }
}
impl Default for ComponentMap{fn default()->Self{Self::new()}}
/// Constructor-issued canonical ComponentName key/null, not another ComponentName.
pub struct ComponentInput(NullableComponentKey);

#[derive(Clone)]
// Keep the SAME boxed Integer and code even though its immutable number is cached.
struct IntegerKey{value:i32,_object:Arc<Object>}
impl PartialEq for IntegerKey{fn eq(&self,other:&Self)->bool{self.value==other.value}}
impl Eq for IntegerKey{}
impl Key for IntegerKey{
    fn class_hash(&self)->i32{self.value}
    fn compare(&self,other:&Self)->Ordering{self.value.cmp(&other.value)}
    fn comparable_order(&self,other:&Self)->Option<Ordering>{Some(self.compare(other))}
}
/// Original lazy action-key HashMap; the original Integer.valueOf key is retained.
/// V is Arc<Object>, with no foreign callback during its Clone.
pub struct IntegerMap(HashMap<IntegerKey,Arc<Object>>);
impl IntegerMap{
    /// Original HashMap() retains lazy empty-table construction.
    pub fn new()->Self{Self(unsafe { HashMap::new() })}
    /// # Safety
    /// The integer value is issued by the allocating Integer owner for this key.
    pub unsafe fn put(&self,key:&Reference,number:i32,value:&Reference)
        ->Result<Option<Value>,CallbackFailure>{
        let key=IntegerKey{value:number,_object:Arc::new(Object::new(key))};
        let incoming=Arc::new(Object::new(value));
        let result=self.0.put(key.clone(),incoming.clone());
        let result=result.map(|old|old.map(Value));
        // Both original inputs must remain independently held until after the
        // table guard and error construction. Preserve reverse local-drop order.
        drop(incoming);
        drop(key);
        result
    }
}
impl Default for IntegerMap{fn default()->Self{Self::new()}}
