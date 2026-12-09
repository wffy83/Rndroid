/*
 * Copyright (C) 2021 The Android Open Source Project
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

#include <android/performance_hint.h>
#include <private/performance_hint_private.h>

namespace android::performance_hint {

// Both the NDK facade and HWUI use the same HintManager and sessions.
decltype(::APerformanceHint_getManager) APerformanceHint_getManager;
decltype(::APerformanceHint_createSession) APerformanceHint_createSession;
decltype(::APerformanceHint_getPreferredUpdateRateNanos) APerformanceHint_getPreferredUpdateRateNanos;
decltype(::APerformanceHint_updateTargetWorkDuration) APerformanceHint_updateTargetWorkDuration;
decltype(::APerformanceHint_reportActualWorkDuration) APerformanceHint_reportActualWorkDuration;
decltype(::APerformanceHint_closeSession) APerformanceHint_closeSession;
decltype(::APerformanceHint_sendHint) APerformanceHint_sendHint;
decltype(::APerformanceHint_setThreads) APerformanceHint_setThreads;
decltype(::APerformanceHint_getThreadIds) APerformanceHint_getThreadIds;
decltype(::APerformanceHint_setIHintManagerForTesting) APerformanceHint_setIHintManagerForTesting;

} // namespace android::performance_hint
