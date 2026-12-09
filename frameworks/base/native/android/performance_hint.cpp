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
// Modified for the Native Android port.

#include <powermanager/PerformanceHint.h>

APerformanceHintManager* APerformanceHint_getManager() {
    return android::performance_hint::APerformanceHint_getManager();
}

APerformanceHintSession* APerformanceHint_createSession(APerformanceHintManager* manager,
                                                        const int32_t* threadIds, size_t size,
                                                        int64_t initialTargetWorkDurationNanos) {
    return android::performance_hint::APerformanceHint_createSession(manager, threadIds, size, initialTargetWorkDurationNanos);
}

int64_t APerformanceHint_getPreferredUpdateRateNanos(APerformanceHintManager* manager) {
    return android::performance_hint::APerformanceHint_getPreferredUpdateRateNanos(manager);
}

int APerformanceHint_updateTargetWorkDuration(APerformanceHintSession* session,
                                              int64_t targetDurationNanos) {
    return android::performance_hint::APerformanceHint_updateTargetWorkDuration(session, targetDurationNanos);
}

int APerformanceHint_reportActualWorkDuration(APerformanceHintSession* session,
                                              int64_t actualDurationNanos) {
    return android::performance_hint::APerformanceHint_reportActualWorkDuration(session, actualDurationNanos);
}

void APerformanceHint_closeSession(APerformanceHintSession* session) {
    android::performance_hint::APerformanceHint_closeSession(session);
}

int APerformanceHint_sendHint(void* session, SessionHint hint) {
    return android::performance_hint::APerformanceHint_sendHint(session, hint);
}

int APerformanceHint_setThreads(APerformanceHintSession* session, const pid_t* threadIds,
                                size_t size) {
    return android::performance_hint::APerformanceHint_setThreads(session, threadIds, size);
}

int APerformanceHint_getThreadIds(void* aPerformanceHintSession, int32_t* const threadIds,
                                  size_t* const size) {
    return android::performance_hint::APerformanceHint_getThreadIds(aPerformanceHintSession, threadIds, size);
}

void APerformanceHint_setIHintManagerForTesting(void* iManager) {
    android::performance_hint::APerformanceHint_setIHintManagerForTesting(iManager);
}
