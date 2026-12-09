// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/util/CallbackRegistry.java
//   Copyright (C) 2015 The Android Open Source Project

//! core/java/com/android/internal/util/CallbackRegistry.java.
//!
//! Notification retains the original owner's recursive exclusion domain, on
//! the calling thread. Removal masks, rather than callback payloads, are
//! captured on the stack before the first call; newly added callbacks wait for
//! the next notification, and nested notifications see the current masks.
//!
//! Native development constraints: callbacks are nullable, shallow `Arc<C>`
//! references, not a Java Object hierarchy. A caller supplies its actual
//! receiver-equality operation to add/remove, including errors and reentry.
//! The notifier is one shared, fallible Fn; cloning a registry shares that
//! same notifier and the same callback allocations, but creates an independent
//! list. Sender/arg2 are synchronous borrows: a retaining consumer supplies an
//! owning handle type (for example Arc<T>) and clones it at the original escape
//! point. No C::clone or user equality runs under a data loan. Captures stored
//! by a callback/notifier must use a Weak backedge to their registry/owner;
//! independent registrations and returned lists retain their callback holds
//! until explicit removal/clear, their own drop, or the registry's final drop.
//! Local lifetime difference: Java's discarded callback/list holds could remain
//! until GC (and cycles could retain the containing owner); Native releases
//! those holds at the above explicit boundaries, with final C::drop after the
//! short data loan. Consumers must not rely on GC timing or strong callback
//! cycles to keep the owner alive. The recursive owner exclusion still spans
//! notification and its cleanup. No current Native ObservableServiceConnection
//! consumer is admitted by this file; its future migration must supply its
//! original callback equality, ownership and explicit unregister points.
//!
//! Java has **no finally** in notifyCallbacks. A callback failure propagates
//! unchanged and leaves notificationLevel incremented and removal masks in
//! place. Do not repair that observable failure prefix with a Drop guard.

use native_handler_runtime::CallbackFailure;
use parking_lot::{Mutex, ReentrantMutex};
use std::{cell::RefCell, sync::Arc};

type Result<T> = std::result::Result<T, CallbackFailure>;
/// The original NotifierCallback.onNotifyCallback, without a class hierarchy.
pub type Notifier<C, T, A> =
    dyn Fn(Option<Arc<C>>, Option<&T>, i32, Option<&A>) -> Result<()> + Send + Sync;
/// Original query.equals(candidate). A null query bypasses this operation.
pub type Equality<'a, C> = dyn Fn(&C, Option<&C>) -> Result<bool> + 'a;

/// data / member / original ArrayList backing slots / growth or last captured scan.
/// Each populated slot / member / same callback allocation / remove, clear, final drop.
struct State<C> {
    data: Arc<Mutex<Vec<Option<Arc<C>>>>>,
    size: i32,
    first64_removed: u64,
    remainder_removed: Option<Vec<u64>>,
    notification_level: i32,
}

/// state.data / member / original ordered callback list / explicit remove/clear or final drop.
/// state.remainder_removed / member / original lazy removal bits / clone reset or final drop.
/// notifier / member / same original notification mechanism / final registry/clone drop.
///
/// The recursive gate remains held over notification/equality, as synchronized
/// does in AOSP. Short State/backing loans always end before callbacks, errors,
/// and final callback releases; no generic Monitor or dispatch thread is used.
pub struct CallbackRegistry<C, T, A> {
    state: ReentrantMutex<RefCell<State<C>>>,
    notifier: Option<Arc<Notifier<C, T, A>>>,
}

impl<C, T, A> CallbackRegistry<C, T, A> {
    /// Original constructor also accepts a null notifier; it fails only if used.
    pub fn new(notifier: Option<Arc<Notifier<C, T, A>>>) -> Self {
        Self {
            state: ReentrantMutex::new(RefCell::new(State {
                data: Arc::new(Mutex::new(Vec::new())),
                size: 0,
                first64_removed: 0,
                remainder_removed: None,
                notification_level: 0,
            })),
            notifier,
        }
    }

    /// Original add, including lastIndexOf's query-receiver equality order.
    pub fn add(&self, callback: Option<Arc<C>>, equals: &Equality<'_, C>) -> Result<()> {
        let gate = self.state.lock();
        let index = self
            .find(&gate, callback.as_deref(), equals, true)?
            .map(|v| v.0);
        let removed = index.is_some_and(|index| is_removed(&gate.borrow(), index));
        if index.is_none() || removed {
            self.append(&gate, callback)?;
        }
        Ok(())
    }

