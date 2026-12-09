// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Complete com.android.internal.util.RingBuffer.java.
//! Holding table: buffer / members / same nullable object references / overwrite or clear;
//! factory / member / statically bound original createNewItem METHOD / final drop.
//! Generic T is a cheap, nonvirtual retained object handle: Clone preserves the
//! SAME object/code and never clones a payload or calls APP code.
//! Java Class/reflection becomes a typed method binding, not a raw constructor:
//! the default-method adapter maps IllegalAccessException/InstantiationException
//! (including either propagated from a constructor body) to None; other original
//! failures propagate. A real createNewItem override keeps its own CF behavior.
//! No reflection registry or dynamic class layer is built. Fields are unsynchronized.
//! P2 coverage boundary: current products only append; no product supplies a
//! default-constructor adapter. Samples cover accessible/no-constructor bindings
//! but do not verify those two checked constructor-body catches.
use native_handler_runtime::CallbackFailure;
use std::cell::{Cell, RefCell};
/// Original bounded array. Null entries still count after append(null).
/// Holding table:
/// - buffer / members / same nullable object handles / overwrite, clear or last buffer hold.
/// - factory / member / statically bound original construction/override callable / buffer end.
/// The callable must not strongly capture this buffer; reentrant callbacks use a backedge.
/// Local lifetime difference: Java later GC becomes immediate native last-hold retirement,
/// outside RefCell loans. Escaping values returned by getNextSlot/toArray retain themselves.
pub struct RingBuffer<T, F = fn() -> Result<Option<T>, CallbackFailure>> {
    buffer: RefCell<Vec<Option<T>>>,
    cursor: Cell<i64>,
    factory: Option<F>,
}
impl<T> RingBuffer<T> {
    /// Constructs the no-item-factory binding, used by the append-only native consumers.
    pub fn new(capacity: i32) -> Result<Self, CallbackFailure> {
        Self::with_factory(capacity, None)
    }
}
impl<T, F: Fn() -> Result<Option<T>, CallbackFailure>> RingBuffer<T, F> {
    /// Binds the complete original createNewItem method. A default binding must
    /// include its IllegalAccess/Instantiation-to-null catch; an override keeps
    /// its original errors. This callable is never an unadapted raw constructor.
    pub fn with_factory(capacity: i32, factory: Option<F>) -> Result<Self, CallbackFailure> {
        if capacity <= 0 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"A RingBuffer cannot have 0 capacity"
                    .encode_utf16()
                    .collect::<Vec<_>>(),
            )));
        }
        let mut buffer = Vec::new();
        buffer
            .try_reserve_exact(capacity as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        buffer.resize_with(capacity as usize, || None);
        Ok(Self {
            buffer: RefCell::new(buffer),
            cursor: Cell::new(0),
            factory,
        })
    }
    /// Original signed Math.min; a wrapped negative cursor is not silently clamped.
    pub fn size(&self) -> i32 {
        (self.buffer.borrow().len() as i64).min(self.cursor.get()) as i32
    }
    /// Original size comparison, independent of null entries.
    pub fn is_empty(&self) -> bool {
        self.size() == 0
    }
    fn index(&self, cursor: i64) -> usize {
        (cursor % self.buffer.borrow().len() as i64).unsigned_abs() as usize
    }
    /// Original live-size loop. Final member releases happen outside the array loan.
    pub fn clear(&self) {
        let mut i = 0;
        while i < self.size() {
            let old = self.buffer.borrow_mut()[i as usize].take();
            drop(old);
            i += 1;
        }
        self.cursor.set(0);
    }
    /// Original postincrement precedes storing. Return the displaced value for lock-free retirement.
    pub fn append(&self, value: Option<T>) -> Option<T> {
        let cursor = self.cursor.get();
        self.cursor.set(cursor.wrapping_add(1));
        let index = self.index(cursor);
        let old = {
            let mut buffer = self.buffer.borrow_mut();
            std::mem::replace(&mut buffer[index], value)
        };
        old
    }
    /// Dispatches the bound original method. Its default-constructor catch policy
    /// is already part of that binding; actual overrides propagate their own CF.
    pub fn create_new_item(&self) -> Result<Option<T>, CallbackFailure> {
        match &self.factory {
            Some(factory) => factory(),
            None => Ok(None),
        }
    }
    /// Advances before construction. Reentrant construction can replace the same slot; the
    /// outer result replaces that live value, just as the original array assignment does.
    pub fn get_next_slot(&self) -> Result<Option<T>, CallbackFailure>
    where
        T: Clone,
    {
        let cursor = self.cursor.get();
        self.cursor.set(cursor.wrapping_add(1));
        let index = self.index(cursor);
        let missing = self.buffer.borrow()[index].is_none();
        if missing {
            let value = self.create_new_item()?;
            let old = {
                let mut buffer = self.buffer.borrow_mut();
                std::mem::replace(&mut buffer[index], value)
            };
            drop(old);
        }
        let value = { self.buffer.borrow()[index].clone() };
        Ok(value)
    }
    /// Original independent array of the same element identities, oldest to newest.
    pub fn to_array(&self) -> Result<Vec<Option<T>>, CallbackFailure>
    where
        T: Clone,
    {
        let size = self.size();
        if size < 0 {
            return Err(native_throwable_sdk::negative_array_size_message(Some(
                &size.to_string().encode_utf16().collect::<Vec<_>>(),
            )));
        }
        let mut output = Vec::new();
        output
            .try_reserve_exact(size as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        output.extend(self.buffer.borrow()[..size as usize].iter().cloned());
        let mut cursor = self.cursor.get().wrapping_sub(1);
        for index in (0..output.len()).rev() {
            let next = self.buffer.borrow()[self.index(cursor)].clone();
            let old = std::mem::replace(&mut output[index], next);
            drop(old);
            cursor = cursor.wrapping_sub(1);
        }
        Ok(output)
    }
}
