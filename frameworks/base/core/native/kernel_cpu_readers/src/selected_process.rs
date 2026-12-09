// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Complete com.android.internal.os.SelectedProcessCpuThreadReader.java.
use super::single_process::{KernelSingleProcessCpuThreadReader, ProcessCpuUsage};
use native_handler_runtime::CallbackFailure;
/// cmdline / member / the original one-element command array's nullable UTF-16 value / reader end.
/// reader / member / current selected PID's CPU source and tracking state / PID change or owner end.
/// No background scan: Process's existing AndroidRuntime owner performs each caller-thread query.
pub struct SelectedProcessCpuThreadReader {
    cmdline: Option<Vec<u16>>,
    pid: i32,
    reader: Option<KernelSingleProcessCpuThreadReader>,
}
impl SelectedProcessCpuThreadReader {
    /// Keep the original single nullable command until the synchronous Process query.
    pub fn new(cmdline: Option<&[u16]>) -> Self {
        Self {
            cmdline: cmdline.map(<[u16]>::to_vec),
            pid: 0,
            reader: None,
        }
    }
    /// Track a newly selected PID first; return cumulative CPU usage only on later queries.
    pub fn read_absolute(&mut self) -> Result<Option<ProcessCpuUsage>, CallbackFailure> {
        let Some(pids) =
            crate::native_process_name::get_pids_for_commands(Some(&[self.cmdline.as_deref()]))?
        else {
            return Ok(None);
        };
        if pids.len() != 1 {
            return Ok(None);
        }
        let pid = pids[0];
        if self.pid == pid {
            return self
                .reader
                .as_ref()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .get_process_cpu_usage();
        }
        self.pid = pid;
        self.reader = Some(KernelSingleProcessCpuThreadReader::create(pid));
        self.reader
            .as_ref()
            .unwrap()
            .start_tracking_thread_cpu_times()?;
        Ok(None)
    }
}
