// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include "native_handler/looper_bridge.h"

#include <utils/Looper.h>
#include <utils/AndroidThreads.h>
#include <utils/Timers.h>
#include <utils/SystemClock.h>

#ifdef __ANDROID__
#include <cutils/trace.h>
#include <log/log.h>
#include <processgroup/sched_policy.h>
#include <sys/system_properties.h>
#endif

#include <cerrno>
#include <algorithm>
#include <cinttypes>
#include <cstdio>
#include <cstdlib>
#include <limits>
#include <new>
#include <string>
#include <sys/syscall.h>
#include <unistd.h>
#include <utility>

namespace {

constexpr int32_t kCallbackEventInput = 1 << 0;
constexpr int32_t kCallbackEventOutput = 1 << 1;
constexpr int32_t kCallbackEventError = 1 << 2;

class NativeHandlerFdLooperCallback final : public android::LooperCallback {
public:
    NativeHandlerFdLooperCallback(NativeHandlerFdCallback callback, void* context,
                                 NativeHandlerContextRelease releaseContext)
          : mCallback(callback), mContext(context), mReleaseContext(releaseContext) {}

    ~NativeHandlerFdLooperCallback() override {
        if (mReleaseContext != nullptr) mReleaseContext(mContext);
    }

    int handleEvent(int fd, int looperEvents, void*) override {
        if (mCallback == nullptr) {
            return 0;
        }
        int32_t events = 0;
        if ((looperEvents & android::Looper::EVENT_INPUT) != 0) {
            events |= kCallbackEventInput;
        }
        if ((looperEvents & android::Looper::EVENT_OUTPUT) != 0) {
            events |= kCallbackEventOutput;
        }
        if ((looperEvents & (android::Looper::EVENT_ERROR | android::Looper::EVENT_HANGUP |
                            android::Looper::EVENT_INVALID)) != 0) {
            events |= kCallbackEventError;
        }
        const int32_t watchedEvents = mCallback(mContext, fd, events);
        return watchedEvents == 0 ? 0 : 1;
    }

private:
    NativeHandlerFdCallback mCallback;
    // Rust's SAME Queue Weak reference. The callback owns its context until the last
    // registration/in-flight callback retires, even after the native peer is destroyed.
    void* mContext;
    NativeHandlerContextRelease mReleaseContext;
};

// Same two lifetimes as NativeMessageQueue::WeakLooperCallback: a registration does not
// retain the native MessageQueue peer. An already-promoted callback may finish, but after
// peer disposal no fresh callback may reach the still-live Java/logical Queue.
class NativeHandlerWeakLooperCallback final : public android::LooperCallback {
public:
    explicit NativeHandlerWeakLooperCallback(const android::wp<android::LooperCallback>& callback)
          : mCallback(callback) {}

    int handleEvent(int fd, int events, void* data) override {
        const android::sp<android::LooperCallback> callback = mCallback.promote();
        return callback != nullptr ? callback->handleEvent(fd, events, data) : 0;
    }

private:
    android::wp<android::LooperCallback> mCallback;
};

int toLooperEvents(int32_t events) {
    int looperEvents = 0;
    if ((events & kCallbackEventInput) != 0) {
        looperEvents |= android::Looper::EVENT_INPUT;
    }
    if ((events & kCallbackEventOutput) != 0) {
        looperEvents |= android::Looper::EVENT_OUTPUT;
    }
    return looperEvents;
}

}  // namespace

struct NativeHandlerLooper {
    android::sp<android::Looper> looper;
    android::sp<NativeHandlerFdLooperCallback> callback;
};

namespace { const char kPlatformLooperReference = 0; }
extern "C" void* native_handler_looper_acquire_platform(NativeHandlerLooper* peer) {
    if (peer == nullptr) return nullptr;
    auto* looper = peer->looper.get();
    looper->incStrong(&kPlatformLooperReference);
    return looper;
}
extern "C" void native_handler_looper_release_platform(void* value) {
    if (value != nullptr) static_cast<android::Looper*>(value)->decStrong(&kPlatformLooperReference);
}
extern "C" void native_handler_log_callback_failure(const char* operation,
        const uint8_t* description, size_t length, bool inCallback) {
    const int count = static_cast<int>(std::min(length, static_cast<size_t>(INT32_MAX)));
#ifdef __ANDROID__
    __android_log_print(ANDROID_LOG_ERROR, "MessageQueue", "%s: %s\n%.*s",
            inCallback ? "Exception in MessageQueue callback" : "Exception", operation,
            count, reinterpret_cast<const char*>(description));
#else
    fprintf(stderr, "MessageQueue %s: %s\n%.*s\n",
            inCallback ? "callback exception" : "exception", operation,
            count, reinterpret_cast<const char*>(description));
#endif
    if (!inCallback) {
        fprintf(stderr, "raiseException() was called when not in a callback, exiting.\n");
        abort();
    }
}

extern "C" NativeHandlerLooper* native_handler_looper_create_current_thread(
        NativeHandlerFdCallback callback, void* context,
        NativeHandlerContextRelease release_context) {
    android::sp<android::Looper> looper = android::Looper::getForThread();
    if (looper == nullptr) {
        // android_os_MessageQueue creates a callback-only Looper and installs it in TLS.
        looper = android::sp<android::Looper>::make(false);
        android::Looper::setForThread(looper);
    }
    auto fdCallback = android::sp<NativeHandlerFdLooperCallback>::make(
            callback, context, release_context);
    return new (std::nothrow)
            NativeHandlerLooper{std::move(looper), std::move(fdCallback)};
}

