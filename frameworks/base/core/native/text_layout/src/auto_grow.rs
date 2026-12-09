// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AutoGrowArray storage for MeasuredParagraph. A backing primitive
//! array keeps its own allocation when getRawArray escapes; growth replaces
//! that array and copies only mSize, not its stale unused suffix.
use native_handler_runtime::CallbackFailure;
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Mutex, MutexGuard};

/// The original primitive-array allocation, with an immutable physical length.
pub struct PrimitiveArray<T> { values: Mutex<Box<[T]>> }
/// A bounded element borrow, which cannot replace the backing Box or resize it.
pub struct Elements<'a, T>(MutexGuard<'a, Box<[T]>>);
impl<T> Deref for Elements<'_, T> {
    type Target = [T];
    fn deref(&self) -> &[T] { &self.0 }
}
impl<T> DerefMut for Elements<'_, T> {
    fn deref_mut(&mut self) -> &mut [T] { &mut self.0 }
}
impl<T: Copy + Default> PrimitiveArray<T> {
    /// Original fixed primitive-array allocation shared with DynamicLayout.
    pub fn new(length: usize) -> Result<Arc<Self>, CallbackFailure> {
        let mut values = Vec::new();
        values.try_reserve_exact(length).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        values.resize(length, T::default());
        Ok(Arc::new(Self { values: Mutex::new(values.into_boxed_slice()) }))
    }
    /// Same live primitive elements, with no replaceable-array guard exposed.
    pub fn elements(&self) -> Elements<'_, T> {
        Elements(self.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
    }
    /// Immutable physical array length, not AutoGrowArray's logical mSize.
    pub fn len(&self) -> usize { self.elements().len() }
    /// Original zero-length fact.
    pub fn is_empty(&self) -> bool { self.len() == 0 }
}
/// The three actual android.text primitive specializations and original shared
/// EmptyArray constants. This is a language carrier, not another array owner.
pub trait Primitive: Copy + Default + Send + 'static {
    /// Same per-primitive EmptyArray object, not a new empty array per paragraph.
    fn empty_array() -> Arc<PrimitiveArray<Self>>;
}
macro_rules! primitive {
    ($ty:ty, $field:ident) => {
        static $field: Mutex<Option<Arc<PrimitiveArray<$ty>>>> = Mutex::new(None);
        impl Primitive for $ty {
            fn empty_array() -> Arc<PrimitiveArray<Self>> {
                let mut field = $field.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                field.get_or_insert_with(|| Arc::new(PrimitiveArray {
                    values: Mutex::new(Box::new([])),
                })).clone()
            }
        }
    };
}
primitive!(u8, EMPTY_BYTE);
primitive!(i32, EMPTY_INT);
primitive!(f32, EMPTY_FLOAT);

/// Same AutoGrowArray object, its logical size and its replaceable raw array.
pub struct AutoGrowArray<T: Primitive> { values: Arc<PrimitiveArray<T>>, size: usize }
impl<T: Primitive> AutoGrowArray<T> {
    /// The original hidden consumer supplies a nonnegative Android array length.
    pub fn new(capacity: usize) -> Result<Arc<Mutex<Self>>, CallbackFailure> {
        let values = if capacity == 0 { T::empty_array() } else { PrimitiveArray::new(capacity)? };
        Ok(Arc::new(Mutex::new(Self { values, size: 0 })))
    }
    /// Original getSize.
    pub fn size(&self) -> usize { self.size }
    /// Same original getRawArray allocation, including its unused suffix.
    pub fn raw_array(&self) -> Arc<PrimitiveArray<T>> { self.values.clone() }
    /// Synchronous original element-array borrowing; use raw_array for escape.
    pub fn raw(&self) -> Elements<'_, T> { self.values.elements() }
    /// Same original writable elements, without array replacement/resize access.
    pub fn raw_mut(&self) -> Elements<'_, T> { self.values.elements() }
    /// Original MeasuredParagraph's valid, nonnegative resize argument.
    pub fn resize(&mut self, size: usize) -> Result<(), CallbackFailure> {
        if size > self.values.len() { self.ensure_capacity(size - self.size)?; }
        self.size = size; Ok(())
    }
    fn ensure_capacity(&mut self, count: usize) -> Result<(), CallbackFailure> {
        let requested = self.size + count;
        if requested >= self.values.len() {
            let target = (self.size as i32).wrapping_add(
                if self.size < 6 { 12 } else { (self.size >> 1) as i32 });
            let capacity = if target > requested as i32 { target as usize } else { requested };
            let values = PrimitiveArray::new(capacity)?;
            values.elements()[..self.size].copy_from_slice(&self.values.elements()[..self.size]);
            self.values = values;
        }
        Ok(())
    }
    /// Capacity allocation precedes mSize++; its real array store follows the
    /// increment. The typed internal caller supplies a representable size.
    pub fn append(&mut self, value: T) -> Result<(), CallbackFailure> {
        self.ensure_capacity(1)?;
        let index = self.size;
        self.size += 1;
        self.values.elements()[index] = value;
        Ok(())
    }
    /// Original clear retains all backing elements and their aliases.
    pub fn clear(&mut self) { self.size = 0; }
    /// Old raw-array aliases remain valid; only this field moves to EmptyArray.
    pub fn clear_releasing_large_array(&mut self) {
        self.clear();
        if self.values.len() > 10000 { self.values = T::empty_array(); }
    }
}