    /// Original remove: first matching slot outside notification, last slot
    /// marked inside it. Equality may reenter and replace the physical array.
    pub fn remove(&self, callback: Option<&C>, equals: &Equality<'_, C>) -> Result<()> {
        let gate = self.state.lock();
        if gate.borrow().notification_level == 0 {
            if let Some((index, data)) = self.find(&gate, callback, equals, false)? {
                self.fast_remove(&gate, &data, index)?;
            }
        } else if let Some((index, _)) = self.find(&gate, callback, equals, true)? {
            set_removal_bit(&mut gate.borrow_mut(), index)?;
        }
        Ok(())
    }

    /// Original same-thread notification. Failure skips decrement and cleanup.
    pub fn notify_callbacks(&self, sender: Option<&T>, arg: i32, arg2: Option<&A>) -> Result<()> {
        let gate = self.state.lock();
        {
            let mut state = gate.borrow_mut();
            state.notification_level = state.notification_level.wrapping_add(1);
        }
        let (count, remainder) = {
            let state = gate.borrow();
            (
                state.size,
                state
                    .remainder_removed
                    .as_ref()
                    .map_or(-1, |v| v.len() as i32 - 1),
            )
        };
        self.notify_remainder(&gate, sender, arg, arg2, remainder)?;
        self.notify_range(&gate, sender, arg, arg2, (remainder + 2) * 64, count, 0)?;
        {
            let mut state = gate.borrow_mut();
            state.notification_level = state.notification_level.wrapping_sub(1);
        }
        if gate.borrow().notification_level == 0 {
            let remainder_count = gate.borrow().remainder_removed.as_ref().map_or(0, Vec::len);
            for index in (0..remainder_count).rev() {
                let bits = gate
                    .borrow()
                    .remainder_removed
                    .as_ref()
                    .map_or(0, |v| v[index]);
                if bits != 0 {
                    self.remove_marked(&gate, (index as i32 + 1) * 64, bits)?;
                    if let Some(remainder) = gate.borrow_mut().remainder_removed.as_mut() {
                        remainder[index] = 0;
                    }
                }
            }
            let bits = gate.borrow().first64_removed;
            if bits != 0 {
                self.remove_marked(&gate, 0, bits)?;
                gate.borrow_mut().first64_removed = 0;
            }
        }
        Ok(())
    }

    fn notify_remainder(
        &self,
        state: &RefCell<State<C>>,
        sender: Option<&T>,
        arg: i32,
        arg2: Option<&A>,
        index: i32,
    ) -> Result<()> {
        if index < 0 {
            let (end, bits) = {
                let state = state.borrow();
                (state.size.min(64), state.first64_removed)
            };
            self.notify_range(state, sender, arg, arg2, 0, end, bits)
        } else {
            let (bits, end) = {
                let state = state.borrow();
                let bits = state
                    .remainder_removed
                    .as_ref()
                    .and_then(|v| v.get(index as usize))
                    .copied()
                    .ok_or_else(|| {
                        array_bounds(state.remainder_removed.as_ref().map_or(0, Vec::len), index)
                    })?;
                (bits, state.size.min((index + 2) * 64))
            };
            self.notify_remainder(state, sender, arg, arg2, index - 1)?;
            self.notify_range(state, sender, arg, arg2, (index + 1) * 64, end, bits)
        }
    }

    fn notify_range(
        &self,
        state: &RefCell<State<C>>,
        sender: Option<&T>,
        arg: i32,
        arg2: Option<&A>,
        start: i32,
        end: i32,
        bits: u64,
    ) -> Result<()> {
        let mut mask = 1_u64;
        for index in start..end {
            if bits & mask == 0 {
                let callback = get(state, index)?;
                let notifier = self
                    .notifier
                    .as_ref()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                notifier(callback, sender, arg, arg2)?;
            }
            // Shift the value, not the index: Java's bitMask becomes zero
            // after bit 63, including the unbounded, unmasked tail segment.
            mask <<= 1;
        }
        Ok(())
    }

    fn remove_marked(&self, state: &RefCell<State<C>>, start: i32, bits: u64) -> Result<()> {
        for offset in (0..64).rev() {
            if bits & (1_u64 << offset) != 0 {
                let index = start + offset;
                let data = {
                    let state = state.borrow();
                    check_index(index, state.size)?;
                    state.data.clone()
                };
                self.fast_remove(state, &data, index)?;
            }
        }
        Ok(())
    }

