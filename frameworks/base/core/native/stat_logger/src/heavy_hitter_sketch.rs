// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Complete core/java/com/android/internal/util/HeavyHitterSketch.java.
//!
//! The two-pass Misra–Gries sketch groups inputs by their signed Android hash,
//! including collisions and null's zero hash; it never compares object values.
//! The caller supplies its actual type's hash operation at add, rather than a
//! Java Object/hashCode interface. T::clone must retain the same handle (or copy
//! an ordinary value), with no callback or payload cloning.
//!
//! Typed boundary: the only AOSP production consumer is the separate, not-yet-
//! Native BinderCallHeavyHitterWatcher<Integer>; its integer hash is a value operation,
//! and its Integer holder and Float frequencies are distinct ArrayLists. The
//! current Native consumers are the three original Integer test samples. These
//! consumers need neither virtual List.add nor sketch reentry from hash/add.
//! Java returns the same mutable List while allowing other aliases to access it;
//! Native callers use the returned Holder until dropping it, then may access or
//! clear the original Vec again. The Watcher's later port must respect that
//! borrow boundary before clearing its result caches.
//! Java's generic surface also permits holder==freqs for Float and virtual
//! List.add/hashCode callbacks or failures. This internal interface instead uses
//! distinct Vec borrows and exclusive sketch access; it does not represent those
//! alias/reentry capabilities. They have no consumer in the inspected AOSP unit
//! or its original samples, and are not claimed as an authorized lifetime
//! difference. A future actual consumer that requires them must preserve its
//! original behavior at this boundary before it is admitted.
use native_handler_runtime::CallbackFailure;
use crate::native_sparse_array::{SparseArray, SparseValue};
use crate::native_sparse_int_array::SparseIntArray;
use std::ops::{Deref, DerefMut};

/// The original optional List holder: either a new list or the same supplied
/// mutable list. Both forms expose the actual list, including any old prefix.
pub enum Hitters<'a, T> {
    /// A new caller-owned result for a null holder.
    New(Vec<T>),
    /// The exact caller-owned holder, borrowed until this returned value ends.
    Holder(&'a mut Vec<T>),
}
impl<T> Deref for Hitters<'_, T> {
    type Target = Vec<T>;
    fn deref(&self) -> &Self::Target {
        match self {
            Self::New(values) => values,
            Self::Holder(values) => values,
        }
    }
}
impl<T> DerefMut for Hitters<'_, T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        match self {
            Self::New(values) => values,
            Self::Holder(values) => values,
        }
    }
}

/// Original default implementation; the interface and sole implementation need
/// no separate runtime objects. Callers retain the original unsynchronized owner.
///
/// Holding table:
/// - objects / owned SparseArray of input handles / original candidate per hash /
///   MG removal, final validation removal, reset, successful reconfiguration, or Drop.
/// - frequencies / owned SparseIntArray / counts at the SAME sorted hash indexes /
///   corresponding removal, reset, successful reconfiguration, or Drop.
/// Returned lists independently retain their selected handles; queries do not
/// transfer candidates out of the sketch. A frequencies list is a synchronous
/// mutable borrow ending at return; a holder remains borrowed by its returned
/// Hitters::Holder until that result ends. Existing list prefixes are kept.
/// SparseArray retires removed handles through RAII instead of later Java GC;
/// independently returned/consumer-owned handles remain live. No thread, lock,
/// registration, owner callback or component lifecycle is introduced here.
pub struct HeavyHitterSketch<T: Clone> {
    objects: SparseArray<T>,
    frequencies: SparseIntArray,
    pass_size: i32,
    total_size: i32,
    capacity: i32,
    num_inputs: i32,
    configured: bool,
}

impl<T: Clone> Default for HeavyHitterSketch<T> {
    fn default() -> Self {
        Self::new_default()
    }
}
impl<T: Clone> HeavyHitterSketch<T> {
    /// HeavyHitterSketch.newDefault and the implementation's zero initialization.
    pub fn new_default() -> Self {
        Self {
            objects: SparseArray::new(),
            frequencies: SparseIntArray::new(),
            pass_size: 0,
            total_size: 0,
            capacity: 0,
            num_inputs: 0,
            configured: false,
        }
    }

    /// Original validation deliberately permits zero and negative capacities.
    /// A rejected configuration disables the sketch and retains its old data;
    /// a valid one resets before assigning the three configuration fields.
    pub fn set_config(&mut self, input_size: i32, capacity: i32) -> Result<(), CallbackFailure> {
        if input_size < capacity || input_size <= 1 {
            self.configured = false;
            return Err(native_throwable_sdk::illegal_argument_message(None));
        }
        self.reset()?;
        self.total_size = input_size;
        self.pass_size = input_size >> 1;
        self.capacity = capacity;
        self.configured = true;
        Ok(())
    }

    /// Hash is evaluated only for accepted inputs, after the configured check.
    /// A hash failure propagates unchanged before any count or candidate changes.
    /// Extra input after both passes is ignored, including its hash operation.
    pub fn add(
        &mut self,
        new_instance: Option<T>,
        hash: impl FnOnce(&T) -> Result<i32, CallbackFailure>,
    ) -> Result<(), CallbackFailure> {
        if !self.configured {
            return Err(native_throwable_sdk::illegal_state_message(None));
        }
        if self.num_inputs < self.pass_size {
            let key = match &new_instance {
                Some(value) => hash(value)?,
                None => 0,
            };
            self.add_to_mg_summary(new_instance, key)?;
        } else if self.num_inputs < self.total_size {
            let key = match &new_instance {
                Some(value) => hash(value)?,
                None => 0,
            };
            self.validate(key)?;
        }
        Ok(())
    }

