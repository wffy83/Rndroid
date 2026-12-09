/* Copyright (C) 2026 The Android Open Source Project
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy at http://www.apache.org/licenses/LICENSE-2.0
 * Unless required by applicable law or agreed to in writing, software distributed under the
 * License is distributed on an "AS IS" BASIS, WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND.
 * See the License for the specific language governing permissions and limitations.
 */
#pragma once
#include <stddef.h>
#include <stdint.h>

// Shared current-thread frame facts for the original diagnostic callers. Names from
// pinned read-only files are materialized once at the first frame/text read.
// No Java frame names, VM stack walk, remote-thread signal or process-wide trace registry.
struct NativeStackTraceInfo {
    size_t count;
    uint32_t error;
    uint64_t error_address;
};
struct NativeStackTraceFrame {
    uint64_t pc;
    uint64_t relative_pc;
    uint64_t sp;
    uint64_t function_offset;
    const char* function;
    size_t function_length;
    const char* map;
    size_t map_length;
};
// Immutable raw facts only. file_identity is device/inode/size/ctime-seconds/
// ctime-nanoseconds of the original verified read-only file. When no such file
// exists, file_identity is zero and snapshot_* borrows the values already saved
// at capture for mutable/anonymous code. Reading either form never materializes
// deferred symbols, keeps code loaded or provides a Java stack frame.
struct NativeStackTraceFrameIdentity {
    uint64_t relative_pc;
    uint64_t elf_start_offset;
    uint64_t file_identity[5];
    const char* map;
    size_t map_length;
    uint64_t snapshot_function_offset;
    const char* snapshot_function;
    size_t snapshot_function_length;
};
// Returns one owned trace; null means allocation failure. A non-null trace can contain a
// partial capture: info preserves the original unwinder error rather than claiming success.
extern "C" void* native_stack_trace_capture() noexcept;
extern "C" NativeStackTraceInfo native_stack_trace_info(const void* trace) noexcept;
// Owns a separate defensive array range over immutable original Native frames.
// The caller supplies a valid range; null indicates allocation failure.
extern "C" void* native_stack_trace_copy_range(const void* trace, size_t begin, size_t length) noexcept;
// False for an out-of-range index; output remains untouched. Strings borrow the retained trace.
extern "C" bool native_stack_trace_frame(const void* trace, size_t index,
    NativeStackTraceFrame* output) noexcept;
// False leaves output untouched: out of range. All values borrow the trace.
extern "C" bool native_stack_trace_frame_identity(const void* trace, size_t index,
    NativeStackTraceFrameIdentity* output) noexcept;
extern "C" void native_stack_trace_release(void* trace) noexcept;
// Original formatter using captured ISA/map/ELF facts and original pinned file bytes.
// Callback borrows bytes synchronously;
// no formatter lock spans output or callback reentry.
extern "C" bool native_stack_trace_format_frame(const void* trace, size_t index, void* context,
    void (*emit)(void*, const char*, size_t)) noexcept;

// Value-only diagnostic transport. Deferred frames refer to verified original
// read-only file leases; other frames already contain their capture-time names.
// Views borrow lease until snapshot_release. No process-memory pointers cross IPC.
struct NativeTraceSnapshotFrame {
    uint64_t relative_pc;
    uint64_t function_offset;
    const char* map;
    size_t map_length;
    const char* function;
    size_t function_length;
    int32_t file_index; // -1 for an already saved value.
};
struct NativeTraceSnapshotFile {
    int32_t fd; // Borrowed; the transport duplicates it before releasing lease.
    uint64_t elf_start_offset;
    uint64_t identity[5];
};
struct NativeTraceSnapshot {
    uint32_t arch;
    const NativeTraceSnapshotFrame* frames;
    size_t frame_count;
    const NativeTraceSnapshotFile* files;
    size_t file_count;
    void* lease;
};
extern "C" uint32_t native_stack_trace_current_arch() noexcept;
extern "C" int32_t native_stack_trace_export_snapshot(const void* trace, size_t skip,
    NativeTraceSnapshot* output) noexcept;
// Resolve only a consumed report, using the supplied original FDs, never paths
// or the receiving process's mappings. Invalid transport is an error, not a new capture.
extern "C" int32_t native_stack_trace_resolve_snapshot(const NativeTraceSnapshot* input,
    NativeTraceSnapshot* output) noexcept;
extern "C" void native_stack_trace_snapshot_release(void* lease) noexcept;
