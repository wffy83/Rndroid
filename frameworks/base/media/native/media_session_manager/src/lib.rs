// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/media/java/android/media/session/MediaSessionManager.java
// Copyright (C) 2014 The Android Open Source Project

//! Original MediaSessionManager Context/service/communication constructor fields.
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use native_media_communication_manager::MediaCommunicationManager;
use std::sync::Arc;
/// SAME cached manager; active-session operations require their actual service path and are not exposed here.
pub struct MediaSessionManager {
    _context: SharedReference,
    _service: Option<binder::SpIBinder>,
    _communication: Arc<MediaCommunicationManager>,
}
impl MediaSessionManager {
    /// Original Context -> non-lazy media_session getService -> same Context MediaCommunicationManager.
    pub fn new(
        context: Reference,
        service: impl FnOnce() -> Result<Option<binder::SpIBinder>, CallbackFailure>,
        communication: impl FnOnce() -> Result<
            Arc<MediaCommunicationManager>,
            CallbackFailure,
        >,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let service = service()?;
        let communication = communication()?;
        Ok(Arc::new(Self {
            _context: unsafe { SharedReference::from_owned(context) },
            _service: service,
            _communication: communication,
        }))
    }
}
