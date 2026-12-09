// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original SystemUI DumpManager registration and log-buffer freeze operations.
use native_handler_runtime::CallbackFailure;
use crate::log::log_buffer::LogBuffer;
use parking_lot::{Mutex, ReentrantMutex};
use std::sync::Arc;

/// Identity of an actual SystemUI Dumpable/LogBuffer, never a replacement diagnostic object.
/// The admitted startup receivers use Object.equals identity, not a value reconstruction.
pub trait Dumpable: Send + Sync {}

#[derive(Clone, Copy)]
pub enum DumpPriority { Critical, Normal }

struct RegisteredDumpable<T: ?Sized> {
    object: Arc<T>,
    priority: DumpPriority,
}

struct Registrations<T: ?Sized>(Vec<(String, RegisteredDumpable<T>)>);

impl<T: ?Sized> Registrations<T> {
    fn index(&self, name: &str) -> Result<usize, usize> {
        self.0.binary_search_by(|(registered, _)| registered.as_str().cmp(name))
    }

    fn get(&self, name: &str) -> Option<&RegisteredDumpable<T>> {
        self.index(name).ok().map(|index| &self.0[index].1)
    }

    fn insert(
        &mut self, name: &str, registration: RegisteredDumpable<T>,
    ) -> Option<RegisteredDumpable<T>> {
        match self.index(name) {
            Ok(index) => Some(std::mem::replace(&mut self.0[index].1, registration)),
            Err(index) => {
                self.0.insert(index, (name.to_owned(), registration));
                None
            }
        }
    }

    fn remove(&mut self, name: &str) -> Option<RegisteredDumpable<T>> {
        self.index(name).ok().map(|index| self.0.remove(index).1)
    }

    fn iter(&self) -> impl Iterator<Item = (&str, &RegisteredDumpable<T>)> {
        self.0.iter().map(|(name, registration)| (name.as_str(), registration))
    }
}

struct Entries {
    dumpables: Registrations<dyn Dumpable>,
    buffers: Registrations<LogBuffer>,
}
impl Entries {
    fn identity_for_name(&self, name: &str) -> Option<*const ()> {
        self.dumpables.get(name).map(|entry| Arc::as_ptr(&entry.object) as *const ())
            .or_else(|| self.buffers.get(name).map(|buffer| Arc::as_ptr(&buffer.object).cast()))
    }
}

/// The original component-scoped DumpManager and its two alphabetically ordered maps.
/// It retains the actual registered objects. Registrants do not retain the manager back.
pub struct DumpManager {
    monitor: ReentrantMutex<()>,
    entries: Mutex<Entries>,
}
impl DumpManager {
    pub fn new() -> Arc<Self> {
        Arc::new(Self { monitor: ReentrantMutex::new(()), entries: Mutex::new(Entries {
            dumpables: Registrations(Vec::new()), buffers: Registrations(Vec::new()),
        }) })
    }
    /// Original registerDumpable(name,module) delegates to CRITICAL.
    pub fn register_dumpable(&self, name: &str, object: Arc<dyn Dumpable>)
        -> Result<(), CallbackFailure> {
        self.register_dumpable_with_priority(name, object, DumpPriority::Critical)
    }
    pub fn register_dumpable_with_priority(&self, name: &str, object: Arc<dyn Dumpable>,
        priority: DumpPriority) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.lock();
        {
            let entries = self.entries.lock();
            let existing = entries.identity_for_name(name);
            // Object.equals for these actual Dumpable instances is allocation identity.
            // A trait's vtable is not unique, so compare only the retained Arc data pointers.
            if matches!(existing, Some(value) if !std::ptr::eq(value, Arc::as_ptr(&object) as *const ())) {
                drop(entries);
                return Err(native_throwable_sdk::illegal_argument_message(
                    Some(&format!("'{name}' is already registered").encode_utf16().collect::<Vec<_>>())));
            }
        }
        // Release any displaced owner after leaving the extra map field guard,
        // while the original synchronized registration monitor is still held.
        let retired = self.entries.lock().dumpables.insert(name,
            RegisteredDumpable { object, priority });
        drop(retired);
        Ok(())
    }
    pub fn unregister_dumpable(&self, name: &str) {
        let _monitor = self.monitor.lock();
        let retired = self.entries.lock().dumpables.remove(name);
        drop(retired);
    }
    /// Original registerBuffer, with the same cross-map assignment test and
    /// NORMAL priority. The buffer is the actual LogBuffer allocation.
    pub fn register_buffer(&self, name: &str, object: Arc<LogBuffer>)
        -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.lock();
        {
            let entries = self.entries.lock();
            let existing = entries.identity_for_name(name);
            if matches!(existing, Some(value) if !std::ptr::eq(value, Arc::as_ptr(&object).cast())) {
                drop(entries);
                return Err(native_throwable_sdk::illegal_argument_message(Some(
                    &format!("'{name}' is already registered").encode_utf16().collect::<Vec<_>>())));
            }
        }
        let retired = self.entries.lock().buffers.insert(name,
            RegisteredDumpable { object, priority: DumpPriority::Normal });
        drop(retired);
        Ok(())
    }

    pub(crate) fn freeze_buffers(&self) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.lock();
        let buffers: Vec<_> = self.entries.lock().buffers.iter().map(|(_, entry)| entry.object.clone()).collect();
        for buffer in buffers {
            buffer.freeze()?;
        }
        Ok(())
    }

    pub(crate) fn unfreeze_buffers(&self) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.lock();
        let buffers: Vec<_> = self.entries.lock().buffers.iter().map(|(_, entry)| entry.object.clone()).collect();
        for buffer in buffers {
            buffer.unfreeze()?;
        }
        Ok(())
    }

    pub(crate) fn dump_buffers(&self, tail: usize,
        mut line: impl FnMut(&[u16]) -> Result<(), CallbackFailure>,
    ) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.lock();
        let buffers: Vec<_> = self.entries.lock().buffers.iter().map(|(name, entry)|
            (name.to_owned(), entry.object.clone())).collect();
        for (name, buffer) in buffers {
            line(&[])?;
            line(&[])?;
            line(&format!("BUFFER {name}:").encode_utf16().collect::<Vec<_>>())?;
            line(&"============================================================================"
                .encode_utf16().collect::<Vec<_>>())?;
            buffer.dump(tail, &mut line)?;
        }
        Ok(())
    }
    /// Original live registered object/priority, for the same manager's eventual dump reader.
    pub fn registered_dumpable(&self, name: &str)
        -> Option<(Arc<dyn Dumpable>, DumpPriority)> {
        let _monitor = self.monitor.lock();
        self.entries.lock().dumpables.get(name)
            .map(|value| (Arc::clone(&value.object), value.priority))
    }
}
