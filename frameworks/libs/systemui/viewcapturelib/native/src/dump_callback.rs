// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original SettingsAwareViewCapture anonymous IDumpCallback subclass.
//! It captures this actual ViewCapture inwardly. The Framework's logical Stub
//! and externally published Binder, not this object, own native peer state.
use super::{missing, ViewCapture};
use native_application_abi::Reference;
use native_dump_callback_sdk::{DumpCallback, DumpCallbackOverride};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Weak};

struct Body { owner: Weak<ViewCapture> }
impl DumpCallbackOverride for Body {
    fn root(&self) -> Result<Reference, CallbackFailure> {
        self.owner.upgrade().ok_or_else(missing)?.source().rooted()
    }
    fn on_dump(&self, _: Option<&Reference>) -> Result<(), CallbackFailure> {
        // Positive onDump/PFD output/proto is outside this selected cold group.
        // It must never become an empty successful dump. If an actual dump
        // request reaches here, its canonical PFD/output group is still required.
        let _same = self.owner.upgrade().ok_or_else(missing)?;
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "NativeBoundary: original ViewCapture onDump/PFD output is not paired")))
    }
}
pub(crate) struct SettingsFields { pub(crate) callback: DumpCallback }
impl SettingsFields {
    pub(crate) unsafe fn new(owner: &Arc<ViewCapture>) -> Result<Self, CallbackFailure> {
        // The anonymous callback's outer this is an inward edge; the Binder
        // escape roots the ViewCapture through Body::root.
        let body = Arc::new(Body { owner: Arc::downgrade(owner) });
        let callback = DumpCallback::new(body,
            "com.android.app.viewcapture.SettingsAwareViewCapture$mDumpCallback$1")?;
        Ok(Self { callback })
    }
}
