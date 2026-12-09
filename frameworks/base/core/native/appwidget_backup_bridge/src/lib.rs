// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/server/AppWidgetBackupBridge.java
// Copyright (C) 2014 The Android Open Source Project

//! Original Framework AppWidgetBackupBridge and WidgetBackupProvider reference.
//! No Widget state/authority lives here. The sole static holds the actual
//! registered service instance, not the old diagnostic backup-only authority.
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};
/// Original process-local provider contract; registration invokes no callback.
pub trait WidgetBackupProvider: Send + Sync {
    /// Original nullable participants result.
    fn widget_participants(&self, user: i32) -> Result<Option<Vec<Option<Vec<u16>>>>, CallbackFailure>;
    /// Original nullable serialized widget state.
    fn widget_state(&self, package: Option<&[u16]>, user: i32) -> Result<Option<Vec<u8>>, CallbackFailure>;
    /// Original begin-restore callback.
    fn system_restore_starting(&self, user: i32) -> Result<(), CallbackFailure>;
    /// Original restored-state callback, with nullable values unchanged.
    fn restore_widget_state(&self, package: Option<&[u16]>, state: Option<&[u8]>, user: i32) -> Result<(), CallbackFailure>;
    /// Original finish-restore callback.
    fn system_restore_finished(&self, user: i32) -> Result<(), CallbackFailure>;
}
static APP_WIDGET_SERVICE: Mutex<Option<Arc<dyn WidgetBackupProvider>>> = Mutex::new(None);
/// Original register's plain replacement. Release the previous allocation
/// outside the short Rust borrow, with no replay/unregister or readiness bit.
pub fn register(service: Arc<dyn WidgetBackupProvider>) {
    let old = std::mem::replace(&mut *APP_WIDGET_SERVICE.lock().unwrap_or_else(|error| error.into_inner()), Some(service));
    drop(old);
}
fn service() -> Option<Arc<dyn WidgetBackupProvider>> {
    APP_WIDGET_SERVICE.lock().unwrap_or_else(|error| error.into_inner()).clone()
}
/// Original null bridge returns null; a present owner is always actually called.
pub fn get_widget_participants(user: i32) -> Result<Option<Vec<Option<Vec<u16>>>>, CallbackFailure> {
    match service() { Some(service) => service.widget_participants(user), None => Ok(None) }
}
/// Original nullable-state forwarding without an authority/cache in Framework.
pub fn get_widget_state(package: Option<&[u16]>, user: i32) -> Result<Option<Vec<u8>>, CallbackFailure> {
    match service() { Some(service) => service.widget_state(package, user), None => Ok(None) }
}
/// Original missing-registration no-op, not success from a present missing owner.
pub fn system_restore_starting(user: i32) -> Result<(), CallbackFailure> {
    match service() { Some(service) => service.system_restore_starting(user), None => Ok(()) }
}
/// Original same provider and nullable arguments; no detached restore authority.
pub fn restore_widget_state(package: Option<&[u16]>, state: Option<&[u8]>, user: i32) -> Result<(), CallbackFailure> {
    match service() { Some(service) => service.restore_widget_state(package, state, user), None => Ok(()) }
}
/// Original no-op only while the actual static is null.
pub fn system_restore_finished(user: i32) -> Result<(), CallbackFailure> {
    match service() { Some(service) => service.system_restore_finished(user), None => Ok(()) }
}
