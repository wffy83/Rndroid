// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include "native_binder_process/binder_process_bridge.h"

#include <cerrno>
#ifdef __ANDROID__
#include <binder/BpBinder.h>
#include <binder/IPCThreadState.h>
#include <binder/ProcessState.h>
#include <binderthreadstate/CallerUtils.h>
#include <utils/Vector.h>
#else
#include <atomic>
#endif
#include <unistd.h>

#include <limits>
#include <mutex>

namespace {
#ifndef __ANDROID__
std::atomic<bool> gThreadPoolStarted{false};
std::atomic<bool> gBackgroundSchedulingDisabled{false};
std::atomic<uint32_t> gMaxThreads{0};
thread_local int32_t gCallingWorkSource = -1;
thread_local bool gPropagateWorkSource = false;
#endif

enum class ProcessProfile {
    NONE,
    SYSTEM_SERVER,
    APPLICATION,
};

enum class ProcessPhase {
    UNCONFIGURED,
    CONFIGURED,
    REGISTERING_TRANSACTION_CALLBACKS,
    TRANSACTION_CALLBACKS_REGISTERED,
    STARTING,
    STARTED,
    STOPPING,
    STOPPED,
    FAILED,
};

struct ProcessLifecycle {
    std::mutex mutex;
    ProcessProfile profile = ProcessProfile::NONE;
    ProcessPhase phase = ProcessPhase::UNCONFIGURED;
    // IPCThreadState exposes no static getter for this process-global policy. Keep the value
    // that this owner successfully installed so readiness probes do not instantiate a
    // thread-local IPCThreadState merely to inspect it.
    bool backgroundSchedulingDisabled = false;
};

ProcessLifecycle gProcessLifecycle;

int32_t invalidPhaseStatus(ProcessPhase phase) {
    return phase == ProcessPhase::FAILED ? -EIO : -EPERM;
}

int32_t ensureReadyLocked(ProcessProfile expectedProfile) {
    if (gProcessLifecycle.phase != ProcessPhase::STARTED ||
        gProcessLifecycle.profile != expectedProfile) {
        return invalidPhaseStatus(gProcessLifecycle.phase);
    }
#ifdef __ANDROID__
    const auto process = android::ProcessState::selfOrNull();
    if (process == nullptr || !process->isThreadPoolStarted()) return -ENOTCONN;
#else
    if (!gThreadPoolStarted.load(std::memory_order_acquire)) return -ENOTCONN;
#endif
    return 0;
}
} // namespace

extern "C" int32_t native_binder_process_configure_system_server(uint32_t max_threads) {
    std::lock_guard<std::mutex> lock(gProcessLifecycle.mutex);
    if (gProcessLifecycle.phase != ProcessPhase::UNCONFIGURED) {
        return invalidPhaseStatus(gProcessLifecycle.phase);
    }
    if (max_threads == 0) return -EINVAL;

#ifdef __ANDROID__
    // ProcessState::self() has irreversible process-wide construction effects. Reject an
    // externally-created ProcessState as late configuration rather than adopting an unknown
    // Binder driver/policy before applying SystemServer's API-34 setup.
    if (android::ProcessState::selfOrNull() != nullptr ||
        android::IPCThreadState::selfOrNull() != nullptr) {
        gProcessLifecycle.phase = ProcessPhase::FAILED;
        return -EBUSY;
    }
    const auto process = android::ProcessState::self();
    // Framework BinderProxy owns warning defaults and per-object/thread state. Do not replace
    // Binder.setWarnOnBlocking with a libbinder-wide policy affecting mature native callers.
    android::IPCThreadState::disableBackgroundScheduling(true);
    const int32_t status = process->setThreadPoolMaxThreadCount(max_threads);
    if (status != 0) {
        gProcessLifecycle.phase = ProcessPhase::FAILED;
        return status;
    }
#else
    if (gThreadPoolStarted.load(std::memory_order_acquire)) {
        gProcessLifecycle.phase = ProcessPhase::FAILED;
        return -EBUSY;
    }
    gBackgroundSchedulingDisabled.store(true, std::memory_order_release);
    gMaxThreads.store(max_threads, std::memory_order_release);
#endif
    gProcessLifecycle.profile = ProcessProfile::SYSTEM_SERVER;
    gProcessLifecycle.backgroundSchedulingDisabled = true;
    gProcessLifecycle.phase = ProcessPhase::CONFIGURED;
    return 0;
}

