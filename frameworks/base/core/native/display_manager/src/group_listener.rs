// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DisplayManagerInternal listener on the same DMS handler.
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

pub trait DisplayGroupListener: Send + Sync + 'static {
    fn on_display_group_added(&self, id: i32) -> Result<(), CallbackFailure>;
    fn on_display_group_changed(&self, id: i32) -> Result<(), CallbackFailure>;
    fn on_display_group_removed(&self, id: i32) -> Result<(), CallbackFailure>;
}

/// Retains the original listener identity through a registration or delivery snapshot.
#[derive(Clone)]
pub struct DisplayGroupListenerHandle(Arc<dyn DisplayGroupListener>);

impl DisplayGroupListenerHandle {
    pub fn new(listener: Arc<dyn DisplayGroupListener>) -> Self { Self(listener) }
    pub fn same_listener(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0, &other.0) }
    pub fn on_display_group_added(&self, id: i32) -> Result<(), CallbackFailure> {
        self.0.on_display_group_added(id)
    }
    pub fn on_display_group_changed(&self, id: i32) -> Result<(), CallbackFailure> {
        self.0.on_display_group_changed(id)
    }
    pub fn on_display_group_removed(&self, id: i32) -> Result<(), CallbackFailure> {
        self.0.on_display_group_removed(id)
    }
}