extern "C" void native_handler_looper_detach_current_thread(NativeHandlerLooper* looper) {
    if (looper != nullptr && android::Looper::getForThread() == looper->looper) {
        android::Looper::setForThread(nullptr);
    }
}

extern "C" void native_handler_looper_destroy(NativeHandlerLooper* looper) {
    delete looper;
}

extern "C" int32_t native_handler_looper_poll_once(NativeHandlerLooper* looper,
                                                     int32_t timeout_millis) {
    if (looper == nullptr) {
        return android::Looper::POLL_ERROR;
    }
    // A callback may reenter and dispose the MessageQueue peer. Keep the original libutils
    // poller alive through this call independently of that peer; do not touch the peer after it.
    const android::sp<android::Looper> poller = looper->looper;
    return poller->pollOnce(timeout_millis);
}

extern "C" void native_handler_looper_wake(NativeHandlerLooper* looper) {
    if (looper != nullptr) {
        looper->looper->wake();
    }
}

extern "C" bool native_handler_looper_is_polling(NativeHandlerLooper* looper) {
    return looper != nullptr && looper->looper->isPolling();
}

extern "C" void native_handler_looper_set_fd_events(NativeHandlerLooper* looper, int32_t fd,
                                                      int32_t events) {
    if (looper == nullptr) {
        return;
    }
    if (events == 0) {
        looper->looper->removeFd(fd);
        return;
    }
    const android::sp<android::LooperCallback> weakCallback =
            android::sp<NativeHandlerWeakLooperCallback>::make(looper->callback);
    looper->looper->addFd(fd, android::Looper::POLL_CALLBACK, toLooperEvents(events),
                          weakCallback, nullptr);
}

extern "C" bool native_handler_trace_is_enabled(uint64_t trace_tag) {
#ifdef __ANDROID__
    return atrace_is_tag_enabled(trace_tag);
#else
    (void)trace_tag;
    return false;
#endif
}

extern "C" void native_handler_trace_begin(uint64_t trace_tag, const char* name) {
#ifdef __ANDROID__
    atrace_begin(trace_tag, name == nullptr ? "Handler" : name);
#else
    (void)trace_tag;
    (void)name;
#endif
}

extern "C" void native_handler_trace_end(uint64_t trace_tag) {
#ifdef __ANDROID__
    atrace_end(trace_tag);
#else
    (void)trace_tag;
#endif
}

extern "C" void native_handler_log_slow_message(bool delivery, uint64_t duration_millis,
                                                   uint64_t handler_id, int32_t what,
                                                   const char* thread_name) {
#ifdef __ANDROID__
    ALOGW("Slow %s took %" PRIu64 "ms %s h=%" PRIu64 " m=%d",
          delivery ? "delivery" : "dispatch", duration_millis,
          thread_name == nullptr ? "unknown" : thread_name, handler_id, what);
#else
    (void)delivery;
    (void)duration_millis;
    (void)handler_id;
    (void)what;
    (void)thread_name;
#endif
}

extern "C" void native_handler_log_delivery_drained() {
#ifdef __ANDROID__
    ALOGW("Drained");
#endif
}

extern "C" int32_t native_handler_slow_threshold_override(const char* thread_name) {
#ifdef __ANDROID__
    if (thread_name == nullptr) {
        return -1;
    }
    const std::string property_name = "log.looper." + std::to_string(getuid()) + "." +
            thread_name + ".slow";
    char property_value[PROP_VALUE_MAX] = {};
    if (__system_property_get(property_name.c_str(), property_value) <= 0) {
        return -1;
    }
    errno = 0;
    char* end = nullptr;
    const long value = strtol(property_value, &end, 10);
    if (errno != 0 || end == property_value || *end != '\0' || value < -1 ||
        value > std::numeric_limits<int32_t>::max()) {
        return -1;
    }
    return static_cast<int32_t>(value);
#else
    (void)thread_name;
    return -1;
#endif
}

extern "C" uint64_t native_handler_uptime_millis() {
    return static_cast<uint64_t>(::android::uptimeMillis());
}

extern "C" uint64_t native_handler_elapsed_realtime_millis() {
    return static_cast<uint64_t>(::android::elapsedRealtime());
}

extern "C" int32_t native_handler_current_tid() {
#ifdef __ANDROID__
    // Bionic caches the tid in the thread's TLS (fork updates it), so the
    // owner-thread check on every local capability release stays in user space.
    return static_cast<int32_t>(gettid());
#else
    return static_cast<int32_t>(syscall(SYS_gettid));
#endif
}

extern "C" int32_t native_handler_move_thread_to_system_cpuset(int32_t tid) {
#ifdef __ANDROID__
    return set_cpuset_policy(tid, SP_SYSTEM);
#else
    (void)tid;
    return 0;
#endif
}

extern "C" int32_t native_handler_move_thread_to_top_app_sched_group(int32_t tid) {
#ifdef __ANDROID__
    return set_sched_policy(tid, SP_TOP_APP);
#else
    (void)tid;
    return 0;
#endif
}
