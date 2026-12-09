// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original release/studio Preconditions; no new worker/main dispatch policy.
use native_handler_runtime::{CallbackFailure,Looper};
pub fn assert_ui_thread()->Result<(),CallbackFailure>{
    if crate::config::feature_flags::IS_STUDIO_BUILD&&!Looper::is_current_main_thread(){
        return Err(native_throwable_sdk::illegal_state_message(None));}Ok(())
}
