// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! frameworks/base/core/java/android/util/IntArray.java.
use native_handler_runtime::CallbackFailure;
use native_utf16::EncodeUtf16;
pub mod long_array;
pub mod long_array_queue;
mod storage;
/// Original wrap() argument: a fixed array, shared without copying its contents.
pub type IntArrayStorage = storage::SharedArray<i32>;
/// values / member / original array storage, shared by wrap only / growth or final drop.
/// size is separate; failed indexed insertion intentionally commits its increment.
pub struct IntArray {
    state: storage::State<i32>,
}
impl Default for IntArray {
    fn default() -> Self {
        Self::new()
    }
}
impl IntArray {
    /// Original default constructor, with an empty backing array.
    pub fn new() -> Self {
        Self {
            state: storage::State::empty(),
        }
    }
    /// Original signed initial-capacity constructor.
    pub fn with_capacity(capacity: i32) -> Result<Self, CallbackFailure> {
        Ok(Self {
            state: storage::State::with_capacity(capacity)?,
        })
    }
    /// Original wrap retains the same primitive array; growth detaches this container only.
    pub fn wrap(array: Option<IntArrayStorage>) -> Result<Self, CallbackFailure> {
        Ok(Self {
            state: storage::State::wrap(array)?,
        })
    }
    /// Original Arrays.copyOf, including zero padding beyond the source length.
    pub fn from_array(array: Option<&[i32]>, size: i32) -> Result<Self, CallbackFailure> {
        Ok(Self {
            state: storage::State::from_array(array, size)?,
        })
    }
    /// Original logical size.
    pub fn size(&self) -> i32 {
        self.state.size
    }
    /// Original resize clears the suffix at newSize, not the newly visible old prefix.
    pub fn resize(&mut self, size: i32) -> Result<(), CallbackFailure> {
        self.state.resize(size)
    }
    /// Original add(value).
    pub fn add(&mut self, value: i32) -> Result<(), CallbackFailure> {
        self.add_at(self.state.size, value)
    }
    /// Original add(index,value), preserving ensureCapacity then size++ before checkBounds.
    pub fn add_at(&mut self, index: i32, value: i32) -> Result<(), CallbackFailure> {
        self.state.add(index, value)
    }
    /// Original binarySearch over exactly the logical prefix, including duplicate midpoint.
    pub fn binary_search(&self, value: i32) -> i32 {
        self.state.binary_search(value)
    }
    /// Original addAll(IntArray).
    pub fn add_all(&mut self, other: Option<&Self>) -> Result<(), CallbackFailure> {
        self.state
            .add_state(other.map(|v| &v.state), "android.util.IntArray")
    }
    /// The same original addAll(this) case, expressed without overlapping Rust borrows.
    pub fn add_all_self(&mut self) -> Result<(), CallbackFailure> {
        self.state.add_self()
    }
    /// Original addAll(int[]).
    pub fn add_all_array(&mut self, other: Option<&[i32]>) -> Result<(), CallbackFailure> {
        self.state.add_slice(other)
    }
    /// Original clear changes only the logical size; it does not zero the backing array.
    pub fn clear(&mut self) {
        self.state.size = 0
    }
    /// Original clone duplicates the entire backing array, including its unused suffix.
    pub fn try_clone(&self) -> Result<Self, CallbackFailure> {
        Ok(Self {
            state: self.state.try_clone(true)?,
        })
    }
    /// Original checked get.
    pub fn get(&self, index: i32) -> Result<i32, CallbackFailure> {
        self.state.get(index)
    }
    /// Original checked set.
    pub fn set(&mut self, index: i32, value: i32) -> Result<(), CallbackFailure> {
        self.state.set(index, value)
    }
    /// Original first equal-value index, or -1.
    pub fn index_of(&self, value: i32) -> Result<i32, CallbackFailure> {
        self.state.index_of(value)
    }
    /// Original remove leaves the trailing physical value untouched.
    pub fn remove(&mut self, index: i32) -> Result<(), CallbackFailure> {
        self.state.remove(index)
    }
    /// Original defensive copy of the logical prefix.
    pub fn to_array(&self) -> Result<Vec<i32>, CallbackFailure> {
        self.state.to_array()
    }
    /// Original Arrays-style decimal representation of the logical prefix.
    pub fn to_string_native(&self) -> Result<Vec<u16>, CallbackFailure> {
        let mut text = String::new();
        text.try_reserve(2)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        text.push('[');
        for index in 0..self.state.size {
            let value = self.state.physical_get(index)?;
            text.try_reserve(13)
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            if index != 0 {
                text.push_str(", ");
            }
            use std::fmt::Write;
            write!(text, "{value}")
                .expect("reserved String writer and primitive int formatting cannot fail");
        }
        text.push(']');
        Ok(text.to_utf16_vec())
    }
}