    fn add_to_mg_summary(
        &mut self,
        new_instance: Option<T>,
        key: i32,
    ) -> Result<(), CallbackFailure> {
        let index = self.objects.index_of_key(key);
        if index >= 0 {
            let count = self.frequencies.value_at(index)?.wrapping_add(1);
            self.frequencies.set_value_at(index, count)?;
        } else if self.objects.api_size() < self.capacity.wrapping_sub(1) {
            // An object insertion remains committed if the following count insert fails.
            self.objects.put_nullable(key, new_instance)?;
            self.frequencies.put(key, 1)?;
        } else {
            for i in (0..self.frequencies.size()).rev() {
                let count = self.frequencies.value_at(i)?.wrapping_sub(1);
                if count == 0 {
                    self.objects.remove_at(i)?;
                    self.frequencies.remove_at(i)?;
                } else {
                    self.frequencies.set_value_at(i, count)?;
                }
            }
        }
        self.num_inputs = self.num_inputs.wrapping_add(1);
        if self.num_inputs == self.pass_size {
            for i in (0..self.frequencies.size()).rev() {
                self.frequencies.set_value_at(i, 0)?;
            }
        }
        Ok(())
    }

    fn validate(&mut self, key: i32) -> Result<(), CallbackFailure> {
        let index = self.objects.index_of_key(key);
        if index >= 0 {
            let count = self.frequencies.value_at(index)?.wrapping_add(1);
            self.frequencies.set_value_at(index, count)?;
        }
        self.num_inputs = self.num_inputs.wrapping_add(1);
        if self.num_inputs == self.total_size {
            // Division fails AFTER the final count and numInputs were committed.
            if self.capacity == 0 {
                return Err(native_throwable_sdk::arithmetic_message(Some(&[
                    47, 32, 98, 121, 32, 122, 101, 114, 111,
                ])));
            }
            let lower = self.pass_size / self.capacity;
            for i in (0..self.frequencies.size()).rev() {
                if self.frequencies.value_at(i)? < lower {
                    self.frequencies.remove_at(i)?;
                    self.objects.remove_at(i)?;
                }
            }
        }
        Ok(())
    }

    /// k=0 means capacity-1; negative k appends nothing. Positive counts are
    /// ordered by descending frequency, then descending signed hash, matching
    /// the original stable sort of the reverse SparseIntArray index traversal.
    /// A positive null group consumes a selected index but appends no object or
    /// frequency. Null is returned only when there are no positive counts.
    pub fn get_top_heavy_hitters<'a>(
        &mut self,
        k: i32,
        holder: Option<&'a mut Vec<T>>,
        mut freqs: Option<&mut Vec<f32>>,
    ) -> Result<Option<Hitters<'a, T>>, CallbackFailure> {
        if !self.configured {
            return Err(native_throwable_sdk::illegal_state_message(None));
        }
        if k >= self.capacity {
            return Err(native_throwable_sdk::illegal_argument_message(None));
        }
        if self.num_inputs < self.total_size {
            return Err(native_throwable_sdk::illegal_state_message(None));
        }
        let mut indexes = Vec::new();
        for i in (0..self.frequencies.size()).rev() {
            let count = self.frequencies.value_at(i)?;
            if count > 0 {
                push(&mut indexes, (i, count))?;
            }
        }
        if indexes.is_empty() {
            return Ok(None);
        }
        // No external code mutates counts during this original synchronous sort.
        // Including index in the order replaces a stable temporary sort buffer.
        indexes.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| b.0.cmp(&a.0)));
        let mut result = holder.map_or_else(|| Hitters::New(Vec::new()), Hitters::Holder);
        let max = if k == 0 {
            self.capacity.wrapping_sub(1)
        } else {
            k
        }
        .min(indexes.len() as i32);
        for &(index, _) in indexes.iter().take(max.max(0) as usize) {
            if let SparseValue::Value(value) = self.objects.value_at_compacted(index)? {
                push(&mut result, value)?;
                if let Some(freqs) = freqs.as_deref_mut() {
                    push(
                        freqs,
                        self.frequencies.value_at(index)? as f32 / self.pass_size as f32,
                    )?;
                }
            }
        }
        Ok(Some(result))
    }

    /// Candidates become available at the first-pass boundary, in descending
    /// signed-hash order. Null mappings are omitted; an empty list is valid.
    pub fn get_candidates<'a>(
        &mut self,
        holder: Option<&'a mut Vec<T>>,
    ) -> Result<Option<Hitters<'a, T>>, CallbackFailure> {
        if !self.configured {
            return Err(native_throwable_sdk::illegal_state_message(None));
        }
        if self.num_inputs < self.pass_size {
            return Ok(None);
        }
        let mut result = holder.map_or_else(|| Hitters::New(Vec::new()), Hitters::Holder);
        for i in (0..self.objects.api_size()).rev() {
            if let SparseValue::Value(value) = self.objects.value_at_compacted(i)? {
                push(&mut result, value)?;
            }
        }
        Ok(Some(result))
    }

    /// Keeps configuration and sparse backing capacity for the next stream.
    pub fn reset(&mut self) -> Result<(), CallbackFailure> {
        self.num_inputs = 0;
        self.objects.clear()?;
        self.frequencies.clear();
        Ok(())
    }

    /// The implementation always validates half the configured input.
    pub fn get_required_validation_input_ratio(&self) -> f32 {
        0.5
    }
}

fn push<T>(list: &mut Vec<T>, value: T) -> Result<(), CallbackFailure> {
    list.try_reserve(1)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    list.push(value);
    Ok(())
}
