// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! WeakHashMap's original identity-key bucket representation. Its Android
//! consumer stores the actual Weak key in V and supplies its current liveness;
//! no key root, reference-processing thread or shared map is created here.
//! Only the reached initial-capacity/put/remove/entry iteration is exposed.

/// Canonical weak-key and returned-value metadata of this original map.
pub mod weak_api;
mod sdk_owner;

struct Entry<V> { identity: usize, hash: usize, value: V }

/// One original WeakHashMap instance. Key identity must be that of the actual
/// immutable object allocation, not a native resource handle or a new cookie.
pub struct IdentityMap<V> { buckets: Vec<Vec<Entry<V>>>, size: usize, threshold: usize,mod_count:i32 }
/// Original put may fail during resize AFTER installing its new entry. A
/// Native field publisher must not roll that Android prefix back on error.
pub struct PutFailure{
    /// Whether original insertion already became visible before growth failed.
    pub stored:bool,
}
impl<V> IdentityMap<V> {
    /// Original positive initial-capacity constructor and default load factor.
    pub fn with_capacity(capacity: usize) -> Self {
        Self::try_with_capacity(capacity).expect("WeakHashMap allocation")
    }
    /// Fallible original table allocation, preserving the original capacity rounding.
    pub fn try_with_capacity(capacity:usize)->Result<Self,std::collections::TryReserveError>{
        let capacity = capacity.clamp(1, 1 << 30).next_power_of_two();
        let mut buckets=Vec::new();buckets.try_reserve_exact(capacity)?;buckets.resize_with(capacity,Vec::new);
        Ok(Self { buckets,size: 0, threshold: capacity * 3 / 4,mod_count:0 })
    }
    fn hash(identity: usize) -> usize {
        let mut hash = identity as u32;
        hash ^= (hash >> 20) ^ (hash >> 12);
        (hash ^ (hash >> 7) ^ (hash >> 4)) as usize
    }
    /// Original getTable/size stale-entry removal. The predicate never retains
    /// a key, matching the consumer's Weak-reference clearing rather than GC.
    pub fn expunge(&mut self, live: impl Fn(&V) -> bool) {
        self.expunge_retiring(&live, &mut drop::<V>);
    }
    // The MAIN API owner defers actual foreign value Drop until its RefCell
    // borrow ends. The same algorithm serves resident Rust-only consumers.
    fn expunge_retiring(&mut self,live:&dyn Fn(&V)->bool,retire:&mut dyn FnMut(V)) {
        self.size=0;
        for bucket in &mut self.buckets {
            for entry in bucket.extract_if(..,|entry|!live(&entry.value)){retire(entry.value);}
            self.size+=bucket.len();
        }
    }
    /// Count after the caller's original getTable/size expunge point.
    pub fn len(&self) -> usize { self.size }
    /// Whether the table currently has no entries.
    pub fn is_empty(&self) -> bool { self.size == 0 }
    /// Same stored node value; replacement leaves that node's iteration place.
    pub fn get(&self, identity: usize) -> Option<&V> {
        let hash = Self::hash(identity);
        self.buckets[hash & (self.buckets.len() - 1)].iter()
            .find(|entry| entry.hash == hash && entry.identity == identity)
            .map(|entry| &entry.value)
    }
    /// Original put prepends a new bucket entry, resizing at size>=threshold.
    /// Its selected V remains weak and must not execute foreign key callbacks.
    pub fn put(&mut self, identity: usize, value: V, live: impl Fn(&V) -> bool) -> Option<V> {
        self.try_put(identity,value,live).unwrap_or_else(|_|panic!("WeakHashMap allocation"))
    }
    /// Same original insertion/replacement, reporting its already-stored failure prefix.
    pub fn try_put(&mut self,identity:usize,value:V,live:impl Fn(&V)->bool)->Result<Option<V>,PutFailure>{
        self.try_put_retiring(identity,value,&live,&mut drop::<V>)
    }
    fn try_put_retiring(&mut self,identity:usize,value:V,live:&dyn Fn(&V)->bool,
        retire:&mut dyn FnMut(V))->Result<Option<V>,PutFailure>{
        self.expunge_retiring(live,retire);
        let hash = Self::hash(identity);
        let index = hash & (self.buckets.len() - 1);
        if let Some(entry) = self.buckets[index].iter_mut()
            .find(|entry| entry.hash == hash && entry.identity == identity) {
            return Ok(Some(std::mem::replace(&mut entry.value, value)));
        }
        self.mod_count=self.mod_count.wrapping_add(1);
        self.buckets[index].try_reserve(1).map_err(|_|PutFailure{stored:false})?;
        self.buckets[index].insert(0, Entry { identity, hash, value });
        self.size += 1;
        if self.size >= self.threshold { self.try_resize(live,retire).map_err(|_|PutFailure{stored:true})?; }
        Ok(None)
    }
    /// Original remove leaves all other chain entries in their existing order.
    pub fn remove(&mut self, identity: usize, live: impl Fn(&V) -> bool) -> Option<V> {
        self.remove_retiring(identity,&live,&mut drop::<V>)
    }
    fn remove_retiring(&mut self,identity:usize,live:&dyn Fn(&V)->bool,retire:&mut dyn FnMut(V))->Option<V>{
        self.expunge_retiring(live,retire);
        let hash = Self::hash(identity);
        let index = hash & (self.buckets.len() - 1);
        let position = self.buckets[index].iter()
            .position(|entry| entry.hash == hash && entry.identity == identity)?;
        self.size -= 1;
        self.mod_count=self.mod_count.wrapping_add(1);
        Some(self.buckets[index].remove(position).value)
    }
    /// Original HashIterator visits buckets from highest to lowest index and
    /// each chain head to tail. Caller keeps only the iterator's current key
    /// strong, not all weak keys in a subsequent ArrayList of these nodes.
    pub fn values_in_entry_order(&self) -> impl Iterator<Item=&V> {
        self.buckets.iter().rev().flat_map(|bucket| bucket.iter().map(|entry| &entry.value))
    }
    fn try_resize(&mut self, live: &dyn Fn(&V) -> bool, retire:&mut dyn FnMut(V))->Result<(),std::collections::TryReserveError> {
        self.expunge_retiring(live,retire); // Original resize starts with getTable().
        let old_capacity = self.buckets.len();
        if old_capacity == 1 << 30 { self.threshold = i32::MAX as usize; return Ok(()); }
        let new_capacity=old_capacity*2;
        let mut next=Vec::new();next.try_reserve_exact(new_capacity)?;next.resize_with(new_capacity,Vec::new);
        // Native bucket storage is allocated before moving any old entry.
        // Its failure is the original newTable allocation prefix: the newly
        // installed map entry/size/modCount remain in the SAME old table.
        let mut counts=Vec::new();counts.try_reserve_exact(new_capacity)?;counts.resize(new_capacity,0usize);
        for bucket in &self.buckets{for entry in bucket{if live(&entry.value){counts[entry.hash&(new_capacity-1)]+=1;}}}
        for (bucket,needed) in next.iter_mut().zip(counts){bucket.try_reserve_exact(needed)?;}
        let mut old=std::mem::replace(&mut self.buckets,next);
        self.transfer_from(&mut old, live,retire);
        if self.size >= self.threshold / 2 {
            self.threshold = old_capacity * 2 * 3 / 4;
        } else {
            self.expunge_retiring(live,retire);
            let mut enlarged = std::mem::replace(&mut self.buckets,old);
            self.transfer_from(&mut enlarged, live,retire);
        }
        Ok(())
    }
    fn transfer_from(&mut self, old: &mut [Vec<Entry<V>>], live: &dyn Fn(&V) -> bool,retire:&mut dyn FnMut(V)) {
        self.size = 0;
        // Original transfer is ascending source bucket, head-to-tail, with
        // each live node prepended to the destination (thus reversing chains).
        for bucket in old.iter_mut() {
            for entry in bucket.drain(..) {
                if live(&entry.value) {
                    let index = entry.hash & (self.buckets.len() - 1);
                    self.buckets[index].insert(0, entry);
                    self.size += 1;
                }else{retire(entry.value);}
            }
        }
    }
}