extern "C" int32_t native_binder_process_configure_application() {
    std::lock_guard<std::mutex> lock(gProcessLifecycle.mutex);
    if (gProcessLifecycle.phase != ProcessPhase::UNCONFIGURED) {
        return invalidPhaseStatus(gProcessLifecycle.phase);
    }
#ifdef __ANDROID__
    // As above, do not adopt a ProcessState or IPCThreadState constructed by an earlier owner:
    // application Binder defaults and callback registration must precede all Binder runtime use.
    if (android::ProcessState::selfOrNull() != nullptr ||
        android::IPCThreadState::selfOrNull() != nullptr) {
        gProcessLifecycle.phase = ProcessPhase::FAILED;
        return -EBUSY;
    }
    const auto process = android::ProcessState::self();
    process->setCallRestriction(android::ProcessState::CallRestriction::NONE);
    android::IPCThreadState::disableBackgroundScheduling(false);
#else
    if (gThreadPoolStarted.load(std::memory_order_acquire)) {
        gProcessLifecycle.phase = ProcessPhase::FAILED;
        return -EBUSY;
    }
    gBackgroundSchedulingDisabled.store(false, std::memory_order_release);
    // ProcessState's platform default is 15. Preserve it instead of configuring another pool.
    gMaxThreads.store(15, std::memory_order_release);
#endif
    gProcessLifecycle.profile = ProcessProfile::APPLICATION;
    gProcessLifecycle.backgroundSchedulingDisabled = false;
    gProcessLifecycle.phase = ProcessPhase::CONFIGURED;
    return 0;
}

extern "C" int32_t native_binder_process_begin_transaction_callback_registration() {
    std::lock_guard<std::mutex> lock(gProcessLifecycle.mutex);
    if (gProcessLifecycle.phase != ProcessPhase::CONFIGURED) {
        return invalidPhaseStatus(gProcessLifecycle.phase);
    }
    gProcessLifecycle.phase = ProcessPhase::REGISTERING_TRANSACTION_CALLBACKS;
    return 0;
}

extern "C" int32_t native_binder_process_complete_transaction_callback_registration() {
    std::lock_guard<std::mutex> lock(gProcessLifecycle.mutex);
    if (gProcessLifecycle.phase != ProcessPhase::REGISTERING_TRANSACTION_CALLBACKS) {
        return invalidPhaseStatus(gProcessLifecycle.phase);
    }
    gProcessLifecycle.phase = ProcessPhase::TRANSACTION_CALLBACKS_REGISTERED;
    return 0;
}

extern "C" void native_binder_process_fail_transaction_callback_registration() {
    std::lock_guard<std::mutex> lock(gProcessLifecycle.mutex);
    if (gProcessLifecycle.phase == ProcessPhase::REGISTERING_TRANSACTION_CALLBACKS) {
        gProcessLifecycle.phase = ProcessPhase::FAILED;
    }
}