    /// Independent list; its references still denote the original callbacks.
    pub fn copy_listeners(&self) -> Result<Vec<Option<Arc<C>>>> {
        let gate = self.state.lock();
        copy_listeners(&gate)
    }

    /// Original empty query, excluding pending removals during notification.
    pub fn is_empty(&self) -> bool {
        let gate = self.state.lock();
        let state = gate.borrow();
        if state.size == 0 {
            true
        } else if state.notification_level == 0 {
            false
        } else {
            (0..state.size).all(|index| is_removed(&state, index))
        }
    }

    /// Original clear: empty immediately outside notification, otherwise mark
    /// all existing slots without changing the current notification's masks.
    pub fn clear(&self) -> Result<()> {
        let gate = self.state.lock();
        if gate.borrow().notification_level == 0 {
            let (data, end) = {
                let mut state = gate.borrow_mut();
                let end = state.size;
                state.size = 0;
                (state.data.clone(), end)
            };
            for index in 0..end {
                let retired = data.lock()[index as usize].take();
                drop(retired);
            }
        } else {
            let end = gate.borrow().size;
            for index in (0..end).rev() {
                set_removal_bit(&mut gate.borrow_mut(), index)?;
            }
        }
        Ok(())
    }

    /// Cloneable's VM CloneNotSupportedException path is unreachable for the
    /// original concrete class. Allocation failure remains a fallible result.
    pub fn try_clone(&self) -> Result<Self> {
        let gate = self.state.lock();
        let clone = Self::new(self.notifier.clone());
        let state = clone.state.lock();
        let count = gate.borrow().size;
        for index in 0..count {
            if !is_removed(&gate.borrow(), index) {
                clone.append(&state, get(&gate, index)?)?;
            }
        }
        drop(state);
        Ok(clone)
    }

    fn find(
        &self,
        state: &RefCell<State<C>>,
        query: Option<&C>,
        equals: &Equality<'_, C>,
        reverse: bool,
    ) -> Result<Option<(i32, Arc<Mutex<Vec<Option<Arc<C>>>>>)>> {
        let (data, end) = {
            let state = state.borrow();
            (state.data.clone(), state.size)
        };
        for offset in 0..end {
            let index = if reverse { end - offset - 1 } else { offset };
            let selected = {
                let slots = data.lock();
                slots
                    .get(index as usize)
                    .cloned()
                    .ok_or_else(|| array_bounds(slots.len(), index))?
            };
            let equal = match query {
                None => selected.is_none(),
                Some(query) => equals(query, selected.as_deref())?,
            };
            if equal {
                return Ok(Some((index, data)));
            }
        }
        Ok(None)
    }

    fn append(&self, state: &RefCell<State<C>>, callback: Option<Arc<C>>) -> Result<()> {
        let (mut data, size) = {
            let state = state.borrow();
            (state.data.clone(), state.size)
        };
        let capacity = data.lock().len();
        if size as usize == capacity {
            let length = if capacity == 0 {
                10
            } else {
                capacity
                    .checked_add((capacity >> 1).max(1))
                    .filter(|&length| length <= i32::MAX as usize)
                    .ok_or_else(native_throwable_sdk::out_of_memory_failure)?
            };
            let mut next = Vec::new();
            next.try_reserve_exact(length)
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            next.extend(data.lock().iter().cloned());
            next.resize_with(length, || None);
            let next = Arc::new(Mutex::new(next));
            let old = std::mem::replace(&mut state.borrow_mut().data, next.clone());
            data = next;
            drop(old);
        }
        let retired = {
            let mut values = data.lock();
            let slot = values
                .get_mut(size as usize)
                .ok_or_else(|| array_bounds(capacity, size))?;
            std::mem::replace(slot, callback)
        };
        state.borrow_mut().size = size.wrapping_add(1);
        drop(retired);
        Ok(())
    }

