// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/inputmethod/InputMethodManager.java
// Copyright (C) 2007-2008 The Android Open Source Project

//! Original asynchronous InputMethodManager$H, on its selected mMainLooper.
//! Only the inward member binding is weak; every escaping Message holds its
//! same complete IMM through the canonical Runtime Handler source lease.
use crate::native_input_method_manager::InputMethodManager;
use crate::native_input_method_manager::input_dispatch::{FLUSH_INPUT_EVENT, SEND_INPUT_EVENT, TIMEOUT_INPUT_EVENT};
use std::sync::Weak;

pub(super) struct Dispatcher { pub(super) owner: Weak<InputMethodManager> }
impl crate::native_handler_runtime_owner::RustMessageDispatcher for Dispatcher {
    fn class_name(&self) -> &'static str { "android.view.inputmethod.InputMethodManager$H" }
    unsafe fn handle_message(&self, raw: *const std::ffi::c_void)
        -> Result<(), crate::native_handler_runtime_owner::CallbackFailure> {
        let owner = self.owner.upgrade().expect("queued IMM H source retains the same allocation");
        let message = native_message_client::Message::from_borrowed(raw);
        let scalars = message.scalars();
        let result = match scalars.what {
            2 => {
                let object = crate::native_message::rust_object(raw);
                let result = match &object {
                    Some(object) => object.as_any().downcast_ref::<crate::native_input_bind_result::InputBindResult>()
                        .ok_or_else(|| native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                            std::io::ErrorKind::Unsupported, "IMM H2 actual Message.obj is not an InputBindResult")))
                        .and_then(|result| owner.handle_bind_method(Some(result))),
                    None => owner.handle_bind_method(None),
                };
                // The original result allocation survives a returned original
                // failure as well as normal dispatch and canonical queue recycle.
                result
            },
            3 => owner.handle_unbind_method(scalars.arg1, scalars.arg2),
            4 => owner.handle_set_active(scalars.arg1 != 0, scalars.arg2 != 0),
            SEND_INPUT_EVENT => owner.handle_send_input_event(&message),
            TIMEOUT_INPUT_EVENT => owner.finished_input_event(scalars.arg1, false, true),
            FLUSH_INPUT_EVENT => owner.finished_input_event(scalars.arg1, false, false),
            10 => owner.handle_report_fullscreen_mode(scalars.arg1 != 0),
            13 => owner.handle_set_interactive(scalars.arg1 != 0, scalars.arg2 != 0),
            _ => Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported, "IMM selected H message body is not yet paired"))),
        };
        result.map_err(|failure| crate::native_handler_runtime_owner::CallbackFailure::from_owned_runtime_handle(
            failure.into_owned_handle()))
    }
}
