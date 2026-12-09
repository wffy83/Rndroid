// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same Core declared-object HashMap for the actual resident Framework caller.
//! C/SDK keys keep their actual object-domain/code contract; this profile owns no table.
use super::*;

/// This operation's original key and virtual hash/equality, without a query allocation.
#[derive(Clone)]
pub struct ResidentKey{object:Reference,hash:i32,equals:Equals}
impl ResidentKey{
    /// # Safety
    /// Object is the actual resident Send+Sync allocation authorized by equals.
    /// Hash is this operation's original virtual hash, not a cached mutable copy.
    /// None code is only for process-resident producers; other captures retain
    /// independent supplying code through callback and final object release RETURN.
    pub unsafe fn new(object:&Reference,hash:i32,equals:Equals)->Self{
        Self{object:object.clone(),hash,equals}
    }
    /// Borrows the same original key allocation, not a query or entry envelope.
    pub fn object(&self)->&Reference{&self.object}
    fn query(key:Option<&Self>)->BorrowedQuery<'_>{BorrowedQuery{
        object:key.map(|key|&key.object),hash:key.map_or(0,|key|key.hash),
        equals:key.map(|key|key.equals),
    }}
    fn from_stored(key:&MapKey)->Option<Self>{key.0.as_ref().map(|key|Self{
        object:(*key.object).clone(),hash:key.hash,equals:key.equals,
    })}
}

/// Same original value loan, retaining its actual object, external source and code.
#[derive(Clone)]
pub struct ResidentValue(Arc<Value>);

// Construction requires a resident object and a worker-safe original source.
// Only the raw descriptor inside this registered value stays erased.
unsafe impl Send for ResidentValue {}
unsafe impl Sync for ResidentValue {}
impl ResidentValue{
    /// # Safety
    /// Object is the actual resident Send+Sync value, not a storage-wrapper address.
    /// Source is its original strong capture; optional code is independent and
    /// stays held until foreign object/source destruction has completely returned.
    pub unsafe fn new(object:&Reference,source:Option<&Reference>)->Self{
        Self(Arc::new(Value{object:ManuallyDrop::new(object.clone()),
            source:ManuallyDrop::new(source.cloned())}))
    }
    /// Borrows the original value allocation.
    pub fn object(&self)->&Reference{&self.0.object}
    /// Borrows the same external declaring-field capture.
    pub fn source(&self)->Option<&Reference>{self.0.source.as_ref()}
}

/// The same default HashMap object and Core algorithm, with no Framework table copy.
#[derive(Clone)]
pub struct ResidentMap{object:Arc<Object>}

// This issuer never exposes Object or its String-key SDK operations. Every
// insertion uses a resident key and a ResidentValue, so final table retirement
// can release them on the thread that held the last published map lease.
unsafe impl Send for ResidentMap {}
unsafe impl Sync for ResidentMap {}
impl ResidentMap{
    /// Original default constructor, leaving its first table unallocated.
    pub fn new()->Self{Self{object:Arc::new(Object{map:std::sync::Mutex::new(Storage::Empty),
        mod_count:std::sync::atomic::AtomicU32::new(0)})}}
    /// # Safety
    /// Caller retains its original monitor and this key's actual resident contract.
    /// Core borrows the operation and returns the matched original Node's value.
    pub unsafe fn get(&self,key:Option<&ResidentKey>)->Result<Option<ResidentValue>,CallbackFailure>{
        get_value(&self.object,&ResidentKey::query(key)).map(|value|value.map(ResidentValue))
    }
    /// # Safety
    /// Same serialized original domain. Only Core's real newNode stores an owned
    /// key; query, equality, failed put and previous-value retirement retain sources.
    pub unsafe fn put(&self,key:Option<&ResidentKey>,value:Option<&ResidentValue>)
        ->Result<Option<ResidentValue>,CallbackFailure>{
        put(&self.object,&ResidentKey::query(key),value.map(|value|value.0.clone()))
            .map(|value|value.map(ResidentValue))
    }
    /// # Safety
    /// Same serialization and original query. Core removes the matched original
    /// Node, retaining its value and any detached-node/source loans through RETURN.
    pub unsafe fn remove(&self,key:Option<&ResidentKey>)->Result<Option<ResidentValue>,CallbackFailure>{
        remove_value(&self.object,&ResidentKey::query(key)).map(|value|value.map(ResidentValue))
    }
    /// Original entrySet iterator over the same Core node/table cursor.
    /// # Safety
    /// Caller preserves the original synchronized iteration contract.
    pub unsafe fn entry_iterator(&self)->ResidentEntryIterator{
        ResidentEntryIterator{inner:NodeIterator::new(self.object.clone())}
    }
}
impl Default for ResidentMap{fn default()->Self{Self::new()}}

/// Original key and current value read from the same node at this next() operation.
pub struct ResidentEntry{
    /// Actual nullable key, with its independent supplying code.
    pub key:Option<ResidentKey>,
    /// Actual nullable value, retaining its own source/code loan.
    pub value:Option<ResidentValue>,
}
/// Thin projection of Core's original next/current/index and structural version.
pub struct ResidentEntryIterator{inner:NodeIterator}
impl ResidentEntryIterator{
    /// Original hasNext observes next without adding a structural-version check.
    pub fn has_next(&self)->bool{self.inner.has_next()}
    /// # Safety
    /// Original caller serializes iteration. Core performs CME/NSEE/node reads;
    /// returned key/value references remain live across callbacks and retirement.
    pub unsafe fn next_entry(&mut self)->Result<ResidentEntry,CallbackFailure>{
        let (key,value)=self.inner.next_entry()?;
        Ok(ResidentEntry{key:ResidentKey::from_stored(&key),value:value.map(ResidentValue)})
    }
}