    fn fast_remove(
        &self,
        state: &RefCell<State<C>>,
        data: &Arc<Mutex<Vec<Option<Arc<C>>>>>,
        index: i32,
    ) -> Result<()> {
        let new_size = state.borrow().size.wrapping_sub(1);
        let length = data.lock().len();
        if new_size > index && (index < 0 || new_size as usize >= length) {
            let message: Vec<u16> = format!(
                "src.length={length} srcPos={} dst.length={length} dstPos={index} length={}",
                index.wrapping_add(1),
                new_size.wrapping_sub(index)
            )
            .encode_utf16()
            .collect();
            return Err(native_throwable_sdk::array_index_out_of_bounds_message(
                Some(&message),
            ));
        }
        let retired = {
            let mut values = data.lock();
            if new_size > index {
                values[index as usize..=new_size as usize].rotate_left(1);
            }
            // es[size = newSize] commits size before checking the final store.
            state.borrow_mut().size = new_size;
            values
                .get_mut(new_size as usize)
                .ok_or_else(|| array_bounds(length, new_size))?
                .take()
        };
        drop(retired);
        Ok(())
    }
}

fn get<C>(state: &RefCell<State<C>>, index: i32) -> Result<Option<Arc<C>>> {
    let (data, size) = {
        let state = state.borrow();
        (state.data.clone(), state.size)
    };
    check_index(index, size)?;
    let value = {
        let slots = data.lock();
        slots
            .get(index as usize)
            .cloned()
            .ok_or_else(|| array_bounds(slots.len(), index))?
    };
    Ok(value)
}
fn check_index(index: i32, size: i32) -> Result<()> {
    if index < 0 || index >= size {
        let message: Vec<u16> = format!("Index {index} out of bounds for length {size}")
            .encode_utf16()
            .collect();
        Err(native_throwable_sdk::index_out_of_bounds_message(Some(
            &message,
        )))
    } else {
        Ok(())
    }
}
fn array_bounds(length: usize, index: i32) -> CallbackFailure {
    let message: Vec<u16> = format!("length={length}; index={index}")
        .encode_utf16()
        .collect();
    native_throwable_sdk::array_index_out_of_bounds_message(Some(&message))
}
fn is_removed<C>(state: &State<C>, index: i32) -> bool {
    if index < 64 {
        state.first64_removed & (1_u64 << (index & 63)) != 0
    } else {
        state
            .remainder_removed
            .as_ref()
            .and_then(|v| v.get((index / 64 - 1) as usize))
            .is_some_and(|bits| bits & (1_u64 << (index % 64)) != 0)
    }
}
fn set_removal_bit<C>(state: &mut State<C>, index: i32) -> Result<()> {
    if index < 64 {
        state.first64_removed |= 1_u64 << (index & 63);
    } else {
        let remainder_index = (index / 64 - 1) as usize;
        // Keep the original strict '<' test, including its index==length
        // bounds failure after callbacks grow the list during notification.
        if state
            .remainder_removed
            .as_ref()
            .is_none_or(|v| v.len() < remainder_index)
        {
            let length = (state.size / 64) as usize;
            let mut next = Vec::new();
            next.try_reserve_exact(length)
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            next.resize(length, 0);
            if let Some(previous) = state.remainder_removed.as_ref() {
                if previous.len() > length {
                    let message: Vec<u16> = format!(
                        "src.length={} srcPos=0 dst.length={length} dstPos=0 length={}",
                        previous.len(),
                        previous.len()
                    )
                    .encode_utf16()
                    .collect();
                    return Err(native_throwable_sdk::array_index_out_of_bounds_message(
                        Some(&message),
                    ));
                }
                next[..previous.len()].copy_from_slice(previous);
            }
            state.remainder_removed = Some(next);
        }
        let length = state.remainder_removed.as_ref().map_or(0, Vec::len);
        let bits = state
            .remainder_removed
            .as_mut()
            .and_then(|v| v.get_mut(remainder_index))
            .ok_or_else(|| array_bounds(length, remainder_index as i32))?;
        *bits |= 1_u64 << (index % 64);
    }
    Ok(())
}
fn copy_listeners<C>(state: &RefCell<State<C>>) -> Result<Vec<Option<Arc<C>>>> {
    let size = state.borrow().size;
    if size < 0 {
        let message: Vec<u16> = format!("Illegal Capacity: {size}").encode_utf16().collect();
        return Err(native_throwable_sdk::illegal_argument_message(Some(
            &message,
        )));
    }
    let mut copied = Vec::new();
    copied
        .try_reserve_exact(size as usize)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    for index in 0..size {
        if !is_removed(&state.borrow(), index) {
            copied.push(get(state, index)?);
        }
    }
    Ok(copied)
}
