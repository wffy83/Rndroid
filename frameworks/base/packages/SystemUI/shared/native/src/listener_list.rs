// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Typed storage for app-owned listeners, with live slots borrowed for each callback.
use std::{collections::TryReserveError, sync::{Arc, Mutex}};

#[derive(Clone, Copy)]
/// The iteration form used by the original listener collection.
pub enum Traversal {
    /// Ascending indexing with the entry count captured before the first call.
    Forward,
    /// Descending indexing with the entry count captured before the first call.
    Reverse,
    /// Iterator order with a structural modification check before each next entry.
    FailFast,
    /// ArrayList.forEach also checks for a structural change after the last callback.
    FailFastForEach,
}

#[derive(Debug, PartialEq, Eq)]
/// Original iteration failures.
pub enum ListenerError {
    /// The current structure changed after the iterator started.
    Modified,
    /// A live indexed lookup could no longer find its captured slot.
    Index {
        /// Requested original slot.
        index: usize,
        /// Current number of slots.
        size: usize,
    },
    /// The selected slot contains a null listener.
    Null,
}

#[cfg(target_os = "android")]
impl ListenerError {
    /// Creates the corresponding Android exception for a listener callback.
    pub fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        use native_throwable_sdk as throwable;
        match self {
            ListenerError::Modified => throwable::concurrent_modification_failure(),
            ListenerError::Index { index, size } => throwable::index_out_of_bounds_message(Some(
                &format!("Index {index} out of bounds for length {size}").encode_utf16().collect::<Vec<_>>(),
            )),
            ListenerError::Null => throwable::null_pointer_failure(),
        }
    }
}

struct Fields<T: ?Sized> {
    listeners: Vec<Option<(u64, Arc<T>)>>,
    mod_count: i32,
}

/// A list of nullable listener entries keyed by the original object identity.
pub struct ListenerList<T: ?Sized>(Mutex<Fields<T>>);
impl<T: ?Sized> Default for ListenerList<T> {
    fn default() -> Self {
        Self(Mutex::new(Fields { listeners: Vec::new(), mod_count: 0 }))
    }
}

impl<T: ?Sized> ListenerList<T> {
    /// Appends the same listener or null value.
    pub fn add(&self, entry: Option<(u64, Arc<T>)>) -> Result<(), TryReserveError> {
        let mut fields = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.mod_count = fields.mod_count.wrapping_add(1);
        fields.listeners.try_reserve(1)?;
        fields.listeners.push(entry);
        Ok(())
    }

    /// Removes the first matching listener, releasing it after the storage lock.
    pub fn remove(&self, identity: Option<u64>) {
        let retired = {
            let mut fields = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.listeners.iter().position(|entry| entry.as_ref().map(|(key, _)| *key) == identity)
                .map(|index| {
                    fields.mod_count = fields.mod_count.wrapping_add(1);
                    fields.listeners.remove(index)
                })
        };
        drop(retired);
    }

