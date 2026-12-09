// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure default-constructor/reached-remove SDK; no HashMap algorithm or owner state is copied.
#![deny(missing_docs)]
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
/// Same original Object with an independent declaration-code lease, not a new
/// key/value identity. Use under the original caller's outward object root.
pub struct ObjectValue{object:ManuallyDrop<Reference>}
impl ObjectValue{
    /// Borrow the original key/value allocation throughout this loan.
    pub fn as_reference(&self)->&Reference{&self.object}
    unsafe fn borrowed(object:*const Reference)->Option<Self>{
        object.as_ref().map(|object|Self{object:ManuallyDrop::new(object.clone())})
    }
}
impl Clone for ObjectValue{fn clone(&self)->Self{
    Self{object:ManuallyDrop::new((*self.object).clone())}
}}
impl Drop for ObjectValue{fn drop(&mut self){unsafe{ManuallyDrop::drop(&mut self.object);}}}
extern "C" {
    fn native_hash_map_sdk_new(output: *mut Reference) -> *mut c_void;
    fn native_hash_map_sdk_new_from_objects(source:*const Reference,output:*mut Reference)->*mut c_void;
    fn native_hash_map_sdk_remove(reference: *const Reference, key: *const Reference,
        class_hash: i32, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const Reference)) -> *mut c_void;
    fn native_hash_map_sdk_put_string(reference: *const Reference, key: *const u16,
        length: usize, value: *const Reference, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const Reference)) -> *mut c_void;
    fn native_hash_map_sdk_get_string(reference: *const Reference, key: *const u16,
        length: usize, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const Reference)) -> *mut c_void;
    fn native_hash_map_sdk_compute_if_absent_string(reference:*const Reference,key:*const u16,length:usize,
        mapping_context:*mut c_void,mapping:unsafe extern "C" fn(*mut c_void,*mut bool,*mut Reference)->*mut c_void,
        context:*mut c_void,receive:unsafe extern "C" fn(*mut c_void,*const Reference))->*mut c_void;
    fn native_hash_map_sdk_remove_string(reference:*const Reference,key:*const u16,length:usize,
        context:*mut c_void,receive:unsafe extern "C" fn(*mut c_void,*const Reference))->*mut c_void;
    fn native_hash_map_sdk_string_keys(reference: *const Reference, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool) -> *mut c_void;
    fn native_hash_map_sdk_compute_if_absent_object(reference:*const Reference,key:*const ObjectKey,
        mapping_context:*mut c_void,
        mapping:Option<unsafe extern "C" fn(*mut c_void,*const Reference,*mut bool,*mut Reference)->*mut c_void>,
        context:*mut c_void,receive:Receive)->*mut c_void;
    fn native_hash_map_sdk_remove_object(reference:*const Reference,key:*const ObjectKey,
        context:*mut c_void,receive:Receive)->*mut c_void;
    fn native_hash_map_sdk_get_object(reference:*const Reference,key:*const ObjectKey,
        context:*mut c_void,receive:Receive)->*mut c_void;
    fn native_hash_map_sdk_put_object(reference:*const Reference,key:*const ObjectKey,
        value:*const Reference,context:*mut c_void,receive:Receive)->*mut c_void;
    fn native_hash_map_sdk_clear_objects(reference:*const Reference)->*mut c_void;
    fn native_hash_map_sdk_put_all_objects(reference:*const Reference,source:*const Reference)->*mut c_void;
    fn native_hash_map_sdk_object_entries(reference:*const Reference,context:*mut c_void,
        receive:unsafe extern "C" fn(*mut c_void,*const Reference,*const Reference)->bool)->*mut c_void;
}
type Receive=unsafe extern "C" fn(*mut c_void,*const Reference);
/// Actual Object key declaration for the selected immutable, non-Comparable
/// concrete class. Data is the complete original allocation, not this carrier.
#[repr(C)]
pub struct ObjectKey {
    /// Same original key reference.
    pub object:Reference,
    /// Result of the original key's actual hashCode call.
    pub hash:i32,
    /// Actual equals override; synchronous, non-unwinding, outside table storage.
    pub equals:unsafe extern "C" fn(*const c_void,*const Reference,*mut bool)->*mut c_void,
}
/// Same Core HashMap object, with independent clones of its original reference lease.
#[derive(Clone)]
#[repr(transparent)]
pub struct HashMap(Reference);
impl HashMap {
    /// Original containsKey, not get's nullable value test.
    pub fn contains_object(&self,key:Option<&ObjectKey>)->Result<bool,CallbackFailure>{
        extern "C"{fn native_hash_map_sdk_contains_object(reference:*const Reference,key:*const ObjectKey,out:*mut bool)->*mut c_void;}
        let mut out=false;success(unsafe{native_hash_map_sdk_contains_object(&self.0,key.map_or(std::ptr::null(),|key|key),&mut out)})?;Ok(out)
    }
    /// Original Map.merge with the actual pure keep-first collector lambda.
    /// Incoming value is nonnull and evaluated even for an existing mapping.
    pub fn merge_first_object(&self,key:Option<&ObjectKey>,value:Option<&Reference>)
        ->Result<(),CallbackFailure>{
        extern "C"{fn native_hash_map_sdk_merge_first_object(reference:*const Reference,key:*const ObjectKey,
            value:*const Reference)->*mut c_void;}
        success(unsafe{native_hash_map_sdk_merge_first_object(&self.0,key.map_or(std::ptr::null(),|key|key),
            value.map_or(std::ptr::null(),|value|value))})
    }
    /// Original HashMap(Map), returning a new map with the same key/value
    /// objects in the source's entrySet order and original pre-sizing rules.
    pub fn from_objects(source:Option<&Self>)->Result<Self,CallbackFailure>{
        let mut output=std::mem::MaybeUninit::uninit();
        let failure=unsafe{native_hash_map_sdk_new_from_objects(
            source.map_or(std::ptr::null(),|source|&source.0),output.as_mut_ptr())};
        success(failure).map(|()|Self(unsafe{output.assume_init()}))
    }
    /// Original get on the same table, without creating or inserting a value.
    pub fn get_object(&self,key:Option<&ObjectKey>)->Result<Option<ObjectValue>,CallbackFailure>{
        let mut output=None;
        let failure=unsafe{native_hash_map_sdk_get_object(&self.0,key.map_or(std::ptr::null(),|key|key),
            (&mut output as *mut Option<ObjectValue>).cast(),receive)};
        success(failure).map(|()|output)
    }
    /// Original put, returning the same previous nullable value. Its key and
    /// value declaration-code leases survive all final object release returns.
    pub fn put_object(&self,key:Option<&ObjectKey>,value:Option<&Reference>)
        ->Result<Option<ObjectValue>,CallbackFailure>{
        let mut output=None;
        let failure=unsafe{native_hash_map_sdk_put_object(&self.0,key.map_or(std::ptr::null(),|key|key),
            value.map_or(std::ptr::null(),|value|value),
            (&mut output as *mut Option<ObjectValue>).cast(),receive)};
        success(failure).map(|()|output)
    }
    /// Original computeIfAbsent with its actual table pre-resize, head insertion,
    /// nullable mapping result and structural-change check after the callback.
    pub fn compute_if_absent_object(&self,key:Option<&ObjectKey>,
        mapping:impl FnOnce()->Result<Option<Reference>,CallbackFailure>)
        ->Result<Option<ObjectValue>,CallbackFailure>{
        // API: M:java.util.Map#computeIfAbsent(K,java.util.function.Function<?superK,?extendsV>)
        unsafe extern "C" fn apply<F:FnOnce()->Result<Option<Reference>,CallbackFailure>>(
            context:*mut c_void,_key:*const Reference,present:*mut bool,output:*mut Reference)->*mut c_void{
            let mapping=(*context.cast::<Option<F>>()).take().expect("synchronous mapping invoked once");
            match mapping(){Ok(value)=>{present.write(value.is_some());if let Some(value)=value{output.write(value);}
                std::ptr::null_mut()},Err(original)=>original.into_owned_handle()}
        }
        fn invoke<F:FnOnce()->Result<Option<Reference>,CallbackFailure>>(map:&HashMap,key:Option<&ObjectKey>,
            mapping:F)->Result<Option<ObjectValue>,CallbackFailure>{
            let mut mapping=Some(mapping);let mut output=None;
            let failure=unsafe{native_hash_map_sdk_compute_if_absent_object(&map.0,
                key.map_or(std::ptr::null(),|key|key),(&mut mapping as *mut Option<F>).cast(),Some(apply::<F>),
                (&mut output as *mut Option<ObjectValue>).cast(),receive)};
            success(failure).map(|()|output)
        }
        invoke(self,key,mapping)
    }
    /// Original remove on this same table; no copied caller-side map.
    pub fn remove_object(&self,key:Option<&ObjectKey>)->Result<Option<ObjectValue>,CallbackFailure>{
        let mut output=None;
        let failure=unsafe{native_hash_map_sdk_remove_object(&self.0,key.map_or(std::ptr::null(),|key|key),
            (&mut output as *mut Option<ObjectValue>).cast(),receive)};
        success(failure).map(|()|output)
    }
    /// Original clear preserves table capacity and threshold.
    pub fn clear_objects(&self)->Result<(),CallbackFailure>{
        success(unsafe{native_hash_map_sdk_clear_objects(&self.0)})
    }
    /// Original putAll pre-sizes this same map before inserting the source's
    /// real entrySet sequence, rather than repeated consumer-side put calls.
    pub fn put_all_objects(&self,source:&Self)->Result<(),CallbackFailure>{
        success(unsafe{native_hash_map_sdk_put_all_objects(&self.0,&source.0)})
    }
    /// Immediate entrySet traversal of the same key/list allocations.
    /// # Safety
    /// Caller prevents structural mutation for this original serialized view;
    /// no entrySet identity or mutable Entry object escapes this projection.
    pub unsafe fn object_entries_serialized(&self)->Result<Vec<(Option<ObjectValue>,Option<ObjectValue>)>,CallbackFailure>{
        // API: M:java.util.Map#entrySet()
        unsafe extern "C" fn collect(context:*mut c_void,key:*const Reference,
            value:*const Reference)->bool{
            let output=&mut *context.cast::<Vec<(Option<ObjectValue>,Option<ObjectValue>)>>();
            if output.try_reserve(1).is_err(){return false;}
            output.push((ObjectValue::borrowed(key),ObjectValue::borrowed(value)));true
        }
        let mut output=Vec::new();
        let failure=native_hash_map_sdk_object_entries(&self.0,
            (&mut output as *mut Vec<(Option<ObjectValue>,Option<ObjectValue>)>).cast(),collect);
        success(failure).map(|()|output)
    }
    /// Original put with the selected String key and same nullable Object value.
    /// No APP map algorithm or entry ordering is duplicated by this SDK.
    pub fn put_string(&self, key: &[u16], value: Option<&Reference>)
        -> Result<Option<Reference>, CallbackFailure> {
        // API: M:java.util.Map#put(K,V)
        unsafe extern "C" fn receive(context: *mut c_void, value: *const Reference) {
            *context.cast::<Option<Reference>>() = value.as_ref().cloned();
        }
        let mut output = None;
        let failure = unsafe { native_hash_map_sdk_put_string(&self.0, key.as_ptr(), key.len(),
            value.map_or(std::ptr::null(), |value| value),
            (&mut output as *mut Option<Reference>).cast(), receive) };
        if failure.is_null() { Ok(output) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Original get with a String key, retaining the selected nullable Object result.
    pub fn get_string(&self, key: &[u16]) -> Result<Option<Reference>, CallbackFailure> {
        // API: M:java.util.Map#get(Object)
        unsafe extern "C" fn receive(context: *mut c_void, value: *const Reference) {
            *context.cast::<Option<Reference>>() = value.as_ref().cloned();
        }
        let mut output = None;
        let failure = unsafe { native_hash_map_sdk_get_string(&self.0, key.as_ptr(), key.len(),
            (&mut output as *mut Option<Reference>).cast(), receive) };
        if failure.is_null() { Ok(output) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Same computeIfAbsent, not get followed by ordinary tail-inserting put.
    pub fn compute_if_absent_string(&self,key:&[u16],mapping:impl FnOnce()->Result<Option<Reference>,CallbackFailure>)
        ->Result<Option<Reference>,CallbackFailure>{
        // API: M:java.util.Map#computeIfAbsent(K,java.util.function.Function<?superK,?extendsV>)
        unsafe extern "C" fn apply<F:FnOnce()->Result<Option<Reference>,CallbackFailure>>(
            context:*mut c_void,present:*mut bool,output:*mut Reference)->*mut c_void{
            match (*context.cast::<Option<F>>()).take().expect("synchronous mapping called once")(){
                Ok(value)=>{present.write(value.is_some());if let Some(value)=value{output.write(value);}std::ptr::null_mut()},
                Err(original)=>original.into_owned_handle()}
        }
        // API: M:java.util.Map#computeIfAbsent(K,java.util.function.Function<?superK,?extendsV>)
        unsafe extern "C" fn collect(context:*mut c_void,value:*const Reference){*context.cast::<Option<Reference>>()=value.as_ref().cloned();}
        fn invoke<F:FnOnce()->Result<Option<Reference>,CallbackFailure>>(map:&HashMap,key:&[u16],mapping:F)
            ->Result<Option<Reference>,CallbackFailure>{
            let mut mapping=Some(mapping);let mut output=None;
            let failure=unsafe{native_hash_map_sdk_compute_if_absent_string(&map.0,key.as_ptr(),key.len(),
                (&mut mapping as *mut Option<F>).cast(),apply::<F>,(&mut output as *mut Option<Reference>).cast(),collect)};
            success(failure).map(|()|output)
        }
        invoke(self,key,mapping)
    }
    /// Original remove returns the same stored nullable String-key value.
    pub fn remove_string(&self,key:&[u16])->Result<Option<Reference>,CallbackFailure>{
        // API: M:java.util.Map#remove(Object)
        unsafe extern "C" fn collect(context:*mut c_void,value:*const Reference){*context.cast::<Option<Reference>>()=value.as_ref().cloned();}
        let mut output=None;
        let failure=unsafe{native_hash_map_sdk_remove_string(&self.0,key.as_ptr(),key.len(),
            (&mut output as *mut Option<Reference>).cast(),collect)};
        success(failure).map(|()|output)
    }

    /// Original keySet iterator's selected String values, in actual table/bin order.
    /// This view's issuer makes no structural map mutations after its acquisition.
    pub fn string_keys(&self) -> Result<Vec<Vec<u16>>, CallbackFailure> {
        // API: M:java.util.Map#keySet()
        unsafe extern "C" fn receive(context: *mut c_void, key: *const u16, length: usize) -> bool {
            let output = &mut *context.cast::<Vec<Vec<u16>>>();
            let mut value = Vec::new();
            if output.try_reserve(1).is_err() || value.try_reserve_exact(length).is_err() { return false; }
            if length != 0 { value.extend_from_slice(std::slice::from_raw_parts(key, length)); }
            output.push(value);
            true
        }
        let mut keys = Vec::new();
        let failure = unsafe { native_hash_map_sdk_string_keys(&self.0,
            (&mut keys as *mut Vec<Vec<u16>>).cast(), receive) };
        if failure.is_null() { Ok(keys) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original empty constructor, not a Rust APP map or a null placeholder.
    pub fn new() -> Result<Self, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_hash_map_sdk_new(output.as_mut_ptr()) };
        if !failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(failure) }); }
        Ok(Self(unsafe { output.assume_init() }))
    }
    /// Borrow of the same allocating-owner reference, without its private layout.
    pub fn as_reference(&self) -> &Reference { &self.0 }
    /// Original remove first calls this same key's actual class hashCode, even
    /// when the table is empty. Null skips that virtual call. The reached
    /// constructor/reset path has no mutation/Animator producer; an occupied
    /// bucket remains an explicit unpaired boundary, not a fabricated null.
    pub fn remove(&self, key: Option<&Reference>,
        hash_code: impl FnOnce() -> Result<i32, CallbackFailure>)
        -> Result<Option<Reference>, CallbackFailure> {
        let hash = if key.is_some() { hash_code()? } else { 0 };
        // API: M:java.util.Map#remove(Object)
        unsafe extern "C" fn receive(context: *mut c_void, value: *const Reference) {
            *context.cast::<Option<Reference>>() = value.as_ref().cloned();
        }
        let mut output: Option<Reference> = None;
        let failure = unsafe { native_hash_map_sdk_remove(&self.0,
            key.map_or(std::ptr::null(), |key| key), hash,
            (&mut output as *mut Option<Reference>).cast(), receive) };
        if failure.is_null() { Ok(output) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
}
/// Same original HashMap with only resident keys and values in storage.
/// Its opaque lease may retire on a worker, while callers still serialize
/// original Java compound operations and iteration.
#[derive(Clone)]
pub struct ResidentHashMap(SharedReference);
impl ResidentHashMap {
    /// Constructs an empty original map with no borrowed or local entries.
    pub fn new() -> Result<Self, CallbackFailure> {
        let HashMap(object) = HashMap::new()?;
        Ok(Self(unsafe { SharedReference::from_owned(object) }))
    }

    fn map(&self) -> &HashMap {
        // Both SDK wrappers are transparent over the original Reference.
        // This borrowed local view cannot escape or admit untyped entries.
        unsafe { &*std::ptr::from_ref(self.0.as_reference()).cast::<HashMap>() }
    }

    /// Copies the original map with its same resident element leases.
    pub fn from_objects(source: Option<&Self>) -> Result<Self, CallbackFailure> {
        let HashMap(object) = HashMap::from_objects(source.map(Self::map))?;
        Ok(Self(unsafe { SharedReference::from_owned(object) }))
    }

    /// Tests key membership even when the stored value is null.
    pub fn contains_object(&self, key: Option<&ObjectKey>) -> Result<bool, CallbackFailure> {
        self.map().contains_object(key)
    }

    /// Reads the original nullable value through a synchronous query key.
    pub fn get_object(&self, key: Option<&ObjectKey>) -> Result<Option<ObjectValue>, CallbackFailure> {
        self.map().get_object(key)
    }

    /// Inserts the original key and value with the same HashMap order.
    /// # Safety
    /// Stored key, its virtuals, and the stored value have resident Send+Sync
    /// operations. Their code and retirement obligations cover any worker.
    pub unsafe fn put_object(&self, key: Option<&ObjectKey>, value: Option<&Reference>)
        -> Result<Option<ObjectValue>, CallbackFailure> {
        self.map().put_object(key, value)
    }

    /// Keeps the first value at the original Map.merge call site.
    /// # Safety
    /// The key and input value satisfy the same resident contract as put_object.
    pub unsafe fn merge_first_object(&self, key: Option<&ObjectKey>, value: Option<&Reference>)
        -> Result<(), CallbackFailure> {
        self.map().merge_first_object(key, value)
    }

    /// Runs the original map computation with a resident result.
    ///
    /// # Safety
    /// The stored key and its operations satisfy the same contract as put_object.
    pub unsafe fn compute_if_absent_object(
        &self,
        key: Option<&ObjectKey>,
        mapping: impl FnOnce() -> Result<Option<SharedReference>, CallbackFailure>,
    ) -> Result<Option<ObjectValue>, CallbackFailure> {
        self.map().compute_if_absent_object(key, || {
            mapping().map(|value| value.map(SharedReference::into_reference))
        })
    }

    /// Copies the same resident entries in the original map's iteration order.
    pub fn put_all_objects(&self, source: &Self) -> Result<(), CallbackFailure> {
        self.map().put_all_objects(source.map())
    }

    /// Removes the same mapping using the actual synchronous query key.
    pub fn remove_object(&self, key: Option<&ObjectKey>) -> Result<Option<ObjectValue>, CallbackFailure> {
        self.map().remove_object(key)
    }

    /// Original nullable remove with the original key hash invocation.
    pub fn remove(&self, key: Option<&Reference>, hash_code: impl FnOnce() -> Result<i32, CallbackFailure>)
        -> Result<Option<Reference>, CallbackFailure> {
        self.map().remove(key, hash_code)
    }

    /// Clears the same original map and retains its backing capacity.
    pub fn clear_objects(&self) -> Result<(), CallbackFailure> {
        self.map().clear_objects()
    }

    /// Traverses the same original entrySet order.
    /// # Safety
    /// The original caller serializes this traversal with structural changes.
    pub unsafe fn object_entries_serialized(&self)
        -> Result<Vec<(Option<ObjectValue>, Option<ObjectValue>)>, CallbackFailure> {
        self.map().object_entries_serialized()
    }
}
// API: M:java.util.Map#get(Object)
unsafe extern "C" fn receive(context:*mut c_void,value:*const Reference){
    *context.cast::<Option<ObjectValue>>()=ObjectValue::borrowed(value);
}
fn success(failure:*mut c_void)->Result<(),CallbackFailure>{
    if failure.is_null(){Ok(())}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
}
