// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! android.util.LongArrayQueue.java, in the existing android.util primitive-array owner.
//! Holding table: values / member / original fixed long[] / successful growth or
//! queue end. Growth allocates/copies before committing that array, head or tail;
//! clear only resets size/head/tail, preserving the physical array and stale suffix.
//! Values have no references/callbacks. Synchronization remains with each caller.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use native_handler_runtime::CallbackFailure;
use native_utf16::EncodeUtf16 as _;
type Result<T> = std::result::Result<T, CallbackFailure>;
/// Original growable FIFO and relative-index access over one primitive array.
pub struct LongArrayQueue {
    values: Vec<i64>,
    size: i32,
    head: i32,
    tail: i32,
}
impl LongArrayQueue {
    /// Original default constructor has initial capacity sixteen.
    pub fn new() -> Result<Self> {
        Self::with_capacity(16)
    }
    /// Original signed capacity constructor; zero keeps an empty physical array.
    pub fn with_capacity(capacity: i32) -> Result<Self> {
        Ok(Self {
            values: super::storage::allocate(capacity)?,
            size: 0,
            head: 0,
            tail: 0,
        })
    }
    fn grow(&mut self) -> Result<()> {
        if self.size < self.values.len() as i32 {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Queue not full yet!".to_utf16_vec(),
            )));
        }
        let mut next = super::storage::allocate(crate::native_growing_array_utils::grow_size(self.size))?;
        let right = self.values.len() - self.head as usize;
        next[..right].copy_from_slice(&self.values[self.head as usize..]);
        next[right..right + self.head as usize].copy_from_slice(&self.values[..self.head as usize]);
        self.values = next;
        self.head = 0;
        self.tail = self.size;
        Ok(())
    }
    /// Original number of queued values.
    pub fn size(&self) -> i32 {
        self.size
    }
    /// Original allocation-free clear leaves the fixed primitive array untouched.
    pub fn clear(&mut self) {
        self.size = 0;
        self.head = 0;
        self.tail = 0;
    }
    fn physical(&self, index: i32) -> Result<i64> {
        self.values
            .get(index as usize)
            .copied()
            .ok_or_else(|| bounds(self.values.len(), index))
    }
    /// Original tail write, then tail increment/modulo, then size increment.
    pub fn add_last(&mut self, value: i64) -> Result<()> {
        if self.size == self.values.len() as i32 {
            self.grow()?;
        }
        let length = self.values.len();
        let slot = self
            .values
            .get_mut(self.tail as usize)
            .ok_or_else(|| bounds(length, self.tail))?;
        *slot = value;
        self.tail = self.tail.wrapping_add(1) % self.values.len() as i32;
        self.size = self.size.wrapping_add(1);
        Ok(())
    }
    /// Original empty-queue NoSuchElementException before any head/size mutation.
    pub fn remove_first(&mut self) -> Result<i64> {
        if self.size == 0 {
            return Err(empty());
        }
        let result = self.physical(self.head)?;
        self.head = self.head.wrapping_add(1) % self.values.len() as i32;
        self.size = self.size.wrapping_sub(1);
        Ok(result)
    }
    /// Original signed relative bounds, then wrapping head+position/modulo.
    pub fn get(&self, position: i32) -> Result<i64> {
        if position < 0 || position >= self.size {
            return Err(native_throwable_sdk::index_out_of_bounds_message(Some(
                &format!(
                    "Index {position} not valid for a queue of size {}",
                    self.size
                )
                .to_utf16_vec(),
            )));
        }
        self.physical(self.head.wrapping_add(position) % self.values.len() as i32)
    }
    /// Original head value without mutation.
    pub fn peek_first(&self) -> Result<i64> {
        if self.size == 0 {
            return Err(empty());
        }
        self.physical(self.head)
    }
    /// Original wrap-aware tail value without mutation.
    pub fn peek_last(&self) -> Result<i64> {
        if self.size == 0 {
            return Err(empty());
        }
        let index = if self.tail == 0 {
            self.values.len() as i32 - 1
        } else {
            self.tail - 1
        };
        self.physical(index)
    }
    /// Original braces, ordered get calls and Core Long/StringBuilder formatting.
    pub fn to_string_native(&self) -> Result<Vec<u16>> {
        if self.size <= 0 {
            return Ok(vec![123, 125]);
        }
        let builder = native_core_oj::native_string_builder::StringBuilder::with_capacity(
            self.size.wrapping_mul(64),
        )
        .map_err(builder_failure)?;
        builder.append_char(123).map_err(builder_failure)?;
        let first = native_core_oj::native_long_sdk_owner::decimal_string(self.get(0)?)?;
        builder
            .append_utf16(Some(&first))
            .map_err(builder_failure)?;
        for i in 1..self.size {
            builder
                .append_utf16(Some(&[44, 32]))
                .map_err(builder_failure)?;
            let value = native_core_oj::native_long_sdk_owner::decimal_string(self.get(i)?)?;
            builder
                .append_utf16(Some(&value))
                .map_err(builder_failure)?;
        }
        builder.append_char(125).map_err(builder_failure)?;
        let text = builder.string_value().map_err(builder_failure)?;
        Ok(std::sync::Arc::try_unwrap(text)
            .expect("fresh unpublished nonempty StringBuilder result"))
    }
}
fn empty() -> CallbackFailure {
    native_throwable_sdk::runtime_exception_declared_message(
        "java.util.NoSuchElementException",
        Some(&"Queue is empty!".to_utf16_vec()),
    )
}
fn bounds(length: usize, index: i32) -> CallbackFailure {
    native_throwable_sdk::array_index_out_of_bounds_message(Some(
        &format!("length={length}; index={index}").to_utf16_vec(),
    ))
}
fn builder_failure(error: native_core_oj::native_string_builder::Error) -> CallbackFailure {
    use native_core_oj::native_string_builder::Error;
    match error {
        Error::Allocation(message) => native_throwable_sdk::out_of_memory_message(
            message.as_ref().map(|s| s.to_utf16_vec()).as_deref(),
        ),
        Error::StringBounds(message) => {
            native_throwable_sdk::string_index_out_of_bounds_message(Some(&message.to_utf16_vec()))
        }
        Error::Bounds(message) => {
            native_throwable_sdk::index_out_of_bounds_message(Some(&message.to_utf16_vec()))
        }
        Error::NegativeSize(size) => native_throwable_sdk::negative_array_size_message(Some(
            &size.to_string().to_utf16_vec(),
        )),
        Error::ArrayBounds { length, index } => bounds(length, index),
    }
}
