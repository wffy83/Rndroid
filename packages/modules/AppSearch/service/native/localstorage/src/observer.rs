// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ObserverManager constructor fields for the selected service
//! cohort. No current initialize/schema/put client registers an AppSearch
//! observer. Unpaired future registration/notification execution is explicit.
use crate::error::{Error, Result};
use native_framework::native_array_map::ArrayMap;
use native_framework::native_app_search_manager::model::Document;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};
pub(crate) struct ObserverManager {
    // No actual ObserverInfo is created by these service calls. This opaque
    // inward object field does not instantiate a placeholder ObserverInfo.
    registrations: Mutex<ArrayMap<String, Vec<Arc<dyn Send + Sync>>>>,
    has_notifications: AtomicBool,
}
impl ObserverManager {
    pub(crate) fn new() -> Self { Self { registrations: Mutex::new(ArrayMap::new()), has_notifications: AtomicBool::new(false) } }
    fn require_no_observers(&self, package: &str) -> Result<()> {
        let registered = crate::lock(&self.registrations).get(package).map_or(false, |values| !values.is_empty());
        if registered { Err(unpaired()) } else { Ok(()) }
    }
    pub(crate) fn require_no_observed_schema_change(&self, package: &str) -> Result<()> { self.require_no_observers(package) }
    pub(crate) fn require_no_observed_removal(&self, package: &str) -> Result<()> { self.require_no_observers(package) }
    pub(crate) fn on_document_change(&self, package: &str, _: &str, _: &Document) -> Result<()> { self.require_no_observers(package) }
    pub(crate) fn dispatch(&self) -> Result<()> {
        if !self.has_notifications.load(Ordering::SeqCst) { return Ok(()); }
        let fields = crate::lock(&self.registrations);
        if fields.is_empty() || !self.has_notifications.load(Ordering::SeqCst) { return Ok(()); }
        Err(unpaired())
    }
}
fn unpaired() -> Error { Error::Other(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
    "NativeDiagnostic: positive AppSearch observer registration/notification callback is not paired"))) }
