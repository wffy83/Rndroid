// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Framework CPU proc/BPF/speed readers, linked once into framework.jar's artifact.
pub mod proc_string;
pub mod uid_bpf;
pub mod uid_time;
pub mod speed;
pub mod thread;
pub mod thread_diff;
pub mod settings_uid_predicate;
pub mod single_uid;
pub mod single_process;
pub mod selected_process;
pub mod storaged_uid_io;
mod gate;
use native_handler_runtime::CallbackFailure;
fn record(tag: &str, warning: bool, message: &str) -> Result<(), CallbackFailure> {
    let tag: Vec<u16> = tag.encode_utf16().collect();
    let message: Vec<u16> = message.encode_utf16().collect();
    crate::native_log_output::record_nullable(crate::native_log_output::SYSTEM, if warning { 5 } else { 6 },
        Some(&tag), Some(&message)).map(|_| ())
}
