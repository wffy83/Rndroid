// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Hashtable's String-key/resident-value path for LinkProperties stacks.
//! Buckets, growth and value enumeration stay in Core, not a Framework shadow map.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
#[cfg(native_framework_libcore)]
use native_core_oj::native_java_lang_string;
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use std::sync::{Arc,Mutex};

struct Entry{hash:i32,key:Arc<Vec<u16>>,value:Reference,next:Option<usize>}
type Table=Arc<Mutex<Vec<Option<usize>>>>;
struct Fields{table:Table,entries:Vec<Entry>,count:i32,threshold:i32,mod_count:i32}
/// Original Hashtable allocation specialized only to immutable String keys and
/// true permanent-platform object values. It does not accept APP image callbacks.
pub struct StringObjectTable{monitor:Monitor,fields:Mutex<Fields>}
fn array(capacity:i32)->Result<Vec<Option<usize>>,CallbackFailure>{
    if capacity<0{return Err(native_throwable_sdk::negative_array_size_message(
        Some(&capacity.to_string().to_utf16_vec())));}
    let mut result=Vec::new();result.try_reserve_exact(capacity as usize)
        .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
    result.resize(capacity as usize,None);Ok(result)
}
fn hash(key:&[u16])->i32{native_java_lang_string::value_hash_code(key)}
fn bucket(hash:i32,length:usize)->usize{(hash&0x7fff_ffff)as usize%length}
impl Fields{
    fn rehash(&mut self)->Result<(),CallbackFailure>{
        const MAX:i32=i32::MAX-8;
        let old_capacity=self.table.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len()as i32;
        let mut capacity=old_capacity.wrapping_shl(1).wrapping_add(1);
        if capacity.wrapping_sub(MAX)>0{
            if old_capacity==MAX{return Ok(());}
            capacity=MAX;
        }
        let next=array(capacity)?;
        self.mod_count=self.mod_count.wrapping_add(1);
        self.threshold=((capacity as f32*0.75).min((MAX+1)as f32))as i32;
        let previous=std::mem::replace(&mut self.table,Arc::new(Mutex::new(next)));
        // Original rehash visits old buckets backwards and prepends each old
        // chain entry into the new bucket. No object/key is copied or released.
        let previous=previous.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut next=self.table.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for head in previous.iter().rev(){
            let mut current=*head;
            while let Some(index)=current{
                let entry=&mut self.entries[index];current=entry.next;
                let slot=bucket(entry.hash,next.len());
                entry.next=next[slot];next[slot]=Some(index);
            }
        }
        Ok(())
    }
}
impl StringObjectTable{
    /// Original Hashtable(): eleven buckets. Android's constructor threshold
    /// deliberately ignores its default load factor until the first rehash.
    pub fn new()->Result<Arc<Self>,CallbackFailure>{
        let monitor=Monitor::new();let table=Arc::new(Mutex::new(array(11)?));
        Ok(Arc::new(Self{monitor,fields:Mutex::new(Fields{table,entries:Vec::new(),
            count:0,threshold:11,mod_count:0})}))
    }
    /// Original synchronized put; replacement returns the same prior object.
    /// All retiring references escape the short storage lock before release.
    /// # Safety
    /// value owns the same canonical Send+Sync payload through its truthful
    /// retain/release operations. Callback code is process-resident.
    pub unsafe fn put_resident(&self,key:Arc<Vec<u16>>,value:Reference)
        ->Result<Option<Reference>,CallbackFailure>{
        let _monitor=self.monitor.enter();
        if value.as_ptr().is_null(){return Err(native_throwable_sdk::null_pointer_failure());}
        let hash=hash(&key);
        let mut fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let(mut slot,mut current)={let table=fields.table.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let slot=bucket(hash,table.len());(slot,table[slot])};
        while let Some(index)=current{
            let entry=&mut fields.entries[index];
            if entry.hash==hash&&entry.key.as_slice()==key.as_slice(){
                return Ok(Some(std::mem::replace(&mut entry.value,value)));
            }
            current=entry.next;
        }
        if fields.count>=fields.threshold{
            fields.rehash()?;
            // addEntry re-evaluates the same original String hash after growth.
            slot=bucket(self::hash(&key),fields.table.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len());
        }
        // This is storage for original internal HashtableEntry nodes, not a
        // second Android collection. A failed entry allocation keeps any rehash.
        if fields.entries.try_reserve(1).is_err(){drop(fields);return Err(native_throwable_sdk::out_of_memory_failure());}
        let index=fields.entries.len();let next=fields.table.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[slot];
        fields.entries.push(Entry{hash,key,value,next});
        fields.table.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[slot]=Some(index);
        fields.count=fields.count.wrapping_add(1);fields.mod_count=fields.mod_count.wrapping_add(1);
        Ok(None)
    }
    /// Original values().toArray(): its synchronized collection holds this
    /// same Hashtable monitor across size, allocation and descending-bucket
    /// Enumerator traversal. Returned loans retain the exact original values.
    pub fn values_array(&self)->Result<Vec<Reference>,CallbackFailure>{
        let _monitor=self.monitor.enter();
        let count=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).count;
        let mut values=Vec::new();values.try_reserve_exact(count as usize)
            .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        let fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let table=fields.table.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for head in table.iter().rev(){
            let mut current=*head;
            while let Some(index)=current{
                let entry=&fields.entries[index];values.push(entry.value.clone());current=entry.next;
            }
        }
        Ok(values)
    }
    /// Original synchronized values-view isEmpty, without taking a snapshot.
    pub fn values_is_empty(&self)->bool{
        let _monitor=self.monitor.enter();
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).count==0
    }
    /// Original values().iterator(): captures the SAME bucket array and initial
    /// modCount; no array/value copy or extra long-lived Android monitor.
    pub fn values_iterator(self:&Arc<Self>)->ValueIterator{
        let fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let table=(fields.count!=0).then(||fields.table.clone());
        let index=table.as_ref().map_or(0,|table|table.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len());
        ValueIterator{owner:self.clone(),table,index,entry:None,expected_mod_count:fields.mod_count}
    }
}

/// The original Hashtable Enumerator in VALUES/iterator mode. Internal node
/// indices are native storage only; values remain their same original objects.
pub struct ValueIterator{owner:Arc<StringObjectTable>,table:Option<Table>,index:usize,
    entry:Option<usize>,expected_mod_count:i32}
impl ValueIterator{
    /// Original hasMoreElements scan; deliberately no modCount check here.
    pub fn has_next(&mut self)->bool{
        let Some(table)=&self.table else{return false;};
        let table=table.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        while self.entry.is_none()&&self.index>0{self.index-=1;self.entry=table[self.index];}
        self.entry.is_some()
    }
    /// Original iterator next checks modCount BEFORE nextElement scans/advances.
    /// The actual value loan leaves short storage before foreign code can run.
    pub fn next_value(&mut self)->Result<Reference,CallbackFailure>{
        let fields=self.owner.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.table.is_some()&&fields.mod_count!=self.expected_mod_count{
            drop(fields);
            return Err(native_throwable_sdk::concurrent_modification_failure());
        }
        if let Some(table)=&self.table{
            let table=table.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            while self.entry.is_none()&&self.index>0{self.index-=1;self.entry=table[self.index];}
        }
        if let Some(index)=self.entry{
            let entry=&fields.entries[index];self.entry=entry.next;return Ok(entry.value.clone());
        }
        drop(fields);
        Err(native_throwable_sdk::runtime_exception_declared_message("java.util.NoSuchElementException",
            self.table.as_ref().map(|_|"Hashtable Enumerator".to_utf16_vec()).as_deref()))
    }
}
