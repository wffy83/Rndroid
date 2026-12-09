// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ContentCaptureManagerInternal live lookup, not a cached availability fact.
use native_handler_runtime::CallbackFailure;
use native_framework::native_local_services::LocalService;

/// The actual acquired LocalService root, held through its original invocation.
pub struct Reference(LocalService);

/// Each ActivityRecord call repeats the original nullable LocalServices lookup.
pub fn get() -> Option<Reference> {
    LocalService::get("com.android.server.contentcapture.ContentCaptureManagerInternal")
        .map(Reference)
}

impl Reference {
    /// Original non-null service branch. The diagnostic service startup is deferred;
    /// an actually registered receiver is not silently turned into the absent branch.
    pub fn notify_activity_event(&self, user_id: i32,
        component: &native_framework::native_intent::ComponentName, event_type: i32,
        task_id: i32, token: &binder::SpIBinder) -> Result<(), CallbackFailure> {
        let _ = (&self.0, user_id, component, event_type, task_id, token);
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "ContentCaptureManagerInternal registered notifyActivityEvent receiver is not paired")))
    }
}
