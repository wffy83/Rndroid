// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/SparseArray.java
//   Copyright (C) 2006 The Android Open Source Project

//! Original sparse Object[] physical backing. Strong loans pin that same
//! allocation across clear callbacks; no registry, payload clone or GC.
use super::{array_bounds, SparseValue};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};
type Result<T> = std::result::Result<T, CallbackFailure>;
pub(super) type Values<T> = Arc<ValueArray<T>>;
// The two actual producer schemas, confined to this class's original mValues.
// Keep createStringArray's SAME allocation instead of copying its elements to
// another vector. This is no Class registry or shared object/array protocol.
pub(super) enum Slots<T> {
    Object(Vec<SparseValue<T>>),
    Strings(Vec<Option<T>>),
}
pub(super) struct ValueArray<T> {
    slots: Mutex<Slots<T>>,
}
impl<T> std::ops::Deref for ValueArray<T> {
    type Target = Mutex<Slots<T>>;
    fn deref(&self) -> &Self::Target {
        &self.slots
    }
}
pub(super) fn backing<T>(slots: Slots<T>) -> Values<T> {
    Arc::new(ValueArray {
        slots: Mutex::new(slots),
    })
}
impl<T: Clone> Slots<T> {
    pub(super) fn len(&self) -> usize {
        match self {
            Self::Object(v) => v.len(),
            Self::Strings(v) => v.len(),
        }
    }
    pub(super) fn get(&self, index: usize) -> Option<SparseValue<T>> {
        match self {
            Self::Object(v) => v.get(index).cloned(),
            Self::Strings(v) => v.get(index).map(|v| value(v.clone())),
        }
    }
    pub(super) fn replace(
        &mut self,
        index: i32,
        incoming: SparseValue<T>,
    ) -> Result<SparseValue<T>> {
        let len = self.len();
        if index < 0 || index as usize >= len {
            return Err(array_bounds(len, index));
        }
        Ok(match self {
            Self::Object(v) => std::mem::replace(&mut v[index as usize], incoming),
            Self::Strings(v) => {
                if matches!(incoming, SparseValue::Deleted) {
                    return Err(native_throwable_sdk::runtime_exception_declared_message("java.lang.ArrayStoreException",Some(&"java.lang.Object cannot be stored in an array of type java.lang.String[]".encode_utf16().collect::<Vec<_>>())));
                }
                value(std::mem::replace(&mut v[index as usize], retired(incoming)))
            }
        })
    }
    pub(super) fn rotate_right(&mut self, start: usize, end: usize) {
        match self {
            Self::Object(v) => v[start..=end].rotate_right(1),
            Self::Strings(v) => v[start..=end].rotate_right(1),
        }
    }
    pub(super) fn allocate_like(&self, length: i32) -> Result<Self> {
        Ok(match self {
            Self::Object(_) => Self::Object(slots(length)?),
            Self::Strings(_) => Self::Strings(super::object_array::allocate(length)?),
        })
    }
    pub(super) fn copy_from(&mut self, to: usize, source: &Self, from: usize, count: usize) {
        match (self, source) {
            (Self::Object(a), Self::Object(b)) => {
                a[to..to + count].clone_from_slice(&b[from..from + count])
            }
            (Self::Strings(a), Self::Strings(b)) => {
                a[to..to + count].clone_from_slice(&b[from..from + count])
            }
            _ => unreachable!("growth/clone retains the actual original array component"),
        }
    }
}

pub(super) fn clear<T: Clone>(old: &Values<T>, n: i32) -> Result<()> {
    for i in 0..n {
        let removed = lock(old).replace(i, SparseValue::Null)?;
        drop(removed);
    }
    Ok(())
}
fn lock<T>(v: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    v.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn slots<T>(n: i32) -> Result<Vec<SparseValue<T>>> {
    super::object_array::allocate(n)
}
fn value<T>(v: Option<T>) -> SparseValue<T> {
    v.map_or(SparseValue::Null, SparseValue::Value)
}
fn retired<T>(v: SparseValue<T>) -> Option<T> {
    if let SparseValue::Value(v) = v {
        Some(v)
    } else {
        None
    }
}
