// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/LockGuard.java
// Copyright (C) 2016 The Android Open Source Project

//! Original LockGuard fixed slots and identity labels in system_server.
use once_cell::sync::Lazy;
use std::sync::{Arc, Mutex};

const LABELS: [&str; 9] = [
    "APP_OPS", "POWER", "USER", "PACKAGES", "STORAGE", "WINDOW", "PROCESS", "ACTIVITY", "DPMS",
];
pub const INDEX_WINDOW: usize = 5;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidIndex(pub usize);

impl std::fmt::Display for InvalidIndex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "LockGuard fixed index {} outside 0..{}", self.0, LABELS.len())
    }
}
impl std::error::Error for InvalidIndex {}

type Lock = Arc<dyn Send + Sync>;
struct KnownLock {
    identity: Lock,
    label: String,
    do_wtf: bool,
}
struct Registry {
    fixed: [Option<Lock>; LABELS.len()],
    known: Vec<KnownLock>,
}
static REGISTRY: Lazy<Mutex<Registry>> = Lazy::new(|| Mutex::new(Registry {
    fixed: std::array::from_fn(|_| None),
    known: Vec::new(),
}));

/// Installs the original lock identity in the fixed slot and the known-lock table.
/// The known entry keeps its strong reference when a later install replaces the slot.
pub fn install_lock<T: Send + Sync + 'static>(lock: &Arc<T>, index: usize)
    -> Result<(), InvalidIndex> {
    let label = LABELS.get(index).ok_or(InvalidIndex(index))?;
    let identity: Lock = lock.clone();
    let previous = {
        let mut registry = REGISTRY.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let previous = registry.fixed[index].replace(identity.clone());
        if let Some(known) = registry.known.iter_mut().find(|known| Arc::ptr_eq(&known.identity, &identity)) {
            known.do_wtf = false;
            known.label = format!("Lock-{label}");
        } else {
            registry.known.push(KnownLock {
                identity,
                label: format!("Lock-{label}"),
                do_wtf: false,
            });
        }
        previous
    };
    drop(previous);
    Ok(())
}