extern "C" int32_t native_binder_process_start_thread_pool() {
#ifdef __ANDROID__
    android::sp<android::ProcessState> process;
#endif
    {
        std::lock_guard<std::mutex> lock(gProcessLifecycle.mutex);
        if (gProcessLifecycle.phase != ProcessPhase::TRANSACTION_CALLBACKS_REGISTERED) {
            return invalidPhaseStatus(gProcessLifecycle.phase);
        }
#ifdef __ANDROID__
        process = android::ProcessState::selfOrNull();
        if (process == nullptr) {
            gProcessLifecycle.phase = ProcessPhase::FAILED;
            return -ENOTCONN;
        }
        if (process->isThreadPoolStarted()) {
            gProcessLifecycle.phase = ProcessPhase::FAILED;
            return -EALREADY;
        }
#else
        if (gThreadPoolStarted.load(std::memory_order_acquire)) {
            gProcessLifecycle.phase = ProcessPhase::FAILED;
            return -EALREADY;
        }
#endif
        gProcessLifecycle.phase = ProcessPhase::STARTING;
    }

#ifdef __ANDROID__
    process->startThreadPool();
    const bool started = process->isThreadPoolStarted();
#else
    gThreadPoolStarted.store(true, std::memory_order_release);
    const bool started = true;
#endif

    std::lock_guard<std::mutex> lock(gProcessLifecycle.mutex);
    gProcessLifecycle.phase = started ? ProcessPhase::STARTED : ProcessPhase::FAILED;
    return started ? 0 : -ENOTCONN;
}

extern "C" int32_t native_binder_process_stop_process() {
    {
        std::lock_guard<std::mutex> lock(gProcessLifecycle.mutex);
        if (gProcessLifecycle.phase != ProcessPhase::STARTED ||
            gProcessLifecycle.profile != ProcessProfile::APPLICATION) {
            return invalidPhaseStatus(gProcessLifecycle.phase);
        }
        gProcessLifecycle.phase = ProcessPhase::STOPPING;
    }
#ifdef __ANDROID__
    // AppRuntime.onStarted/onExit closes the driver after main returns. stopProcess flushes the
    // caller's pending commands first; closing the shared fd releases pool threads and causes
    // peers' existing libbinder death recipients to observe process death.
    android::IPCThreadState::self()->stopProcess();
#endif
    std::lock_guard<std::mutex> lock(gProcessLifecycle.mutex);
    gProcessLifecycle.phase = ProcessPhase::STOPPED;
    return 0;
}

extern "C" int32_t native_binder_process_ensure_system_server_ready() {
    std::lock_guard<std::mutex> lock(gProcessLifecycle.mutex);
    const int32_t status = ensureReadyLocked(ProcessProfile::SYSTEM_SERVER);
    if (status != 0) return status;
#ifdef __ANDROID__
    // `backgroundSchedulingDisabled` is an instance method. Calling self() here would create
    // an IPCThreadState on the main thread solely for a readiness probe, which is not part of
    // API-34 SystemServer construction. If one already exists, verify the real global value;
    // otherwise use the successful configuration record above.
    if (android::IPCThreadState* thread_state = android::IPCThreadState::selfOrNull();
        thread_state != nullptr ? !thread_state->backgroundSchedulingDisabled()
                                : !gProcessLifecycle.backgroundSchedulingDisabled) {
        return -EPERM;
    }
    const auto process = android::ProcessState::selfOrNull();
    if (process == nullptr || process->getThreadPoolMaxTotalThreadCount() != 31) return -ERANGE;
#else
    if (!gBackgroundSchedulingDisabled.load(std::memory_order_acquire)) return -EPERM;
    if (gMaxThreads.load(std::memory_order_acquire) != 31) return -ERANGE;
#endif
    return 0;
}

extern "C" int32_t native_binder_process_ensure_application_ready() {
    std::lock_guard<std::mutex> lock(gProcessLifecycle.mutex);
    const int32_t status = ensureReadyLocked(ProcessProfile::APPLICATION);
    if (status != 0) return status;
#ifdef __ANDROID__
    if (android::IPCThreadState* thread_state = android::IPCThreadState::selfOrNull();
        thread_state != nullptr ? thread_state->backgroundSchedulingDisabled()
                                : gProcessLifecycle.backgroundSchedulingDisabled) {
        return -EPERM;
    }
    const auto process = android::ProcessState::selfOrNull();
    if (process == nullptr || process->getThreadPoolMaxTotalThreadCount() != 15) return -ERANGE;
#else
    if (gBackgroundSchedulingDisabled.load(std::memory_order_acquire)) return -EPERM;
    if (gMaxThreads.load(std::memory_order_acquire) != 15) return -ERANGE;
#endif
    return 0;
}

