// Copyright (C) 2021 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original DisplayAreaHelperController's two final constructor fields and same
//! escaping interface object. Future attachToRootDisplayArea is not implemented.
use crate::{
    handler_executor::HandlerExecutor, root_display_area_organizer::RootDisplayAreaOrganizer,
};
use native_application_abi::{SharedReference, SourceBinding};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, Weak};

/// Same helper/controller held only in the APP-local constructor graph.
/// It cannot be projected to a foreign handle or invoke API operations.
/// External getters must acquire the separate original Application root.
pub struct DisplayAreaHelperResident {
    _controller: Arc<DisplayAreaHelperController>,
}

/// Same original controller object retained by the actual Optional.of getter.
/// It advertises no fake SurfaceControl.Builder attach/callback operation.
pub struct DisplayAreaHelper {
    controller: Arc<DisplayAreaHelperController>,
    _source: SharedReference,
}
impl DisplayAreaHelper {
    /// Identity of the same original class which implements DisplayAreaHelper.
    pub fn identity(&self) -> usize {
        Arc::as_ptr(&self.controller) as usize
    }
}
/// Original final Executor/root organizer fields, no callback registration,
/// worker creation or root attach occurs during this constructor.
pub struct DisplayAreaHelperController {
    _executor: Arc<HandlerExecutor>,
    _organizer: Arc<RootDisplayAreaOrganizer>,
    outward: Mutex<Weak<DisplayAreaHelper>>,
    source: SourceBinding,
}
impl DisplayAreaHelperController {
    /// Only the internal WMComponent binding may retain this resident view.
    /// Its controller already carries the original inward SourceBinding.
    pub(crate) fn as_resident(self: &Arc<Self>) -> Arc<DisplayAreaHelperResident> {
        Arc::new(DisplayAreaHelperResident { _controller: self.clone() })
    }
    /// Original two constructor arguments plus existing code/source lifetime.
    pub fn new(
        executor: Arc<HandlerExecutor>,
        organizer: Arc<RootDisplayAreaOrganizer>,
        source: SourceBinding,
    ) -> Arc<Self> {
        Arc::new(Self {
            _executor: executor,
            _organizer: organizer,
            outward: Mutex::new(Weak::new()),
            source,
        })
    }
    /// Actual always-present optional projects this same object, not a dummy
    /// None or a second organizer. Only the escaping lease roots its source.
    pub fn as_display_area_helper(
        self: &Arc<Self>,
    ) -> Result<Arc<DisplayAreaHelper>, CallbackFailure> {
        let source = self.source.rooted_shared().ok_or_else(|| {
            CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "NativeBoundary: DisplayAreaHelper source was retired",
            ))
        })?;
        let mut slot = self
            .outward
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(value) = slot.upgrade() {
            return Ok(value);
        }
        let value = Arc::new(DisplayAreaHelper {
            controller: self.clone(),
            _source: source,
        });
        *slot = Arc::downgrade(&value);
        Ok(value)
    }
}
