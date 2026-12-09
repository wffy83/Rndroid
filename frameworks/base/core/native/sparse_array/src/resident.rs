// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/SparseArray.java
//   Copyright (C) 2006 The Android Open Source Project

//! Finite resident Object lowering of the same SparseArray algorithm.
//! Platform callers do not instantiate/copy its generic table into services.
use crate::native_sparse_array::{SparseArray, SparseValue};
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};
/// object / member / same canonical resident object reference / last Stored hold.
struct Stored {
    object: SharedReference,
}
impl Stored {
    unsafe fn new(object: &Reference) -> Self {
        Self { object: SharedReference::from_owned(object.clone()) }
    }
}
/// 0 / external hold / same Stored and object/code reference / last result hold.
/// Same original value; when present, its independent APP code stays alive
/// through release RETURN. Native resident declarations require no fake code.
pub struct ResidentValue(Arc<Stored>);
impl ResidentValue {
    /// Borrows this same value while its independent code and object loan live.
    pub fn as_reference(&self) -> &Reference {
        self.0.object.as_reference()
    }
}
/// Same original SparseArray private fields. No API identity is reconstructed.
/// values / member / original array and its resident elements / remove, clear or final array hold.
pub struct ResidentSparseArray {
    values: Mutex<SparseArray<Arc<Stored>>>,
}
impl Default for ResidentSparseArray {
    fn default() -> Self {
        Self::new()
    }
}
impl ResidentSparseArray {
    /// Constructs the original empty SparseArray, without allocating values.
    pub fn new() -> Self {
        Self {
            values: Mutex::new(SparseArray::new()),
        }
    }
    /// Retains the same nullable resident object under the original sparse key.
    pub fn get(&self, key: i32) -> Option<ResidentValue> {
        self.values
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(key)
            .map(ResidentValue)
    }
    /// Compacts original DELETED slots before returning the same value loan.
    pub fn value_at(&self, index: i32) -> Result<Option<ResidentValue>, CallbackFailure> {
        let value = {
            self.values
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .erased_value_at(index)?
        };
        Ok(match value {
            SparseValue::Null => None,
            SparseValue::Value(value) => Some(ResidentValue(value)),
            SparseValue::Deleted => Some(ResidentValue(Arc::new(unsafe {
                Stored::new(&crate::native_sparse_array::deleted_object_reference())
            }))),
        })
    }
    /// Reads the sorted original key, preserving its pre-compaction bounds gate.
    pub fn key_at(&self, index: i32) -> Result<i32, CallbackFailure> {
        self.values
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .key_at_compacted(index)
    }
    /// Returns original mSize after the same deferred garbage compaction.
    pub fn size(&self) -> usize {
        self.values
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .size_compacted()
    }
    /// Appends the same resident allocation, with an independent outside-lock hold.
    /// # Safety
    /// This canonical object's counters are Send+Sync; no MAIN Rc or Activity
    /// backedge may be passed. The caller retains its value through RETURN.
    /// None is only for actual permanently resident Frame/SS declarations;
    /// APP values require Some(independent image code), never a payload/Context.
    pub unsafe fn append(&self, key: i32, object: &Reference) -> Result<(), CallbackFailure> {
        let incoming = Arc::new(Stored::new(object));
        // Both caller and incoming remain strong outside the storage guard.
        // Growth/failed append cannot perform a final foreign release here.
        let result = self
            .values
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .append_nullable(key, Some(incoming.clone()));
        drop(result?);
        // The independent incoming loan outlives both the storage guard and
        // retirement of any returned old slot, including the error prefix.
        drop(incoming);
        Ok(())
    }
    /// Original put, required by the same Framework FragmentManager active array.
    /// # Safety
    /// Same resident original counters/code, retained independently through RETURN.
    /// None only admits actual process-resident Frame/SS declarations; APP
    /// retain/release/invoke code still requires Some(real independent image).
    pub unsafe fn put(&self, key: i32, object: &Reference) -> Result<(), CallbackFailure> {
        let incoming = Arc::new(Stored::new(object));
        let result = self
            .values
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .put_nullable(key, Some(incoming.clone()));
        drop(result?);
        drop(incoming);
        Ok(())
    }
    /// Original put(key,null), distinct from delete/DELETED and compaction.
    pub fn put_null(&self, key: i32) -> Result<(), CallbackFailure> {
        let retired = self
            .values
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .put_nullable(key, None);
        drop(retired?);
        Ok(())
    }
    /// Marks the original slot DELETED and retires its value outside the lock.
    pub fn remove(&self, key: i32) {
        let retired = self
            .values
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .delete(key);
        drop(retired);
    }
}
