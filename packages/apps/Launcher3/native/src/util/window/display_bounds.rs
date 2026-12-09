// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Launcher display bounds keyed by the original immutable display values.
use super::{CachedDisplayInfo, WindowBounds};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};

type Result<T> = std::result::Result<T, CallbackFailure>;

#[derive(Default)]
pub struct DisplayBounds(Vec<(CachedDisplayInfo, Arc<WindowBoundsArray>)>);

impl DisplayBounds {
    pub fn shallow_copy(&self) -> Result<Self> {
        let mut copy = Vec::new();
        copy.try_reserve(self.0.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        copy.extend(self.0.iter().cloned());
        Ok(Self(copy))
    }

    pub fn get(&self, key: &CachedDisplayInfo) -> Option<&Arc<WindowBoundsArray>> {
        self.0.iter().find_map(|(stored, value)| (stored == key).then_some(value))
    }

    pub fn put(&mut self, key: CachedDisplayInfo, value: Arc<WindowBoundsArray>) -> Result<()> {
        let hash = key.java_hash();
        let start = self.0.partition_point(|(stored, _)| stored.java_hash() < hash);
        let end = self.0.partition_point(|(stored, _)| stored.java_hash() <= hash);
        if let Some((_, current)) = self.0[start..end].iter_mut().find(|(stored, _)| *stored == key) {
            *current = value;
        } else {
            self.0.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            self.0.insert(end, (key, value));
        }
        Ok(())
    }

    pub fn clear(&mut self) { self.0.clear(); }

    pub fn equals(&self, other: &Self) -> bool {
        // The original WindowBounds[] values compare by array identity.
        self.0.len() == other.0.len() && self.0.iter().all(|(key, value)|
            other.get(key).is_some_and(|current| Arc::ptr_eq(current, value)))
    }

    pub fn entries(&self) -> &[(CachedDisplayInfo, Arc<WindowBoundsArray>)] { &self.0 }
}

/// SAME fixed Object[4], including null slots during the original constructor
/// fill. Returned WindowBounds handles retain the actual elements.
/// - values / original array elements / four live slots / last array alias drop.
pub struct WindowBoundsArray{values:Mutex<Box<[Option<WindowBounds>;4]>>}
impl WindowBoundsArray{
    /// Original new WindowBounds[4], before the first element expression.
    pub fn new()->Result<Arc<Self>>{
        let mut values=Vec::new();values.try_reserve_exact(4).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        values.resize_with(4,||None);
        let values:Box<[Option<WindowBounds>;4]>=values.into_boxed_slice().try_into().unwrap_or_else(|_|unreachable!("fixed four slots"));
        Ok(Arc::new(Self{values:Mutex::new(values)}))
    }
    /// Original new WindowBounds[4] then System.arraycopy: a new array, the
    /// same four element references.
    pub fn clone_array(&self)->Result<Arc<Self>>{
        let copy=Self::new()?;
        {let values=lock(&self.values);let mut target=lock(&copy.values);
            for index in 0..4{target[index]=values[index].clone();}}
        Ok(copy)
    }
    pub fn set(&self,index:usize,value:WindowBounds)->Result<()>{
        if index>=4{return Err(native_throwable_sdk::array_index_out_of_bounds_message(Some(
            &format!("length=4; index={index}").encode_utf16().collect::<Vec<_>>())));}
        let old={let mut values=lock(&self.values);values[index].replace(value)};drop(old);Ok(())
    }
    pub fn get(&self,index:usize)->Option<WindowBounds>{lock(&self.values).get(index).cloned().flatten()}
    /// Both producers publish after four stores. Read each actual live slot
    /// when reached, with no array guard across subsequent calls.
    pub fn iter(&self)->impl Iterator<Item=WindowBounds>+'_ {(0..4).map(|index|self.get(index).expect("four original elements filled before publication"))}
}

fn lock<T>(value:&Mutex<T>)->std::sync::MutexGuard<'_,T>{value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)}
