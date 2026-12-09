// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/StrictMode.java
//   Copyright (C) 2010 The Android Open Source Project

//! Value/FD transport for StrictMode's existing AMS report. No path-based reopening,
//! receiving-process unwinding, decoder cache, Binder callback or extra thread.
use super::{NativeFrameView, NativeStrictModeError, NativeStrictModeStackTrace, StackFrames};
use native_strictmode_callback_aidl::aidl::android::app::nativestrictmode::{
    NativeReportFile::NativeReportFile, NativeReportFrame::NativeReportFrame,
    NativeReportStack::NativeReportStack, NativeViolationReport::NativeViolationReport,
};
use std::ffi::c_void;
use std::os::fd::{AsRawFd, BorrowedFd};

#[repr(C)]
struct Frame {
    relative_pc: u64, function_offset: u64,
    map: *const u8, map_length: usize,
    function: *const u8, function_length: usize,
    file_index: i32,
}
#[repr(C)]
struct File { fd: i32, elf_start_offset: u64, identity: [u64; 5] }
#[repr(C)]
struct Snapshot {
    arch: u32, frames: *const Frame, frame_count: usize,
    files: *const File, file_count: usize, lease: *mut c_void,
}
impl Default for Snapshot {
    fn default() -> Self {
        Self { arch: 0, frames: std::ptr::null(), frame_count: 0,
            files: std::ptr::null(), file_count: 0, lease: std::ptr::null_mut() }
    }
}
extern "C" {
    fn native_stack_trace_current_arch() -> u32;
    fn native_stack_trace_export_snapshot(trace: *const c_void, skip: usize, output: *mut Snapshot) -> i32;
    fn native_stack_trace_resolve_snapshot(input: *const Snapshot, output: *mut Snapshot) -> i32;
    fn native_stack_trace_snapshot_release(lease: *mut c_void);
}
impl Drop for Snapshot {
    fn drop(&mut self) {
        if !self.lease.is_null() { unsafe { native_stack_trace_snapshot_release(self.lease) }; }
    }
}
impl Snapshot {
    fn frames(&self) -> &[Frame] {
        if self.frame_count == 0 { &[] } else { unsafe { std::slice::from_raw_parts(self.frames, self.frame_count) } }
    }
    fn files(&self) -> &[File] {
        if self.file_count == 0 { &[] } else { unsafe { std::slice::from_raw_parts(self.files, self.file_count) } }
    }
}
fn diagnostic(status: i32) -> NativeStrictModeError { NativeStrictModeError::DiagnosticCapture(status) }
fn bytes(data: *const u8, length: usize) -> Option<Vec<u8>> {
    if data.is_null() { None } else { Some(unsafe { std::slice::from_raw_parts(data, length) }.to_vec()) }
}

