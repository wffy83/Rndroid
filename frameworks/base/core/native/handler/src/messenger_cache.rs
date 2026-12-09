// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/Messenger.java
//   Copyright (C) 2006 The Android Open Source Project

//! Handler owner's reference to its original mMessenger; never compiled into a client cache.
use super::messenger_abi::MessengerReference;
use std::sync::{Arc, Mutex, Weak};
use std::sync::atomic::AtomicI32;

type Cache = Mutex<Option<OwnedMessenger>>;
// This is the existing always-live Handler anchor, not a second object or table.
// Coallocate its original Object hash slot; private Messenger backreferences and
// promoted Message.target views already share this one allocation.
struct Anchor {
    messenger: Mutex<Weak<Cache>>,
    identity_hash: AtomicI32,
}

/// Public Handler references retain mMessenger. MessengerImpl's internal backreference keeps
/// only the anchor, avoiding a strong Binder→Handler→Binder cycle. If that backreference is
/// read back through Message.target, the same Binder owner supplies a strong reference to its
/// EXISTING Binder, restoring the full public Handler rather than allocating another Binder.
#[derive(Clone)]
pub(crate) struct HandlerMessengerCache {
    #[cfg_attr(not(any(feature = "shared_owner", native_framework_libcore)), allow(dead_code))]
    public: Option<Arc<Cache>>,
    #[cfg_attr(not(any(feature = "shared_owner", native_framework_libcore)), allow(dead_code))]
    anchor: Arc<Anchor>,
}
impl HandlerMessengerCache {
    pub(crate) fn new() -> Self {
        let public = Arc::new(Mutex::new(None));
        let anchor = Arc::new(Anchor { messenger: Mutex::new(Arc::downgrade(&public)),
            identity_hash: AtomicI32::new(0) });
        Self {
            public: Some(public),
            anchor,
        }
    }
    pub(crate) fn identity_hash_slot(&self) -> &AtomicI32 {
        &self.anchor.identity_hash
    }
    #[cfg(any(feature = "shared_owner", native_framework_libcore))]
    pub(crate) fn public(&self) -> &Arc<Cache> {
        self.public
            .as_ref()
            .expect("Messenger send target is private")
    }
    #[cfg(any(feature = "shared_owner", native_framework_libcore))]
    pub(crate) fn is_public(&self) -> bool {
        self.public.is_some()
    }
    #[cfg(any(feature = "shared_owner", native_framework_libcore))]
    pub(crate) fn private(&self) -> Self {
        Self {
            public: None,
            anchor: self.anchor.clone(),
        }
    }
    /// Caller holds the original queue monitor. existing is borrowed from this Handler's
    /// original MessengerImpl owner, never a newly allocated Binder or unrelated endpoint.
    #[cfg(any(feature = "shared_owner", native_framework_libcore))]
    pub(crate) unsafe fn promote(&self, existing: MessengerReference) -> Self {
        let mut anchor = super::lock_unpoisoned(&self.anchor.messenger);
        let public = if let Some(public) = anchor.upgrade() {
            public
        } else {
            assert!(!existing.data.is_null() && existing.release.is_some());
            existing.retain.expect("original Messenger retain")(existing.data);
            let public = Arc::new(Mutex::new(Some(OwnedMessenger(existing))));
            *anchor = Arc::downgrade(&public);
            public
        };
        Self {
            public: Some(public),
            anchor: self.anchor.clone(),
        }
    }
}

pub(crate) struct OwnedMessenger(pub MessengerReference);
// The paired MessengerImpl owner provides thread-safe retain/release for a shared Binder.
unsafe impl Send for OwnedMessenger {}
unsafe impl Sync for OwnedMessenger {}
#[cfg(any(feature = "shared_owner", native_framework_libcore))]
impl OwnedMessenger {
    pub(crate) fn acquire(&self) -> MessengerReference {
        unsafe {
            self.0.retain.expect("Messenger owner retain")(self.0.data);
        }
        self.0
    }
}
impl Drop for OwnedMessenger {
    fn drop(&mut self) {
        if !self.0.data.is_null() {
            unsafe {
                self.0.release.expect("Messenger owner release")(self.0.data);
            }
        }
    }
}
