/*
 * Copyright 2018 The Android Open Source Project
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

#include <android/surface_control.h>
#include <surface_control_private.h>
#include <ui/Fence.h>

#include <variant>

struct ASurfaceControlStats {
    std::variant<int64_t, android::sp<android::Fence>> acquireTimeOrFence;
    android::sp<android::Fence> previousReleaseFence;
    uint64_t frameNumber;
};

namespace android::nativedisplay {

// Existing NDK operations shared by libandroid and the C++ renderer.
decltype(::ASurfaceControl_create) ASurfaceControl_create;
decltype(::ASurfaceControl_acquire) ASurfaceControl_acquire;
decltype(::ASurfaceControl_release) ASurfaceControl_release;
decltype(::ASurfaceControl_registerSurfaceStatsListener) ASurfaceControl_registerSurfaceStatsListener;
decltype(::ASurfaceControl_unregisterSurfaceStatsListener) ASurfaceControl_unregisterSurfaceStatsListener;
decltype(::ASurfaceControlStats_getAcquireTime) ASurfaceControlStats_getAcquireTime;
decltype(::ASurfaceControlStats_getFrameNumber) ASurfaceControlStats_getFrameNumber;
decltype(::ASurfaceTransaction_create) ASurfaceTransaction_create;
decltype(::ASurfaceTransaction_delete) ASurfaceTransaction_delete;
decltype(::ASurfaceTransaction_apply) ASurfaceTransaction_apply;
decltype(::ASurfaceTransaction_reparent) ASurfaceTransaction_reparent;
decltype(::ASurfaceTransaction_setVisibility) ASurfaceTransaction_setVisibility;
decltype(::ASurfaceTransaction_setZOrder) ASurfaceTransaction_setZOrder;

} // namespace android::nativedisplay
