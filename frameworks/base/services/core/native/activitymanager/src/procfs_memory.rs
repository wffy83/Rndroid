// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ProcfsMemoryUtil's original six-field status projection used by the ANR header.
//! Process.readProcLines remains with its original shared Process owner.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_handler_runtime::CallbackFailure;

pub(crate) fn build_memory_headers(pid: i32) -> Result<Option<String>, CallbackFailure> {
    if pid <= 0 {
        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM,
            "ActivityManager", &format!("Memory header requested with invalid pid: {pid}"));
        return Ok(None);
    }
    let fields = ["Uid:", "VmHWM:", "VmRSS:", "RssAnon:", "RssShmem:", "VmSwap:"]
        .map(|field| field.to_utf16_vec());
    let fields = fields.iter().map(|field| Some(field.as_slice())).collect::<Vec<_>>();
    let mut values = [-1_i64, 0, 0, -1, -1, -1];
    let path = format!("/proc/{pid}/status").to_utf16_vec();
    native_framework::native_process_name::read_proc_lines(Some(&path), Some(&fields), Some(&mut values))?;
    // Process's mature callee clears all fields after a successful open. Preserve that
    // original behavior for absent lines/read failure instead of inventing stricter parsing.
    if [0, 3, 4, 5].into_iter().any(|index| values[index] == -1) {
        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM,
            "ActivityManager", &format!("Failed to get memory snapshot for pid:{pid}"));
        return Ok(None);
    }
    Ok(Some(format!("RssHwmKb: {}\nRssKb: {}\nRssAnonKb: {}\nRssShmemKb: {}\nVmSwapKb: {}\n",
        values[1] as i32, values[2] as i32, values[3] as i32, values[4] as i32, values[5] as i32)))
}
