// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure constructor projection of the existing Framework UiEventLoggerImpl.
#![deny(missing_docs)]
use native_application_abi::{Reference, SharedReference};
extern "C" {
    fn native_ui_event_logger_sdk_new(output: *mut Reference);
    fn native_ui_event_logger_sdk_log_id(logger: *const Reference, event_id: i32);
}
/// The same stateless Framework object; clones retain its original allocation.
#[derive(Clone)]
pub struct UiEventLogger(SharedReference);
impl UiEventLogger {
    /// Original UiEventLoggerImpl implicit public constructor, with no logging side effect.
    pub fn new() -> Self {
        let mut output = std::mem::MaybeUninit::uninit();
        unsafe { native_ui_event_logger_sdk_new(output.as_mut_ptr()); Self(SharedReference::from_owned(output.assume_init())) }
    }
    /// Same object loan, not another logger or a copied Framework owner.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
    /// Original UiEventEnum.getId value, delegated to the same Framework logger's log(event).
    pub fn log_id(&self, event_id: i32) {
        unsafe { native_ui_event_logger_sdk_log_id(self.0.as_reference(), event_id); }
    }
}
impl Default for UiEventLogger {
    fn default() -> Self { Self::new() }
}
