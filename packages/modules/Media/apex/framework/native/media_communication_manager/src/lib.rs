// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original API34 MediaCommunicationManager constructor, kept in its original Media module.
use native_application_abi::{Reference, SharedReference};
use std::sync::{Arc, Mutex};
/// Original Context-cached object. Service lookup is lazy and is not performed by this constructor.
pub struct MediaCommunicationManager {
    _context: SharedReference,
    // Original nullable, unqueried mService. The constructor does not evaluate
    // getService/asInterface, so this opaque inward slot requires no Binder
    // engine or second Binder Rust metadata cohort merely for its Java type.
    _service: Mutex<Option<SharedReference>>,
    _callback: Mutex<Option<SharedReference>>,
    _records: Mutex<Vec<SharedReference>>,
}
impl MediaCommunicationManager {
    /// Current reference product is API34, satisfying original SdkLevel.isAtLeastS constructor guard.
    pub fn new(context: Reference) -> Arc<Self> {
        Arc::new(Self {
            _context: unsafe { SharedReference::from_owned(context) },
            _service: Mutex::new(None),
            _callback: Mutex::new(None),
            _records: Mutex::new(Vec::new()),
        })
    }
}
