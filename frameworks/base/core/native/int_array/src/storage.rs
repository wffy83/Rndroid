// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Private primitive storage shared by android.util.IntArray and LongArray.
//! This is array storage and copying, not another collection owner or publication protocol.
use native_handler_runtime::CallbackFailure as Failure;
use native_utf16::EncodeUtf16;
use std::sync::{Arc, Mutex};
/// A caller's fixed-size primitive array. Sharing wrap() preserves writes and identity;
/// growing a container replaces its own reference without resizing the caller's array.
pub type SharedArray<T> = Arc<Mutex<Box<[T]>>>;
enum Storage<T> {
    Owned(Vec<T>),
    Shared(SharedArray<T>),
}
impl<T> Storage<T> {
    fn read<R>(&self, operation: impl FnOnce(&[T]) -> R) -> R {
        match self {
            Self::Owned(value) => operation(value),
            Self::Shared(value) => {
                let value = value
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                operation(&value)
            }
        }
    }
    fn write<R>(&mut self, operation: impl FnOnce(&mut [T]) -> R) -> R {
        match self {
            Self::Owned(value) => operation(value),
            Self::Shared(value) => {
                let mut value = value
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                operation(&mut value)
            }
        }
    }
}
/// values / member / original fixed primitive array, shared only by wrap / replace or final drop.
/// size is the original independently committed int, including failure prefixes.
pub(super) struct State<T> {
    values: Storage<T>,
    pub(super) size: i32,
}
// Both concrete primitive types have no callbacks or destructor; short array loans never
// call a Throwable constructor or external code while holding the optional alias lock.
impl<T: Copy + Default> State<T> {
    pub(super) fn empty() -> Self {
        Self {
            values: Storage::Owned(Vec::new()),
            size: 0,
        }
    }
    pub(super) fn with_capacity(capacity: i32) -> Result<Self, Failure> {
        Ok(Self {
            values: Storage::Owned(allocate(capacity)?),
            size: 0,
        })
    }
    pub(super) fn wrap(array: Option<SharedArray<T>>) -> Result<Self, Failure> {
        let array = array.ok_or_else(null_array)?;
        let size = array
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len() as i32;
        Ok(Self {
            values: Storage::Shared(array),
            size,
        })
    }
    pub(super) fn from_array(array: Option<&[T]>, size: i32) -> Result<Self, Failure> {
        let mut values = allocate(size)?; // Arrays.copyOf allocates before dereferencing old.length.
        let array = array.ok_or_else(null_array)?;
        let count = array.len().min(values.len());
        values[..count].copy_from_slice(&array[..count]);
        Ok(Self {
            values: Storage::Owned(values),
            size,
        })
    }
    fn len(&self) -> i32 {
        self.values.read(|v| v.len() as i32)
    }
    pub(super) fn ensure_capacity(&mut self, count: i32) -> Result<(), Failure> {
        let current = self.size;
        let minimum = current.wrapping_add(count);
        if minimum >= self.len() {
            let target = current.wrapping_add(if current < 6 { 12 } else { current >> 1 });
            let mut next = allocate(target.max(minimum))?;
            let valid = self.values.read(|old| {
                if current < 0 || current as usize > old.len() || current as usize > next.len() {
                    return false;
                }
                next[..current as usize].copy_from_slice(&old[..current as usize]);
                true
            });
            if !valid {
                return Err(bounds(self.len(), current));
            }
            self.values = Storage::Owned(next);
        }
        Ok(())
    }
    pub(super) fn resize(&mut self, size: i32) -> Result<(), Failure> {
        if size < 0 {
            return Err(native_throwable_sdk::illegal_argument_message(None));
        }
        if size <= self.len() {
            self.values
                .write(|values| values[size as usize..].fill(T::default()));
        } else {
            self.ensure_capacity(size.wrapping_sub(self.size))?;
        }
        self.size = size;
        Ok(())
    }
    pub(super) fn add(&mut self, index: i32, value: T) -> Result<(), Failure> {
        self.ensure_capacity(1)?;
        let right = self.size.wrapping_sub(index);
        self.size = self.size.wrapping_add(1);
        check(self.size, index)?;
        let valid = self.values.write(|values| {
            let index = index as usize;
            let right = right as usize;
            if index >= values.len() || right > values.len().saturating_sub(index + 1) {
                return false;
            }
            if right != 0 {
                values.copy_within(index..index + right, index + 1);
            }
            values[index] = value;
            true
        });
        if valid {
            Ok(())
        } else {
            Err(bounds(self.len(), index))
        }
    }
    pub(super) fn add_slice(&mut self, array: Option<&[T]>) -> Result<(), Failure> {
        let array = array.ok_or_else(null_array)?;
        let count = array.len() as i32;
        self.ensure_capacity(count)?;
        let size = self.size;
        let valid = self.values.write(|values| {
            let begin = size as usize;
            if begin > values.len() || array.len() > values.len() - begin {
                return false;
            }
            values[begin..begin + array.len()].copy_from_slice(array);
            true
        });
        if !valid {
            return Err(bounds(self.len(), size));
        }
        self.size = self.size.wrapping_add(count);
        Ok(())
    }
    pub(super) fn add_state(
        &mut self,
        other: Option<&Self>,
        owner_class: &str,
    ) -> Result<(), Failure> {
        let other = other.ok_or_else(|| {
            native_throwable_sdk::null_pointer_message(Some(
                &format!("Attempt to read from field 'int {owner_class}.mSize' on a null object reference in method 'void {owner_class}.addAll({owner_class})'")
                    .to_utf16_vec(),
            ))
        })?;
        let count = other.size;
        self.ensure_capacity(count)?;
        let start = self.size;
        fn copy<T: Copy>(source: &[T], destination: &mut [T], start: i32, count: i32) -> bool {
            if start < 0 || count < 0 {
                return false;
            }
            let start = start as usize;
            let count = count as usize;
            if count > source.len()
                || start > destination.len()
                || count > destination.len() - start
            {
                return false;
            }
            destination[start..start + count].copy_from_slice(&source[..count]);
            true
        }
        let valid = match (&mut self.values, &other.values) {
            (Storage::Owned(destination), Storage::Owned(source)) => {
                copy(source, destination, start, count)
            }
            (Storage::Owned(destination), Storage::Shared(source)) => {
                let source = source
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                copy(&source, destination, start, count)
            }
            (Storage::Shared(destination), Storage::Owned(source)) => {
                let mut destination = destination
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                copy(source, &mut destination, start, count)
            }
            (Storage::Shared(destination), Storage::Shared(source)) => {
                if Arc::ptr_eq(destination, source) {
                    let mut values = destination
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    if start < 0
                        || count < 0
                        || count as usize > values.len()
                        || start as usize > values.len()
                        || count as usize > values.len() - start as usize
                    {
                        false
                    } else {
                        values.copy_within(0..count as usize, start as usize);
                        true
                    }
                } else if (Arc::as_ptr(source) as usize) < (Arc::as_ptr(destination) as usize) {
                    let source = source
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let mut destination = destination
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    copy(&source, &mut destination, start, count)
                } else {
                    let mut destination = destination
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let source = source
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    copy(&source, &mut destination, start, count)
                }
            }
        };
        if !valid {
            return Err(bounds(self.len(), self.size));
        }
        self.size = self.size.wrapping_add(count);
        Ok(())
    }
    pub(super) fn add_self(&mut self) -> Result<(), Failure> {
        let count = self.size;
        self.ensure_capacity(count)?;
        let valid = self.values.write(|values| {
            if count < 0 || count as usize > values.len() / 2 {
                return false;
            }
            values.copy_within(0..count as usize, count as usize);
            true
        });
        if !valid {
            return Err(bounds(self.len(), count));
        }
        self.size = self.size.wrapping_add(count);
        Ok(())
    }
    pub(super) fn get(&self, index: i32) -> Result<T, Failure> {
        check(self.size, index)?;
        self.physical_get(index)
    }
    pub(super) fn physical_get(&self, index: i32) -> Result<T, Failure> {
        let value = self
            .values
            .read(|values| values.get(index as usize).copied());
        value.ok_or_else(|| bounds(self.len(), index))
    }
    pub(super) fn set(&mut self, index: i32, value: T) -> Result<(), Failure> {
        check(self.size, index)?;
        let valid = self
            .values
            .write(|values| match values.get_mut(index as usize) {
                Some(slot) => {
                    *slot = value;
                    true
                }
                None => false,
            });
        if valid {
            Ok(())
        } else {
            Err(bounds(self.len(), index))
        }
    }
    pub(super) fn remove(&mut self, index: i32) -> Result<(), Failure> {
        check(self.size, index)?;
        let last = self.size as usize;
        let index = index as usize;
        let valid = self.values.write(|values| {
            if last > values.len() {
                return false;
            }
            values.copy_within(index + 1..last, index);
            true
        });
        if !valid {
            return Err(bounds(self.len(), index as i32));
        }
        self.size = self.size.wrapping_sub(1);
        Ok(())
    }
    pub(super) fn to_array(&self) -> Result<Vec<T>, Failure> {
        let mut result = allocate(self.size)?;
        self.values.read(|values| {
            let count = values.len().min(result.len());
            result[..count].copy_from_slice(&values[..count]);
        });
        Ok(result)
    }
    pub(super) fn try_clone(&self, validate: bool) -> Result<Self, Failure> {
        let length = self.len();
        let mut values = allocate(length)?;
        self.values.read(|old| values.copy_from_slice(old));
        if validate && (self.size < 0 || self.size > length) {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &format!(
                    "size is out of range of [0, {length}] (too {})",
                    if self.size < 0 { "low" } else { "high" }
                )
                .to_utf16_vec(),
            )));
        }
        Ok(Self {
            values: Storage::Owned(values),
            size: self.size,
        })
    }
    pub(super) fn index_of(&self, value: T) -> Result<i32, Failure>
    where
        T: PartialEq,
    {
        for index in 0..self.size {
            if self.physical_get(index)? == value {
                return Ok(index);
            }
        }
        Ok(-1)
    }
}
pub(super) fn allocate<T: Copy + Default>(size: i32) -> Result<Vec<T>, Failure> {
    if size < 0 {
        return Err(native_throwable_sdk::negative_array_size_message(Some(
            &size.to_string().to_utf16_vec(),
        )));
    }
    let mut values = Vec::new();
    values
        .try_reserve_exact(size as usize)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    values.resize(size as usize, T::default());
    Ok(values)
}
fn check(length: i32, index: i32) -> Result<(), Failure> {
    if index < 0 || index >= length {
        Err(bounds(length, index))
    } else {
        Ok(())
    }
}
fn null_array() -> Failure {
    // wrap reads array.length; Arrays.copyOf also reads original.length after
    // allocating its destination. Keep ART's actual array-length NPE message.
    native_throwable_sdk::null_pointer_message(Some(
        &"Attempt to get length of null array".to_utf16_vec(),
    ))
}
fn bounds(length: i32, index: i32) -> Failure {
    native_throwable_sdk::array_index_out_of_bounds_message(Some(
        &format!("length={length}; index={index}").to_utf16_vec(),
    ))
}

impl State<i32> {
    pub(super) fn binary_search(&self, value: i32) -> i32 {
        // Every constructor/resize/insert keeps size within capacity, including an
        // index failure after size++. Reuse the completed original helper owner.
        self.values
            .read(|values| crate::native_container_helpers::binary_search_int(values, self.size, value))
    }
}
