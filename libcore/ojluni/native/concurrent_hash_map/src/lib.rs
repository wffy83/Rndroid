// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Selected ConcurrentHashMap immutable-key/non-null-Boolean operations.
//! The original table, bins, forwarders and volatile values belong to CoreOj,
//! not to SettingsCache. No iterator, removal, remapping or bulk API is implied.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use std::{ffi::c_void,mem::ManuallyDrop,sync::{Arc,Mutex,MutexGuard,
    atomic::{AtomicBool,AtomicUsize,Ordering}}};

type Equals=unsafe extern "C" fn(*const c_void,*const Reference,*mut bool)->*mut c_void;
#[repr(C)]
/// Original immutable declared key and its actual virtual equality/code metadata.
pub struct Key{
    /// Same canonical original key object.
    pub object:Reference,
    /// Original class hashCode, before ConcurrentHashMap's spread.
    pub hash:i32,
    /// Original key's virtual equality operation, called outside short storage loans.
    pub equals:Equals,
}
struct StoredKey{object:ManuallyDrop<Reference>,hash:u32,equals:Equals}
impl Drop for StoredKey{fn drop(&mut self){unsafe{
    ManuallyDrop::drop(&mut self.object);
}}}
struct Node{key:Arc<StoredKey>,value:AtomicBool}
struct Bin{monitor:Monitor,fields:Mutex<BinFields>}
#[derive(Default)]
struct BinFields{nodes:Vec<Arc<Node>>,forward:Option<Arc<Table>>}
struct Table{bins:Vec<Bin>}
impl Table{
    fn new(capacity:usize)->Result<Arc<Self>,CallbackFailure>{
        let mut bins=Vec::new();bins.try_reserve_exact(capacity).map_err(oom)?;
        for _ in 0..capacity{bins.push(Bin{monitor:Monitor::new(),fields:Mutex::new(BinFields::default())});}
        Ok(Arc::new(Self{bins}))
    }
}
struct Map{table:Mutex<Option<Arc<Table>>>,next_table:Mutex<Option<Arc<Table>>>,count:AtomicUsize,
    resize_disabled:AtomicBool,transfer:Mutex<()>}
fn oom(_:std::collections::TryReserveError)->CallbackFailure{native_throwable_sdk::out_of_memory_failure()}
fn lock<T>(value:&Mutex<T>)->MutexGuard<'_,T>{value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)}
fn boundary(text:&'static str)->CallbackFailure{CallbackFailure::new(std::io::Error::new(
    std::io::ErrorKind::Unsupported,text))}
