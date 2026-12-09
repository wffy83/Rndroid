/*
 * Copyright (C) 2026 The Android Open Source Project
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *      http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */
#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// Takes exactly one mature android::InputChannel* released from a unique_ptr, including on
// failure. Returns the one Framework wrapper; its channel is held as a C++ shared_ptr.
// The optional original NativeInputManager dispose callback borrows this wrapper's
// same shared_ptr only through its invocation. data has the original process lifetime.
typedef void (*NativeInputChannelDisposeCallback)(void* data, const void* borrowed_shared);
void* native_framework_input_channel_adopt(void* owned_channel,
                                           NativeInputChannelDisposeCallback dispose,
                                           void* dispose_data);
void native_framework_input_channel_release(void* wrapper);
void native_framework_input_channel_dispose(void* wrapper);

// The result owns exactly one wrapper or one malloc-allocated, NUL-terminated
// original NewStringUTF error message. The receiver frees that message with free().
typedef struct NativeInputChannelDupResult {
    void* owned_wrapper;
    char* error_message;
} NativeInputChannelDupResult;
// ABI-HOME-INPUT: android.view.InputChannel#nativeDup(long)
NativeInputChannelDupResult native_framework_input_channel_dup(void* wrapper);
typedef struct NativeInputChannelPairResult {
    void* owned_server;
    void* owned_client;
    char* error_message;
} NativeInputChannelPairResult;
// ABI-INTEROP: android_view_InputChannel_nativeOpenInputChannelPair
// The two wrappers are owned independently. An original libinput failure returns
// only one malloc-allocated NewStringUTF message, released by the Rust receiver.
NativeInputChannelPairResult native_framework_input_channel_open_pair(const char* name);
// ABI-INTEROP: android_view_InputChannel_nativeGetToken
void* native_framework_input_channel_get_token(void* wrapper);

// Retains the same channel object, not a duplicated fd/token. A null result means disposed.
// The receiver can copy the borrowed std::shared_ptr<android::InputChannel> pointed to by
// borrowed_shared during the visitor. The view is valid only until the visitor returns.
typedef void (*NativeInputChannelSharedVisitor)(void* context, const void* borrowed_shared);
void* native_framework_input_channel_retain(void* wrapper);
bool native_framework_input_channel_visit_retained(void* retained, void* context,
                                                   NativeInputChannelSharedVisitor visitor);
void native_framework_input_channel_release_retained(void* retained);

// InputChannel.writeToParcel/readFromParcel's initialized marker followed by the mature
// libinput token/name/fd payload. The parcel is an existing borrowed AParcel.
void native_framework_input_channel_write_parcel(void* wrapper, void* borrowed_parcel,
                                                 bool return_value);
void* native_framework_input_channel_read_parcel(void* borrowed_parcel);

#ifdef __cplusplus
}
#endif