extern "C" int32_t native_binder_process_ensure_started() {
    std::lock_guard<std::mutex> lock(gProcessLifecycle.mutex);
    if (gProcessLifecycle.profile == ProcessProfile::NONE) return -EPERM;
    return ensureReadyLocked(gProcessLifecycle.profile);
}

extern "C" bool native_binder_process_background_scheduling_disabled() {
#ifdef __ANDROID__
    // Do not construct a per-thread IPCThreadState merely for a diagnostic query. The policy is
    // static; a current thread that already has state can observe it directly, otherwise the
    // lifecycle record is the configuration proof.
    if (android::IPCThreadState* thread_state = android::IPCThreadState::selfOrNull();
        thread_state != nullptr) {
        return thread_state->backgroundSchedulingDisabled();
    }
    std::lock_guard<std::mutex> lock(gProcessLifecycle.mutex);
    return gProcessLifecycle.backgroundSchedulingDisabled;
#else
    return gBackgroundSchedulingDisabled.load(std::memory_order_acquire);
#endif
}

extern "C" bool native_binder_process_thread_pool_started() {
#ifdef __ANDROID__
    const auto process = android::ProcessState::selfOrNull();
    return process != nullptr && process->isThreadPoolStarted();
#else
    return gThreadPoolStarted.load(std::memory_order_acquire);
#endif
}

extern "C" uint32_t native_binder_process_max_total_thread_count() {
#ifdef __ANDROID__
    const auto process = android::ProcessState::selfOrNull();
    if (process == nullptr) return 0;
    const size_t count = process->getThreadPoolMaxTotalThreadCount();
    return count > std::numeric_limits<uint32_t>::max() ? std::numeric_limits<uint32_t>::max()
                                                        : static_cast<uint32_t>(count);
#else
    return gMaxThreads.load(std::memory_order_acquire);
#endif
}

extern "C" int64_t native_binder_process_clear_calling_identity() {
#ifdef __ANDROID__
    return android::IPCThreadState::self()->clearCallingIdentity();
#else
    return 0;
#endif
}

extern "C" void native_binder_process_restore_calling_identity(int64_t token) {
#ifdef __ANDROID__
    android::IPCThreadState::self()->restoreCallingIdentity(token);
#else
    (void)token;
#endif
}

#ifdef __ANDROID__
// ABI-INTEROP: android_os_Binder_getThreadStrictModePolicy
extern "C" int32_t native_binder_process_get_thread_strict_mode_policy() {
    return android::IPCThreadState::self()->getStrictModePolicy();
}

// ABI-INTEROP: android_os_Binder_setThreadStrictModePolicy
extern "C" void native_binder_process_set_thread_strict_mode_policy(int32_t policy) {
    android::IPCThreadState::self()->setStrictModePolicy(policy);
}
#endif

extern "C" void native_binder_process_flush_pending_commands() {
#ifdef __ANDROID__
    android::IPCThreadState::self()->flushCommands();
#endif
}

extern "C" void native_binder_process_block_until_thread_available() {
#ifdef __ANDROID__
    android::IPCThreadState::self()->blockUntilThreadAvailable();
#endif
}

extern "C" uintptr_t native_binder_process_serving_stack_pointer() {
#ifdef __ANDROID__
    return reinterpret_cast<uintptr_t>(android::IPCThreadState::self()->getServingStackPointer());
#else
    return 0;
#endif
}