    /// Whether the live list has any entries, including null entries.
    pub fn is_empty(&self) -> bool {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).listeners.is_empty()
    }

    /// Appends one snapshot of the source list after releasing the source lock.
    pub fn add_all(&self, source: &Self) -> Result<(), TryReserveError> {
        let snapshot = {
            let source = source.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut snapshot = Vec::new();
            snapshot.try_reserve_exact(source.listeners.len())?;
            snapshot.extend(source.listeners.iter().cloned());
            snapshot
        };
        let mut fields = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.mod_count = fields.mod_count.wrapping_add(1);
        fields.listeners.try_reserve(snapshot.len())?;
        fields.listeners.extend(snapshot);
        Ok(())
    }

    /// Clears the visible list before releasing its retired listeners.
    pub fn clear(&self) {
        let retired = {
            let mut fields = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.mod_count = fields.mod_count.wrapping_add(1);
            std::mem::take(&mut fields.listeners)
        };
        drop(retired);
    }

    /// Visits live entries with the caller's original traversal and error order.
    pub fn visit<E>(&self, traversal: Traversal, convert: impl Fn(ListenerError) -> E,
        mut callback: impl FnMut(&T) -> Result<(), E>) -> Result<(), E> {
        let (limit, expected) = {
            let fields = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.listeners.len(), fields.mod_count)
        };
        let check_modification = matches!(traversal, Traversal::FailFast | Traversal::FailFastForEach);
        for offset in 0..limit {
            let index = match traversal {
                Traversal::Reverse => limit - 1 - offset,
                Traversal::Forward | Traversal::FailFast | Traversal::FailFastForEach => offset,
            };
            let listener = self.get(index, check_modification.then_some(expected))
                .map_err(&convert)?;
            callback(&listener)?;
        }
        if matches!(traversal, Traversal::FailFastForEach)
            && self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).mod_count != expected {
            return Err(convert(ListenerError::Modified));
        }
        Ok(())
    }

    fn get(&self, index: usize, expected: Option<i32>) -> Result<Arc<T>, ListenerError> {
        let fields = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if expected.is_some_and(|count| count != fields.mod_count) {
            return Err(ListenerError::Modified);
        }
        fields.listeners.get(index)
            .ok_or(ListenerError::Index { index, size: fields.listeners.len() })?
            .as_ref().map(|(_, listener)| listener.clone()).ok_or(ListenerError::Null)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::convert::identity;

    fn list() -> ListenerList<u64> {
        let list = ListenerList::default();
        for key in 1..=3 { list.add(Some((key, Arc::new(key)))).unwrap(); }
        list
    }

    #[test]
    fn iterator_checks_mutation_until_its_captured_limit() {
        let list = list();
        let mut calls = Vec::new();
        let result = list.visit(Traversal::FailFast, identity, |listener| {
            calls.push(*listener);
            list.remove(Some(2));
            list.remove(Some(3));
            Ok(())
        });
        assert_eq!(calls, [1]);
        assert_eq!(result, Err(ListenerError::Modified));

        let result = list.visit(Traversal::FailFast, identity, |_| {
            list.add(Some((2, Arc::new(2)))).unwrap();
            Ok(())
        });
        assert_eq!(result, Ok(()));
    }

    #[test]
    fn array_list_for_each_checks_for_a_change_in_its_last_callback() {
        let list = ListenerList::default();
        list.add(Some((1, Arc::new(1)))).unwrap();
        let result = list.visit(Traversal::FailFastForEach, identity, |listener| {
            assert_eq!(*listener, 1);
            list.remove(Some(1));
            Ok(())
        });
        assert_eq!(result, Err(ListenerError::Modified));
        assert!(list.is_empty());
    }

    #[test]
    fn indexed_traversal_reads_each_live_slot() {
        let forward = list();
        let mut calls = Vec::new();
        let result = forward.visit(Traversal::Forward, identity, |listener| {
            calls.push(*listener);
            if *listener == 1 { forward.remove(Some(2)); }
            Ok(())
        });
        assert_eq!(calls, [1, 3]);
        assert_eq!(result, Err(ListenerError::Index { index: 2, size: 2 }));

        let reverse = list();
        calls.clear();
        reverse.visit(Traversal::Reverse, identity, |listener| {
            calls.push(*listener);
            if *listener == 3 { reverse.remove(Some(2)); }
            Ok(())
        }).unwrap();
        assert_eq!(calls, [3, 3, 1]);
    }

    #[test]
    fn identity_removes_the_first_matching_listener() {
        let list = ListenerList::default();
        list.add(Some((7, Arc::new(1)))).unwrap();
        list.add(Some((7, Arc::new(2)))).unwrap();
        list.add(None).unwrap();
        list.remove(Some(7));
        let mut calls = Vec::new();
        let result = list.visit(Traversal::Forward, identity, |listener| {
            calls.push(*listener);
            Ok(())
        });
        assert_eq!(calls, [2]);
        assert_eq!(result, Err(ListenerError::Null));
        list.remove(None);
        list.visit(Traversal::Forward, identity, |listener| {
            assert_eq!(*listener, 2);
            Ok(())
        }).unwrap();
    }

    #[test]
    fn binder_snapshot_retains_the_original_entries_until_clear() {
        let registered = list();
        let pending = ListenerList::default();
        pending.add_all(&registered).unwrap();
        let mut calls = Vec::new();
        pending.visit(Traversal::Reverse, identity, |listener| {
            calls.push(*listener);
            registered.remove(Some(2));
            Ok(())
        }).unwrap();
        assert_eq!(calls, [3, 2, 1]);
        pending.clear();
        assert!(pending.is_empty());
        assert!(!registered.is_empty());
    }
}
