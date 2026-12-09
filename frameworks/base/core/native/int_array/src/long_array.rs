// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! frameworks/base/core/java/android/util/LongArray.java.
use native_handler_runtime::CallbackFailure;
/// Original wrap() argument, fixed length and independently mutable by its holder.
pub type LongArrayStorage = super::storage::SharedArray<i64>;
/// values / member / original primitive array, shared by wrap only / growth or last drop.
/// size remains independent, including the original failed-insertion prefix.
pub struct LongArray {
    state: super::storage::State<i64>,
}
impl Default for LongArray {
    fn default() -> Self {
        Self::new()
    }
}
impl LongArray {
    /// Original zero-capacity constructor.
    pub fn new() -> Self {
        Self {
            state: super::storage::State::empty(),
        }
    }
    /// Original explicit initial-capacity constructor.
    pub fn with_capacity(capacity: i32) -> Result<Self, CallbackFailure> {
        Ok(Self {
            state: super::storage::State::with_capacity(capacity)?,
        })
    }
    /// Retains the same wrapped array; growth replaces only this container's reference.
    pub fn wrap(array: Option<LongArrayStorage>) -> Result<Self, CallbackFailure> {
        Ok(Self {
            state: super::storage::State::wrap(array)?,
        })
    }
    /// Original copied and zero-padded input array.
    pub fn from_array(array: Option<&[i64]>, size: i32) -> Result<Self, CallbackFailure> {
        Ok(Self {
            state: super::storage::State::from_array(array, size)?,
        })
    }
    /// Original resize, including clearing the suffix rather than the newly visible range.
    pub fn resize(&mut self, size: i32) -> Result<(), CallbackFailure> {
        self.state.resize(size)
    }
    /// Original append.
    pub fn add(&mut self, value: i64) -> Result<(), CallbackFailure> {
        self.add_at(self.state.size, value)
    }
    /// Original indexed insertion and size++ failure prefix.
    pub fn add_at(&mut self, index: i32, value: i64) -> Result<(), CallbackFailure> {
        self.state.add(index, value)
    }
    /// Original addAll(LongArray).
    pub fn add_all(&mut self, other: Option<&Self>) -> Result<(), CallbackFailure> {
        self.state
            .add_state(other.map(|v| &v.state), "android.util.LongArray")
    }
    /// Original self-add expressed without overlapping Rust borrows.
    pub fn add_all_self(&mut self) -> Result<(), CallbackFailure> {
        self.state.add_self()
    }
    /// Original clear retains physical array content.
    pub fn clear(&mut self) {
        self.state.size = 0
    }
    /// Original clone copies all physical values but does not revalidate logical size.
    /// CloneNotSupportedException is VM-only: this final Rust composition is always cloneable.
    pub fn try_clone(&self) -> Result<Self, CallbackFailure> {
        Ok(Self {
            state: self.state.try_clone(false)?,
        })
    }
    /// Original checked get.
    pub fn get(&self, index: i32) -> Result<i64, CallbackFailure> {
        self.state.get(index)
    }
    /// Original checked set.
    pub fn set(&mut self, index: i32, value: i64) -> Result<(), CallbackFailure> {
        self.state.set(index, value)
    }
    /// Original linear first index.
    pub fn index_of(&self, value: i64) -> Result<i32, CallbackFailure> {
        self.state.index_of(value)
    }
    /// Original removal leaves trailing physical content unchanged.
    pub fn remove(&mut self, index: i32) -> Result<(), CallbackFailure> {
        self.state.remove(index)
    }
    /// Original logical size.
    pub fn size(&self) -> i32 {
        self.state.size
    }
    /// Original Arrays.copyOf of the logical prefix.
    pub fn to_array(&self) -> Result<Vec<i64>, CallbackFailure> {
        self.state.to_array()
    }
    /// Original nullable per-element comparison.
    pub fn elements_equal(a: Option<&Self>, b: Option<&Self>) -> Result<bool, CallbackFailure> {
        let (a, b) = match (a, b) {
            (None, None) => return Ok(true),
            (Some(a), Some(b)) => (a, b),
            _ => return Ok(false),
        };
        if a.size() != b.size() {
            return Ok(false);
        }
        for index in 0..a.size() {
            if a.get(index)? != b.get(index)? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