extern "C" uint32_t native_binder_process_get_calling_uid() {
#ifdef __ANDROID__
    return static_cast<uint32_t>(android::IPCThreadState::self()->getCallingUid());
#else
    return static_cast<uint32_t>(getuid());
#endif
}

extern "C" int32_t native_binder_process_get_calling_pid() {
#ifdef __ANDROID__
    return static_cast<int32_t>(android::IPCThreadState::self()->getCallingPid());
#else
    return static_cast<int32_t>(getpid());
#endif
}

// Original Binder JNI selects the nearer Binder/HwBinder serving call, not any serving
// call and not a newly introduced Rust thread-local state.
// ABI-INTEROP: getCurrentServingCall
extern "C" bool native_binder_process_is_directly_handling_transaction() {
#ifdef __ANDROID__
    return android::getCurrentServingCall() == android::BinderCallType::BINDER;
#else
    // The existing host process bridge has no Android IPCThreadState transaction issuer.
    return false;
#endif
}

extern "C" int64_t native_binder_process_set_calling_work_source_uid(int32_t uid) {
#ifdef __ANDROID__
    android::IPCThreadState* state = android::IPCThreadState::self();
    if (uid == android::IPCThreadState::kUnsetWorkSource) {
        const int64_t token = state->clearCallingWorkSource();
        state->clearPropagateWorkSource();
        return token;
    }
    return state->setCallingWorkSourceUid(static_cast<uid_t>(uid));
#else
    const int64_t token = (static_cast<int64_t>(gPropagateWorkSource) << 32) |
            static_cast<uint32_t>(gCallingWorkSource);
    gCallingWorkSource = uid;
    gPropagateWorkSource = uid != -1;
    return token;
#endif
}

extern "C" void native_binder_process_restore_calling_work_source(int64_t token) {
#ifdef __ANDROID__
    android::IPCThreadState::self()->restoreCallingWorkSource(token);
#else
    gCallingWorkSource = static_cast<int32_t>(token);
    gPropagateWorkSource = ((token >> 32) & 1) != 0;
#endif
}

extern "C" int32_t native_binder_internal_proxy_counts(
        void* context, void (*append)(void*, int32_t, int32_t)) {
#ifdef __ANDROID__
    // Original BinderInternal JNI reads BpBinder once under its existing tracking lock,
    // then inserts these signed jint keys/counts into a SparseIntArray. No enable or pool
    // initialization occurs as a side effect of this query.
    android::Vector<uint32_t> uids, counts;
    android::BpBinder::getCountByUid(uids, counts);
    for (size_t i = 0; i < uids.size(); ++i) {
        append(context, static_cast<int32_t>(uids[i]), static_cast<int32_t>(counts[i]));
    }
    return 0;
#else
    (void)context;
    (void)append;
    return -ENOSYS;
#endif
}

// ABI-INTEROP: android_os_BinderInternal_proxyLimitcallback
extern "C" int32_t native_binder_internal_proxy_limit_callback(void (*callback)(int32_t)) {
#ifdef __ANDROID__
    android::BpBinder::setLimitCallback(callback);
    return 0;
#else
    (void)callback;
    return -ENOSYS;
#endif
}

// ABI-INTEROP: android_os_BinderInternal_setBinderProxyCountWatermarks
extern "C" int32_t native_binder_internal_proxy_watermarks(int32_t high, int32_t low) {
#ifdef __ANDROID__
    android::BpBinder::setBinderProxyCountWatermarks(high, low);
    return 0;
#else
    (void)high;
    (void)low;
    return -ENOSYS;
#endif
}

// ABI-INTEROP: android_os_BinderInternal_setBinderProxyCountEnabled
extern "C" int32_t native_binder_internal_proxy_count_enabled(bool enabled) {
#ifdef __ANDROID__
    android::BpBinder::setCountByUidEnabled(enabled);
    return 0;
#else
    (void)enabled;
    return -ENOSYS;
#endif
}
