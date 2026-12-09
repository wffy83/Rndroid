// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
// Existing diagnostic view over the one shared Native capture backend.
#include <cerrno>
#include <cstddef>
#include <cstdint>
#include <unwindstack/NativeTrace.h>

struct NativeStackFrameView {
    uint64_t relative_pc;
    uint64_t function_offset;
    const uint8_t* map_name;
    size_t map_name_length;
    uint8_t map_name_present;
    const uint8_t* function_name;
    size_t function_name_length;
    uint8_t function_name_present;
};
// Preserve the existing consumer view, not a claim of Throwable constructor filtering.
// The newly exposed raw view has no frame skip and retains original unwind error data.
constexpr size_t kBridgeFramesToIgnore = 2;
extern "C" int32_t native_stack_capture(void** result) {
    if (result == nullptr) return -EINVAL;
    *result = native_stack_trace_capture();
    return *result == nullptr ? -ENOMEM : 0;
}
extern "C" size_t native_stack_frame_count(const void* stack) {
    if (stack == nullptr) return 0;
    const auto count = native_stack_trace_info(stack).count;
    return count > kBridgeFramesToIgnore ? count - kBridgeFramesToIgnore : 0;
}
extern "C" int32_t native_stack_frame(const void* stack, size_t index, NativeStackFrameView* out) {
    if (stack == nullptr || out == nullptr) return -EINVAL;
    if (index >= native_stack_frame_count(stack)) return -EOVERFLOW;
    NativeStackTraceFrame frame;
    if (!native_stack_trace_frame(stack, index + kBridgeFramesToIgnore, &frame)) return -EOVERFLOW;
    *out = {
        frame.relative_pc, frame.function_offset,
        reinterpret_cast<const uint8_t*>(frame.map), frame.map_length,
        static_cast<uint8_t>(frame.map != nullptr),
        reinterpret_cast<const uint8_t*>(frame.function), frame.function_length,
        static_cast<uint8_t>(frame.function_length != 0),
    };
    return 0;
}
// ABI-INTEROP: Throwable_nativeGetStackTrace
extern "C" int32_t native_stack_frame_identity(const void* stack, size_t index,
    NativeStackTraceFrameIdentity* output) {
    if (stack == nullptr || output == nullptr) return -EINVAL;
    if (index >= native_stack_frame_count(stack)) return -EOVERFLOW;
    return native_stack_trace_frame_identity(stack, index + kBridgeFramesToIgnore, output)
        ? 0 : -EOPNOTSUPP;
}
extern "C" void native_stack_destroy(void* stack) { native_stack_trace_release(stack); }
