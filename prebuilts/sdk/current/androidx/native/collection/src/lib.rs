// Copyright 2018 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original androidx.collection ArrayMap/SimpleArrayMap selected operations.
//! This APP library is not android.util.ArrayMap and has no Android C API.
//! Baseline: collection-jvm 1.3.0-alpha03 sources, commonMain SimpleArrayMap.kt
//! and jvmMain ArrayMap.java. Only constructor/get/put/values iteration is used.
use std::collections::TryReserveError;
mod long_sparse_array;
pub use long_sparse_array::LongSparseArray;
/// Native inheritance folding: the existing ArrayMap representation contains
/// precisely its original SimpleArrayMap superclass arrays; its values-view
/// iterator has no additional mutable state. RV uses that SAME base algorithm.
pub use ArrayMap as SimpleArrayMap;
/// Original concrete key's hashCode. Equality remains its actual Eq override.
pub trait Key:Eq { /// Signed Java hashCode before any map-specific transform.
    fn hash_code(&self)->i32;
}
/// Original per-instance signed-hash arrays; original values remain in place.
pub struct ArrayMap<K,V>{hashes:Vec<i32>,array:Vec<(K,V)>}
impl<K:Key,V> ArrayMap<K,V>{
    /// Original zero-capacity constructor, no allocation before first put.
    pub fn new()->Self{Self{hashes:Vec::new(),array:Vec::new()}}
    pub fn size(&self)->usize{self.array.len()}
    /// Returns targets for retirement after the allocating owner's field loan;
    /// original clear drops both backing arrays, unlike Core ArrayList.clear.
    pub fn clear(&mut self)->Vec<(K,V)>{
        self.hashes=Vec::new();std::mem::take(&mut self.array)
    }
    pub fn index_of_key(&self,key:&K)->Option<usize>{self.index(key,key.hash_code()).ok()}
    pub fn key_at(&self,index:usize)->Option<&K>{self.array.get(index).map(|entry|&entry.0)}
    pub fn value_at(&self,index:usize)->Option<&V>{self.array.get(index).map(|entry|&entry.1)}
    // SimpleArrayMap.indexOf: binary search, forward equal-hash scan, backward
    // scan; a miss inserts at the END of that hash chain.
    fn index(&self,key:&K,hash:i32)->Result<usize,usize>{
        let n=self.array.len();let mut low=0usize;let mut high=n;
        let found=loop{if low==high{break None;}
            // Original binarySearch uses inclusive high and (lo+hi) ushr 1.
            let middle=(low+high-1)/2;
            match self.hashes[middle].cmp(&hash){
                std::cmp::Ordering::Less=>low=middle+1,
                std::cmp::Ordering::Greater=>high=middle,
                std::cmp::Ordering::Equal=>break Some(middle),
            }
        };
        let Some(index)=found else{return Err(low);};
        if key==&self.array[index].0{return Ok(index);}
        let mut end=index+1;
        while end<n&&self.hashes[end]==hash{if key==&self.array[end].0{return Ok(end);}end+=1;}
        let mut before=index;
        while before>0{before-=1;if self.hashes[before]!=hash{break;}
            if key==&self.array[before].0{return Ok(before);}}
        Err(end)
    }
    /// Original get; a hit borrows the same value allocation.
    pub fn get(&self,key:&K)->Option<&V>{self.index(key,key.hash_code()).ok().map(|i|&self.array[i].1)}
    /// Original put returns the old value and preserves an equal stored key.
    pub fn put(&mut self,key:K,value:V)->Result<Option<V>,TryReserveError>{
        let hash=key.hash_code();let index=match self.index(&key,hash){
            Ok(index)=>return Ok(Some(std::mem::replace(&mut self.array[index].1,value))),
            Err(index)=>index,
        };
        let size=self.array.len();
        if size>=self.hashes.len(){
            let capacity=if size>=8{size+(size>>1)}else if size>=4{8}else{4};
            // Keep logical IntArray length separately from Rust spare capacity.
            // Original hashes.copyOf precedes array.copyOf and may survive a
            // later object-array allocation failure as the same partial state.
            self.hashes.try_reserve_exact(capacity-self.hashes.len())?;
            self.hashes.resize(capacity,0);
            self.array.try_reserve_exact(capacity-size)?;
        }
        // The actual caller's cache is unpublished/local and exits immediately
        // on allocation failure; no retry of that failed cache is exposed.
        if self.array.capacity()<size+1{self.array.try_reserve_exact(self.hashes.len()-size)?;}
        self.hashes.copy_within(index..size,index+1);self.hashes[index]=hash;
        self.array.insert(index,(key,value));Ok(None)
    }
    /// Immediate values-view iteration in original signed-hash/collision order.
    pub fn values(&self)->impl Iterator<Item=&V>{self.array.iter().map(|(_,value)|value)}
}