unsafe fn key(value:*const Key)->Result<Arc<StoredKey>,CallbackFailure>{
    let key=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if key.object.as_ptr().is_null(){return Err(native_throwable_sdk::null_pointer_failure());}
    let hash=key.hash as u32;
    Ok(Arc::new(StoredKey{object:ManuallyDrop::new(key.object.clone()),
        hash:(hash^(hash>>16))&0x7fff_ffff,equals:key.equals}))
}
fn same(query:&StoredKey,stored:&StoredKey)->Result<bool,CallbackFailure>{
    if query.object.as_ptr()==stored.object.as_ptr()&&query.object.retain_operation() as usize==stored.object.retain_operation() as usize
        &&query.object.release_operation() as usize==stored.object.release_operation() as usize{return Ok(true);}
    let mut value=false;
    let failure=unsafe{(query.equals)(query.object.as_ptr(),&*stored.object,&mut value)};
    if failure.is_null(){Ok(value)}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
}
impl Map{
    fn new()->Self{Self{table:Mutex::new(None),next_table:Mutex::new(None),count:AtomicUsize::new(0),
        resize_disabled:AtomicBool::new(false),transfer:Mutex::new(())}}
    fn init_table(&self)->Result<Arc<Table>,CallbackFailure>{
        if let Some(table)=lock(&self.table).clone(){return Ok(table);}
        // sizeCtl's original initialization exclusivity. No foreign callback or
        // release occurs under this native representation lock.
        let _initialization=lock(&self.transfer);
        if let Some(table)=lock(&self.table).clone(){return Ok(table);}
        let table=Table::new(16)?;*lock(&self.table)=Some(table.clone());Ok(table)
    }
    fn get(&self,key:&StoredKey)->Result<Option<bool>,CallbackFailure>{
        let Some(mut table)=lock(&self.table).clone()else{return Ok(None);};
        loop{
            let bin=&table.bins[key.hash as usize&(table.bins.len()-1)];
            let (forward,nodes)={let bin=lock(&bin.fields);(bin.forward.clone(),bin.nodes.clone())};
            if let Some(next)=forward{table=next;continue;}
            for node in nodes{
                if node.key.hash==key.hash&&same(key,&node.key)?{
                    return Ok(Some(node.value.load(Ordering::SeqCst)));
                }
            }
            return Ok(None);
        }
    }
    fn put(&self,key:Arc<StoredKey>,value:bool)->Result<Option<bool>,CallbackFailure>{
        // The incoming key independently covers every foreign release while
        // the original store leaves its short field loans and bin monitor.
        let result=(||{
        let mut table=self.init_table()?;
        loop{
            let bin=&table.bins[key.hash as usize&(table.bins.len()-1)];
            let monitor=bin.monitor.enter();
            let forward={lock(&bin.fields).forward.clone()};
            if let Some(next)=forward{drop(monitor);table=next;continue;}
            let nodes={lock(&bin.fields).nodes.clone()};
            for node in &nodes{
                if node.key.hash==key.hash&&same(&key,&node.key)?{
                    let old=node.value.swap(value,Ordering::SeqCst);drop(monitor);return Ok(Some(old));
                }
            }
            let inserted=Arc::new(Node{key:key.clone(),value:AtomicBool::new(value)});
            {let mut fields=lock(&bin.fields);fields.nodes.try_reserve(1).map_err(oom)?;fields.nodes.push(inserted);}
            drop(monitor);
            let count=self.count.fetch_add(1,Ordering::SeqCst)+1;
            if nodes.len()>=7{
                // TreeBin and its comparable/tie-break path are not selected
                // by the reached Settings keys; never pretend a linked bin is
                // the original tree implementation on that positive branch.
                return Err(boundary("Unpaired: ConcurrentHashMap treeifyBin positive collision branch"));
            }
            if count>=table.bins.len()-(table.bins.len()>>2){self.resize(&table)?;}
            return Ok(None);
        }
        })();
        drop(key);
        result
    }
    fn resize(&self,old:&Arc<Table>)->Result<(),CallbackFailure>{
        let _transfer=lock(&self.transfer);
        if self.resize_disabled.load(Ordering::SeqCst){return Ok(());}
        let current=lock(&self.table).clone().expect("initialized table");
        if !Arc::ptr_eq(&current,old)||old.bins.len()>=1<<30{return Ok(());}
        let pending={lock(&self.next_table).clone()};
        let next=match pending{Some(next)=>next,None=>{
            // transfer's original nextTable allocation catches Throwable and
            // sets sizeCtl=MAX_VALUE; it does not fail the completed put.
            let next=match Table::new(old.bins.len()*2){Ok(next)=>next,Err(_original)=>{
                self.resize_disabled.store(true,Ordering::SeqCst);return Ok(());
            }};
            *lock(&self.next_table)=Some(next.clone());next}};
        for(index,bin)in old.bins.iter().enumerate(){
            let _monitor=bin.monitor.enter();
            if lock(&bin.fields).forward.is_some(){continue;}
            let nodes={lock(&bin.fields).nodes.clone()};
            let(mut low,mut high)=(Vec::new(),Vec::new());
            low.try_reserve_exact(nodes.len()).map_err(oom)?;
            high.try_reserve_exact(nodes.len()).map_err(oom)?;
            for node in nodes{
                if node.key.hash as usize&old.bins.len()==0{low.push(node);}else{high.push(node);}
            }
            // This pair is exclusive to this original old bin. Prepare all
            // allocations before publication; an OOME leaves its old bin
            // usable, while earlier forwarders retain the SAME nextTable.
            let retired_low=std::mem::replace(&mut lock(&next.bins[index].fields).nodes,low);
            let retired_high=std::mem::replace(&mut lock(&next.bins[index+old.bins.len()].fields).nodes,high);
            drop(retired_low);drop(retired_high);
            // Same per-bin forwarding publication before allowing a writer
            // to proceed. A read/writer holding the old table follows it.
            lock(&bin.fields).forward=Some(next.clone());
        }
        let retired=lock(&self.table).replace(next);drop(retired);
        let retired=lock(&self.next_table).take();drop(retired);Ok(())
    }
}
// API: C:java.util.concurrent.ConcurrentHashMap#<init>()
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<Map>());}
// API: C:java.util.concurrent.ConcurrentHashMap#<init>()
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<Map>()));}
unsafe fn map<'a>(value:*const Reference)->Result<&'a Map,CallbackFailure>{
    let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(REFERENCE_CLASS.identity()){
        return Err(boundary("NativeBoundary: original ConcurrentHashMap issuer mismatch"));
    }Ok(&*value.as_ptr().cast::<Map>())
}
fn result(value:Result<(),CallbackFailure>)->*mut c_void{value.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)}
/// Original constructor leaves table null until the first put.
/// # Safety
/// output is exclusive aligned storage, initialized with one owned map only on success.
// API: C:java.util.concurrent.ConcurrentHashMap#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_concurrent_hash_map_sdk_new(output:*mut Reference)->*mut c_void{
    output.write(unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(Map::new())).cast(),retain,release, REFERENCE_CLASS.identity()) });std::ptr::null_mut()
}
/// Primitive result represents the selected non-null Boolean value, not an
/// APP-owned box or a replacement map allocation.
/// # Safety
/// Receiver/query are their same live canonical issuer objects. present and
/// output are exclusive; output is initialized only when present is true.
// API: M:java.util.Map#get(Object)
#[no_mangle]
pub unsafe extern "C" fn native_concurrent_hash_map_sdk_get_boolean(receiver:*const Reference,
    query:*const Key,present:*mut bool,output:*mut bool)->*mut c_void{
    result((||{let key=key(query)?;let value=map(receiver)?.get(&key)?;present.write(value.is_some());
        if let Some(value)=value{output.write(value);}Ok(())})())
}
/// Original containsKey; reads the same current table and key equality operation.
/// # Safety
/// Receiver/query retain their actual issuer and code through the call; output is writable.
// API: M:java.util.Map#containsKey(Object)
#[no_mangle]
pub unsafe extern "C" fn native_concurrent_hash_map_sdk_contains_key(receiver:*const Reference,
    query:*const Key,output:*mut bool)->*mut c_void{
    result((||{let key=key(query)?;output.write(map(receiver)?.get(&key)?.is_some());Ok(())})())
}
/// Original put of a non-null Boolean into this same concurrent map.
/// # Safety
/// Receiver/query and independent code remain live. Outputs are exclusive,
/// and output is initialized only when present reports an original old value.
// API: M:java.util.Map#put(K,V)
#[no_mangle]
pub unsafe extern "C" fn native_concurrent_hash_map_sdk_put_boolean(receiver:*const Reference,
    query:*const Key,value:bool,present:*mut bool,output:*mut bool)->*mut c_void{
    result((||{let key=key(query)?;let old=map(receiver)?.put(key,value)?;present.write(old.is_some());
        if let Some(old)=old{output.write(old);}Ok(())})())
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
