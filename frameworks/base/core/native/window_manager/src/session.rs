// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! WindowManagerGlobal's original static Session methods. This internal crate
//! depends on the full IMM, while ViewConfiguration's service-query crate does
//! not. The same original class monitor/service and single Session field remain
//! shared in Framework; neither source nor owner state is compiled twice.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use crate::native_window_session_client::{WindowSession, WindowSessionCallback};
use std::sync::Mutex;

static SESSION: Mutex<Option<WindowSession>> = Mutex::new(None);

/// Original default IMM side effect, service lookup, callback allocation and
/// openSession sequence under WMG's same reentrant class monitor.
pub fn get_window_session() -> Result<Option<WindowSession>, CallbackFailure> {
    crate::native_window_manager_global::with_class_monitor(|| {
        let current = SESSION.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if current.is_some() { return Ok(current); }
        let result = (|| {
            crate::native_input_method_manager::InputMethodManager
                ::ensure_default_instance_for_default_display_if_necessary()?;
            let service = crate::native_window_manager_global::service_for_session()?;
            // Java evaluates the new callback argument before the null receiver check.
            let callback = WindowSessionCallback::new_global_scale_callback();
            let service = service.ok_or_else(|| native_throwable_sdk::null_pointer_message(Some(&
                "Attempt to invoke interface method 'android.view.IWindowSession android.view.IWindowManager.openSession(android.view.IWindowSessionCallback)' on a null object reference"
                    .to_utf16_vec())))?;
            service.open_session(Some(callback))
                .map_err(native_binder_failure_sdk::status_to_callback_failure)
        })();
        let session = result.map_err(native_binder_death::remote_exception
            ::rethrow_callback_failure_from_system_server)?;
        let previous = std::mem::replace(&mut *SESSION.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), session);
        drop(previous);
        Ok(SESSION.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone())
    })
}

/// Original noninitializing peek used by removal; no service/IMM lookup.
pub fn peek_window_session() -> Option<WindowSession> {
    crate::native_window_manager_global::with_class_monitor(|| SESSION.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).clone())
}