impl NativeStrictModeStackTrace {
    pub(super) fn report_stack(&self) -> Result<NativeReportStack, NativeStrictModeError> {
        match self.frames.as_ref() {
            StackFrames::Owned { frames, .. } => Ok(NativeReportStack {
                arch: unsafe { native_stack_trace_current_arch() } as i32,
                frames: frames.iter().map(|frame| NativeReportFrame {
                    relativePc: frame.relative_pc as i64, functionOffset: frame.function_offset as i64,
                    mapName: frame.map_name.clone(), functionName: frame.function_name.clone(),
                    fileIndex: -1,
                }).collect(), files: Vec::new(),
            }),
            StackFrames::Captured { capture, .. } => {
                let mut snapshot = Snapshot::default();
                // NativeCapture's existing projection omits these same two bridge frames.
                // A partial capture with fewer frames projects an empty range, as before.
                extern "C" {
                    fn native_stack_trace_info(trace: *const c_void) -> TraceInfo;
                }
                let count = unsafe { native_stack_trace_info(capture.0) }.count;
                let status = unsafe { native_stack_trace_export_snapshot(capture.0, count.min(2), &mut snapshot) };
                if status != 0 { return Err(diagnostic(status)); }
                let mut files = Vec::with_capacity(snapshot.file_count);
                for file in snapshot.files() {
                    // Snapshot pins the original FD until this independent transport owns its dup.
                    let owned = unsafe { BorrowedFd::borrow_raw(file.fd) }.try_clone_to_owned()
                        .map_err(|error| diagnostic(-error.raw_os_error().unwrap_or(libc::EIO)))?;
                    files.push(NativeReportFile {
                        descriptor: Some(binder::ParcelFileDescriptor::new(owned.into())),
                        elfStartOffset: file.elf_start_offset as i64,
                        identity: file.identity.iter().map(|value| *value as i64).collect(),
                    });
                }
                Ok(NativeReportStack {
                    arch: snapshot.arch as i32,
                    frames: snapshot.frames().iter().map(|frame| NativeReportFrame {
                        relativePc: frame.relative_pc as i64, functionOffset: frame.function_offset as i64,
                        mapName: bytes(frame.map, frame.map_length),
                        functionName: bytes(frame.function, frame.function_length), fileIndex: frame.file_index,
                    }).collect(), files,
                })
            }
        }
    }
}

#[repr(C)]
struct TraceInfo { count: usize, error: u32, error_address: u64 }

/// AMS calls this only after original duplicate/tag filtering and header generation.
/// The shared NativeTrace decoder validates the original immutable FDs and retires
/// each ELF/decompression working set immediately. The report owns all input leases.
pub fn render_activity_manager_report(info: &NativeViolationReport) -> Result<Vec<u16>, NativeStrictModeError> {
    let mut text = Vec::new();
    for part in &info.parts {
        let stack = &part.stack;
        let mut files = Vec::with_capacity(stack.files.len());
        for file in &stack.files {
            let identity: [i64; 5] = file.identity.as_slice().try_into().map_err(|_| diagnostic(-libc::EINVAL))?;
            let descriptor = file.descriptor.as_ref().ok_or_else(|| diagnostic(-libc::EBADF))?;
            files.push(File { fd: descriptor.as_raw_fd(), elf_start_offset: file.elfStartOffset as u64,
                identity: identity.map(|value| value as u64) });
        }
        let frames: Vec<_> = stack.frames.iter().map(|frame| Frame {
            relative_pc: frame.relativePc as u64, function_offset: frame.functionOffset as u64,
            map: frame.mapName.as_ref().map_or(std::ptr::null(), |value| value.as_ptr()),
            map_length: frame.mapName.as_ref().map_or(0, Vec::len),
            function: frame.functionName.as_ref().map_or(std::ptr::null(), |value| value.as_ptr()),
            function_length: frame.functionName.as_ref().map_or(0, Vec::len), file_index: frame.fileIndex,
        }).collect();
        let input = Snapshot { arch: stack.arch as u32, frames: frames.as_ptr(), frame_count: frames.len(),
            files: files.as_ptr(), file_count: files.len(), lease: std::ptr::null_mut() };
        let mut output = Snapshot::default();
        let status = unsafe { native_stack_trace_resolve_snapshot(&input, &mut output) };
        if status != 0 { return Err(diagnostic(status)); }
        text.extend_from_slice(&part.prefix);
        let mut frames = String::new();
        for (index, frame) in output.frames().iter().enumerate() {
            let view = NativeFrameView { relative_pc: frame.relative_pc, function_offset: frame.function_offset,
                map_name: frame.map, map_name_length: frame.map_length, map_name_present: (!frame.map.is_null()) as u8,
                function_name: frame.function, function_name_length: frame.function_length,
                function_name_present: (!frame.function.is_null()) as u8 };
            super::penalty_log::append_frame(&mut frames, index, &view, output.arch);
        }
        text.extend(frames.encode_utf16());
    }
    Ok(text)
}
