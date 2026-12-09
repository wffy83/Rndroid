// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 TARE owner. Constructor/start/configuration and Alarm/Job consumers are
//! being connected; this module does not publish a placeholder EconomyManager service.
#![allow(missing_docs, dead_code)] // Constructor fields retained for unfinished phase/request paths.
// Each expansion owns its original class's DEBUG field. This is not a shared flag map:
// later log.tag changes must not change a class's already initialized final boolean.
macro_rules! debug_flag {
    ($name:ident, $tag:literal, $parent:expr) => {
        pub(crate) fn $name() -> bool {
            static INIT: std::sync::Once = std::sync::Once::new();
            static VALUE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            INIT.call_once(|| VALUE.store($parent || crate::native_tare_service::loggable($tag), std::sync::atomic::Ordering::SeqCst));
            VALUE.load(std::sync::atomic::Ordering::SeqCst)
        }
    };
}
fn loggable(tag: &'static [u8]) -> bool {
    extern "C" { fn __android_log_is_loggable(priority: i32, tag: *const std::ffi::c_char, default: i32) -> i32; }
    // Same native Log.isLoggable implementation; these original class tags are NUL-terminated ASCII.
    unsafe { __android_log_is_loggable(3, tag.as_ptr().cast(), 4) != 0 }
}
pub mod handler_thread;
mod analyst;
mod agent;
mod config_observer;
pub use config_observer::PhaseSources as TarePhaseSources;
mod scribe;
mod economic_policy;
mod utils;
mod service;
mod affordability;
pub(crate) use affordability::{ActionBill, AffordabilityChangeCallback, AffordabilityChangeListener,
    AnticipatedAction};
pub(crate) use service::{EconomyManagerInternal, TareStateChangeCallback, TareStateChangeListener};
pub use service::InternalResourceService;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
