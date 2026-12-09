// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original CP2 startup StrictMode calls. Policy/TLS/Binder/CloseGuard state
//! remains in the shared Framework owner, including the builder's target gate.
use native_handler_runtime::CallbackFailure;

pub(crate) fn install_detect_all_thread_policy() -> Result<(), CallbackFailure> {
    let policy = native_strict_mode_client::ThreadPolicy::detect_all_penalty_log()?;
    native_strict_mode_client::set_thread_policy(&policy)
}
pub(crate) fn install_cursor_leak_vm_policy() -> Result<(), CallbackFailure> {
    let policy = native_strict_mode_client::VmPolicy::leaked_sqlite_closable_penalty_log()?;
    native_strict_mode_client::set_vm_policy(&policy)
}
