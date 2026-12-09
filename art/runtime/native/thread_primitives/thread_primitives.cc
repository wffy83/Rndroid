/*
 * Copyright (C) 2011 The Android Open Source Project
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

// Native form of ART Thread's interrupt/wait state and Monitor's observable lock/wait path.
// Managed references, GC suspension, monitor inflation and Java exception classes are omitted.
#include "native_thread_primitives.h"
#include "native_runtime_state.h"
#include "../../thread_interrupt_state.h"
#include "../../monitor_wait_set.h"
#include "palette/palette.h"
#include "base/utils.h"
#include "base/time_utils.h"
#include <android-base/stringprintf.h>
#include "dex/utf-inl.h"
#include <android-base/logging.h>
#include <atomic>
#include <chrono>
#include <condition_variable>
#include <cstdlib>
#include <cstring>
#include <linux/futex.h>
#include <memory>
#include <mutex>
#include <string>
#include <utility>
#include <pthread.h>
#include <sys/syscall.h>
#include <unistd.h>

namespace {
struct Monitor;
struct Peer;
// Completion belongs to one real OS thread. A joiner's cancellation registration retains
// only this predicate until that join returns; it is not an Object monitor or wait set.
struct Completion {
    std::mutex mutex;
    std::condition_variable changed;
    bool alive = true;
};
struct NativeState {
    std::atomic<uint32_t> interrupted{0};
    // ART: permit=0, no permit=1, waiter=2. Interrupt must retain its unpark side effect even
    // when the current admitted consumer is a monitor wait rather than LockSupport.park.
    std::atomic<int32_t> park_state{1};
    std::mutex wait_mutex;
    std::condition_variable wait_cond;
    std::shared_ptr<Completion> joining;
    Monitor* wait_monitor = nullptr;
    Peer* wait_next = nullptr;
};
std::mutex thread_list_lock;
struct Peer {
    std::atomic<unsigned> refs{1};
    std::unique_ptr<NativeState> native = std::make_unique<NativeState>();
    const std::shared_ptr<Completion> completion = std::make_shared<Completion>();
    void* thread_object = nullptr;
    void (*object_terminated)(void*) = nullptr;
    void (*object_release)(void*) = nullptr;
    void (*run)(void*) = nullptr;
    NativeThreadPendingFailure pending{}; // Existing callers retire this separate protocol next.
    Peer* GetWaitNext() { return native->wait_next; }
    void SetWaitNext(Peer* next) { native->wait_next = next; }
};
void Release(Peer* peer) {
    if (peer->refs.fetch_sub(1, std::memory_order_acq_rel) == 1) delete peer;
}
void Complete(Peer* peer) {
    std::lock_guard<std::mutex> lock(peer->completion->mutex);
    peer->completion->alive = false;
    peer->completion->changed.notify_all();
}
pthread_key_t peer_key;
pthread_once_t peer_key_once = PTHREAD_ONCE_INIT;
void HandlePendingFailure(Peer* peer) {
    auto failure = std::exchange(peer->pending, {});
    if (failure.context == nullptr) return;
    // Same HandleUncaughtExceptions order: clear original, dispatch, clear secondary.
    failure.dispatch(failure.context, peer->thread_object);
    auto secondary = std::exchange(peer->pending, {});
    if (secondary.context != nullptr) secondary.release(secondary.context);
    failure.release(failure.context);
}
void ExitPeer(void* value) {
    auto* peer = static_cast<Peer*>(value);
    // Bionic runs C++/Rust language TLS destructors before pthread key cleanup. A C++ TLS
    // owner could otherwise be destroyed before another Runtime TLS release callback reenters
    // Thread. Native wait resources are still released at exit, not at the last retained handle.
    // pthread clears its key before calling this destructor. Preserve currentThread identity
    // through libcore exit callbacks, as original Thread::Destroy does through managed cleanup.
    CHECK_EQ(pthread_setspecific(peer_key, peer), 0);
    HandlePendingFailure(peer);
    Complete(peer);
    if (peer->thread_object != nullptr) {
        peer->object_terminated(peer->thread_object);
        void* object = std::exchange(peer->thread_object, nullptr);
        peer->object_release(object);
    }
    { std::lock_guard<std::mutex> lock(thread_list_lock); peer->native.reset(); }
    CHECK_EQ(pthread_setspecific(peer_key, nullptr), 0);
    Release(peer);
}
void MakePeerKey() { CHECK_EQ(pthread_key_create(&peer_key, ExitPeer), 0); }
void BindObject(Peer* peer, void* object, void (*terminated)(void*), void (*release)(void*)) {
    CHECK(peer->thread_object == nullptr);
    CHECK(object != nullptr && terminated != nullptr && release != nullptr);
    peer->thread_object = object;
    peer->object_terminated = terminated;
    peer->object_release = release;
}
void* RunCreatedPeer(void* value) {
    auto* peer = static_cast<Peer*>(value);
    CHECK(pthread_getspecific(peer_key) == nullptr);
    CHECK_EQ(pthread_setspecific(peer_key, peer), 0);
    // The creating native owner completes run/error handling before its one TLS exit path.
    peer->run(peer->thread_object);
    // Bionic first retires language TLS, then invokes this existing pthread key destructor.
    // Running ExitPeer here would invalidate identity/wait state before those data releases.
    return nullptr;
}
Peer* CurrentPeer() {
    CHECK_EQ(pthread_once(&peer_key_once, MakePeerKey), 0);
    auto* peer = static_cast<Peer*>(pthread_getspecific(peer_key));
    if (peer == nullptr) {
        peer = new Peer;
        CHECK_EQ(pthread_setspecific(peer_key, peer), 0);
    }
    return peer;
}

struct Monitor {
    std::mutex lock;
    std::atomic<Peer*> owner{nullptr};
    unsigned recursion = 0; // Original lock_count_: initial acquisition has count zero.
    Peer* waiting = nullptr;
    Peer* waking = nullptr;
    void Enter(Peer* self) {
        if (owner.load(std::memory_order_relaxed) == self) { ++recursion; return; }
        lock.lock();
        owner.store(self, std::memory_order_relaxed);
        recursion = 0;
    }
    void ReleaseAndSignal() {
        // Original Monitor::SignalWaiterAndReleaseMonitorLock wakes at most ONE notified
        // waiter. Unlock before signaling, holding its wait mutex; later unlocks drain the rest.
        while (waking != nullptr) {
            Peer* peer = waking;
            waking = peer->GetWaitNext(); peer->SetWaitNext(nullptr);
            NativeState& state = *peer->native;
            std::unique_lock<std::mutex> wait_lock(state.wait_mutex);
            if (state.wait_monitor != nullptr) {
                lock.unlock(); state.wait_cond.notify_one(); return;
            }
        }
        lock.unlock();
    }
    int Exit(Peer* self) {
        if (owner.load(std::memory_order_relaxed) != self) return 2;
        if (recursion != 0) { --recursion; return 0; }
        owner.store(nullptr, std::memory_order_relaxed);
        ReleaseAndSignal(); return 0;
    }
    int Wait(Peer* self, int64_t millis, int32_t nanos) {
        if (owner.load(std::memory_order_relaxed) != self) return 2;
        if (millis < 0 || nanos < 0 || nanos > 999999) return 3;
        const unsigned previous_recursion = recursion;
        recursion = 0;
        owner.store(nullptr, std::memory_order_relaxed);
        NativeState& state = *self->native;
        bool was_interrupted;
        {
            std::unique_lock<std::mutex> wait_lock(state.wait_mutex);
            CHECK(state.wait_monitor == nullptr);
            CHECK(state.wait_next == nullptr);
            art::monitor_wait_set::Append(waiting, self);
            state.wait_monitor = this;
            ReleaseAndSignal();
            // Release the monitor even when an interrupt was already pending, just as ART.
            if (!art::thread_interrupt_state::IsInterrupted(state.interrupted)) {
                if (millis == 0 && nanos == 0) state.wait_cond.wait(wait_lock);
                else {
                    using Clock = std::chrono::steady_clock;
                    const auto now = Clock::now();
                    const auto maximum = std::chrono::duration_cast<std::chrono::milliseconds>(
                        Clock::time_point::max() - now).count();
                    const auto deadline = millis >= maximum ? Clock::time_point::max()
                        : now + std::chrono::milliseconds(millis) + std::chrono::nanoseconds(nanos);
                    state.wait_cond.wait_until(wait_lock, deadline);
                }
            }
            was_interrupted = art::thread_interrupt_state::IsInterrupted(state.interrupted);
        }
        {
            std::lock_guard<std::mutex> wait_lock(state.wait_mutex);
            state.wait_monitor = nullptr;
        }
        if (was_interrupted) state.interrupted.store(false, std::memory_order_seq_cst);
        Enter(self);
        recursion = previous_recursion;
        if (!art::monitor_wait_set::Remove(waiting, self)) art::monitor_wait_set::Remove(waking, self);
        return was_interrupted ? 1 : 0;
    }
};
}

extern "C" void* native_thread_peer_current_acquire() noexcept {
    Peer* peer = CurrentPeer(); peer->refs.fetch_add(1, std::memory_order_relaxed); return peer;
}
extern "C" int native_thread_peer_current_priority() noexcept {
    // Thread::CreatePeer samples GetNativePriority before the special constructor.
    int32_t priority = 0;
    const auto status = PaletteSchedGetPriority(static_cast<int32_t>(syscall(SYS_gettid)), &priority);
    CHECK(status == PALETTE_STATUS_OK || status == PALETTE_STATUS_CHECK_ERRNO);
    return priority;
}
namespace {
void SetCurrentName(const uint16_t* name, size_t length) {
    // Original String::ToModifiedUtf8 and ART truncation: long zero, four-byte pairs,
    // unreplaced bad surrogates. Shared by CreateCallback and attached CreatePeer.
    CHECK(name != nullptr);
    std::string encoded;
    art::ConvertUtf16ToUtf8<false, true, false>(name, length,
        [&](char value) { encoded.push_back(value); });
    art::SetThreadName(encoded.c_str());
}
}
// ABI-INTEROP: pthread_getname_np
extern "C" void native_thread_peer_current_name(void* context,
    void (*receive)(void*, const uint8_t*, size_t)) noexcept {
    // Read the real existing OS name; this does not construct/attach a Java peer.
    char name[16] = {};
    CHECK_EQ(pthread_getname_np(pthread_self(), name, sizeof(name)), 0);
    receive(context, reinterpret_cast<const uint8_t*>(name), strlen(name));
}
extern "C" void native_thread_peer_set_pending_failure(NativeThreadPendingFailure failure) noexcept {
    auto* peer = CurrentPeer();
    CHECK(peer->thread_object != nullptr);
    CHECK(failure.context != nullptr && failure.dispatch != nullptr && failure.release != nullptr);
    auto previous = std::exchange(peer->pending, failure);
    // No lock spans original owner release; a replaced error is not leaked or dispatched.
    if (previous.context != nullptr) previous.release(previous.context);
}
// Original class-inline peers: art/runtime/thread.h:550/570,
// art::Thread::GetException and art::Thread::ClearException.
// ABI-INTEROP: GetException, ClearException
extern "C" bool native_thread_peer_take_pending_failure(NativeThreadPendingFailure* output) noexcept {
    auto* peer = CurrentPeer();
    CHECK(peer->thread_object != nullptr);
    CHECK(output != nullptr);
    if (peer->pending.context == nullptr) return false;
    *output = std::exchange(peer->pending, {});
    return true;
}
extern "C" void native_thread_peer_handle_pending_failure() noexcept {
    HandlePendingFailure(CurrentPeer());
}
extern "C" void native_thread_peer_assert_no_pending_failure() noexcept {
    const auto& failure = CurrentPeer()->pending;
    if (failure.context == nullptr) return;
    std::string text;
    if (failure.describe != nullptr) {
        failure.describe(failure.context, &text, [](void* context, const uint8_t* bytes, size_t length) {
            static_cast<std::string*>(context)->append(reinterpret_cast<const char*>(bytes), length);
        });
    }
    LOG(FATAL) << "No pending exception expected: " << text;
}
extern "C" void native_thread_peer_apply_current_metadata(const uint16_t* name, size_t length,
                                                           int priority) noexcept {
    // Apply only an explicit Native name; an unnamed pthread keeps its inherited OS name.
    if (name != nullptr) SetCurrentName(name, length);
    const auto status = PaletteSchedSetPriority(static_cast<int32_t>(syscall(SYS_gettid)), priority);
    CHECK(status == PALETTE_STATUS_OK || status == PALETTE_STATUS_CHECK_ERRNO);
}
extern "C" void* native_thread_peer_current_object() noexcept {
    return CurrentPeer()->thread_object;
}
extern "C" void native_thread_peer_bind_current_object(void* object, void (*terminated)(void*), void (*release)(void*)) noexcept {
    BindObject(CurrentPeer(), object, terminated, release);
}
extern "C" void* native_thread_peer_create_bound(void* object, void (*terminated)(void*), void (*release)(void*)) noexcept {
    CHECK_EQ(pthread_once(&peer_key_once, MakePeerKey), 0);
    auto* peer = new Peer;
    BindObject(peer, object, terminated, release);
    return peer;
}
extern "C" NativeThreadStartResult native_thread_peer_start(void* handle, size_t stack_size,
    void (*run)(void*), void* context,
    void* (*failed)(void*, void*, int32_t, uint64_t)) noexcept {
    auto* peer = static_cast<Peer*>(handle);
    CHECK(peer->native != nullptr && peer->thread_object != nullptr && peer->run == nullptr);
    CHECK(run != nullptr);
    CHECK(failed != nullptr);
    peer->run = run;
    pthread_attr_t attr;
    CHECK_EQ(pthread_attr_init(&attr), 0);
    CHECK_EQ(pthread_attr_setdetachstate(&attr, PTHREAD_CREATE_DETACHED), 0);
    // Original Thread::FixStackSize, in the original creating Native owner. Only the
    // interpreter/sanitizer minimum and ART implicit-overflow/reserved VM frames disappear;
    // the native-stack allowance and requested/default size remain Android behavior.
    if (stack_size == 0) stack_size = native_art_runtime_default_stack_size();
    stack_size += 1024 * 1024;
    if (stack_size < static_cast<size_t>(PTHREAD_STACK_MIN)) stack_size = PTHREAD_STACK_MIN;
    const long page_size = sysconf(_SC_PAGESIZE);
    CHECK_GT(page_size, 0);
    const size_t page = static_cast<size_t>(page_size);
    stack_size = (stack_size + page - 1) & ~(page - 1);
    CHECK_EQ(pthread_attr_setstacksize(&attr, stack_size), 0);
    // One reference becomes the child's TLS ownership. The caller must retain its borrowed
    // handle until this call returns: the child may finish before pthread_create returns.
    peer->refs.fetch_add(1, std::memory_order_relaxed);
    pthread_t child;
    const int result = pthread_create(&child, &attr, RunCreatedPeer, peer);
    CHECK_EQ(pthread_attr_destroy(&attr), 0);
    if (result != 0) {
        peer->run = nullptr;
        Release(peer);
        // Keep nativeCreate on the failing thread's stack. The original sequence clears the
        // peer before constructing/throwing the error; libcore owns its reference field.
        void* failure = failed(context, handle, result, static_cast<uint64_t>(stack_size));
        return {result, static_cast<uint64_t>(stack_size), failure};
    }
    return {0, static_cast<uint64_t>(stack_size), nullptr};
}
extern "C" void native_thread_peer_start_error_message(int32_t error, uint64_t stack_size,
    void* context, void (*report)(void*, const uint8_t*, size_t)) noexcept {
    const std::string message = android::base::StringPrintf("pthread_create (%s stack) failed: %s",
        art::PrettySize(stack_size).c_str(), strerror(error));
    report(context, reinterpret_cast<const uint8_t*>(message.data()), message.size());
}
extern "C" void native_thread_peer_abandon_unstarted(void* handle) noexcept {
    auto* peer = static_cast<Peer*>(handle);
    CHECK(peer->run == nullptr);
    void* object = peer->thread_object;
    peer->thread_object = nullptr;
    {
        std::lock_guard<std::mutex> lock(thread_list_lock);
        peer->native.reset();
    }
    Complete(peer);
    // A failed pthread_create has no child execution or join notification. The creator
    // clears its peer association while preserving the actual creation error.
    if (object != nullptr) peer->object_release(object);
}
extern "C" void native_thread_peer_retain(void* handle) noexcept {
    static_cast<Peer*>(handle)->refs.fetch_add(1, std::memory_order_relaxed);
}
extern "C" void native_thread_peer_release(void* handle) noexcept { Release(static_cast<Peer*>(handle)); }
extern "C" int native_thread_peer_is_alive(void* handle) noexcept {
    const auto& completion = static_cast<Peer*>(handle)->completion;
    std::lock_guard<std::mutex> lock(completion->mutex);
    return completion->alive;
}
extern "C" int native_thread_peer_is_interrupted(void* handle) noexcept {
    std::lock_guard<std::mutex> lock(thread_list_lock);
    const auto& state = static_cast<Peer*>(handle)->native;
    return state && art::thread_interrupt_state::IsInterrupted(state->interrupted);
}
extern "C" int native_thread_peer_interrupted() noexcept {
    return art::thread_interrupt_state::Interrupted(CurrentPeer()->native->interrupted);
}
// Native join now waits on this actual peer's completion, without an Object monitor.
// ABI-INTEROP: Object_waitJI
extern "C" int native_thread_peer_join(void* handle, int64_t millis) noexcept {
    auto completion = static_cast<Peer*>(handle)->completion;
    std::unique_lock<std::mutex> lock(completion->mutex);
    if (!completion->alive) return 0; // An already-complete join does not consume interruption.
    NativeState& current = *CurrentPeer()->native;
    {
        std::lock_guard<std::mutex> registration(current.wait_mutex);
        CHECK(current.joining == nullptr && current.wait_monitor == nullptr);
        current.joining = completion;
    }
    const auto wall_millis = [] {
        return std::chrono::duration_cast<std::chrono::milliseconds>(
            std::chrono::system_clock::now().time_since_epoch()).count();
    };
    const int64_t base = wall_millis();
    int64_t elapsed = 0;
    int result = 0;
    for (;;) {
        if (art::thread_interrupt_state::Interrupted(current.interrupted)) {
            result = 1;
            break;
        }
        if (!completion->alive) break;
        if (millis == 0) {
            completion->changed.wait(lock);
        } else {
            const int64_t delay = static_cast<int64_t>(static_cast<uint64_t>(millis) -
                                                      static_cast<uint64_t>(elapsed));
            if (delay <= 0) break;
            using Clock = std::chrono::steady_clock;
            const auto now = Clock::now();
            const auto maximum = std::chrono::duration_cast<std::chrono::milliseconds>(
                Clock::time_point::max() - now).count();
            completion->changed.wait_until(lock, delay >= maximum ? Clock::time_point::max()
                                               : now + std::chrono::milliseconds(delay));
            elapsed = static_cast<int64_t>(static_cast<uint64_t>(wall_millis()) -
                                           static_cast<uint64_t>(base));
        }
    }
    {
        std::lock_guard<std::mutex> registration(current.wait_mutex);
        current.joining.reset();
    }
    return result;
}
// Current-thread sleep keeps the real interruption/monotonic timeout boundary.
// ABI-INTEROP: Thread_sleep
extern "C" int native_thread_peer_sleep(int64_t nanos) noexcept {
    NativeState& current = *CurrentPeer()->native;
    using Clock = std::chrono::steady_clock;
    const auto start = Clock::now();
    const auto maximum = std::chrono::duration_cast<std::chrono::nanoseconds>(
        Clock::time_point::max() - start).count();
    const auto deadline = nanos >= maximum ? Clock::time_point::max()
                                         : start + std::chrono::nanoseconds(nanos);
    std::unique_lock<std::mutex> lock(current.wait_mutex);
    for (;;) {
        if (art::thread_interrupt_state::Interrupted(current.interrupted)) return 1;
        if (Clock::now() >= deadline) return 0;
        current.wait_cond.wait_until(lock, deadline);
    }
}
// Original Thread::Park's relative/untimed path. Reuses interrupt0's permit, never a second
// condition variable or private Future wake flag. Current peer cannot terminate during park.
extern "C" void native_thread_peer_park(int64_t nanos) noexcept {
    auto& permit = CurrentPeer()->native->park_state;
    const int32_t old = permit.fetch_add(1, std::memory_order_relaxed);
    if (old == 0) return;
    CHECK_EQ(old, 1);
    timespec timeout;
    const timespec* duration = nullptr;
    if (nanos > 0) {
        timeout.tv_sec = art::SaturatedTimeT(nanos / INT64_C(1000000000));
        timeout.tv_nsec = nanos % INT64_C(1000000000);
        duration = &timeout;
    }
    if (nanos >= 0) {
        const int result = syscall(SYS_futex, &permit, FUTEX_WAIT_PRIVATE, 2, duration, nullptr, 0);
        if (result == -1 && errno != EINTR && errno != EAGAIN &&
                !(nanos > 0 && errno == ETIMEDOUT)) PLOG(FATAL) << "Failed to park";
    }
    permit.store(1, std::memory_order_relaxed);
}

static void Unpark(NativeState& state) {
    if (art::thread_interrupt_state::UnparkNeedsWake(state.park_state, 0, 2)) {
        static_assert(sizeof(state.park_state) == sizeof(int32_t));
        if (syscall(SYS_futex, &state.park_state, FUTEX_WAKE_PRIVATE, 1, nullptr, nullptr, 0) == -1)
            PLOG(FATAL) << "Failed to unpark";
    }
}
extern "C" int native_thread_peer_unpark(void* handle) noexcept {
    // Same ThreadList lifetime interval as Unsafe_unpark: a retained peer may already be dead.
    std::lock_guard<std::mutex> list_lock(thread_list_lock);
    const auto& state = static_cast<Peer*>(handle)->native;
    if (!state) return 0;
    Unpark(*state);
    return 1;
}
extern "C" void native_thread_peer_interrupt0(void* handle) noexcept {
    std::shared_ptr<Completion> joining;
    {
        std::lock_guard<std::mutex> list_lock(thread_list_lock);
        const auto& state = static_cast<Peer*>(handle)->native;
        if (!state) return;
        {
            std::lock_guard<std::mutex> wait_lock(state->wait_mutex);
            if (!art::thread_interrupt_state::BeginInterrupt(state->interrupted)) return;
            joining = state->joining;
            state->wait_cond.notify_one();
        }
        Unpark(*state);
    }
    if (joining) {
        // Never invert completion -> cancellation-registration lock order. The retained
        // predicate outlives a concurrent unregister; a late wake is merely spurious.
        std::lock_guard<std::mutex> lock(joining->mutex);
        joining->changed.notify_all();
    }
}
extern "C" void* native_monitor_create() noexcept { return new Monitor; }
extern "C" void native_monitor_destroy(void* handle) noexcept { delete static_cast<Monitor*>(handle); }
extern "C" void native_monitor_enter(void* handle) noexcept { static_cast<Monitor*>(handle)->Enter(CurrentPeer()); }
extern "C" int native_monitor_exit(void* handle) noexcept { return static_cast<Monitor*>(handle)->Exit(CurrentPeer()); }
// ABI-INTEROP: Thread::HoldsLock
extern "C" bool native_monitor_is_held_by_current_thread(void* handle) noexcept {
    // Query the same original owner without CurrentPeer's lazy allocation.
    // Only this exact existing TLS peer can own the monitor; there is no VM attachment.
    CHECK_EQ(pthread_once(&peer_key_once, MakePeerKey), 0);
    auto* self = static_cast<Peer*>(pthread_getspecific(peer_key));
    return self != nullptr &&
            static_cast<Monitor*>(handle)->owner.load(std::memory_order_relaxed) == self;
}
extern "C" int native_monitor_wait(void* handle, int64_t millis, int32_t nanos) noexcept {
    return static_cast<Monitor*>(handle)->Wait(CurrentPeer(), millis, nanos);
}
extern "C" int native_monitor_notify(void* handle, int all) noexcept {
    auto* monitor = static_cast<Monitor*>(handle);
    if (monitor->owner.load(std::memory_order_relaxed) != CurrentPeer()) return 2;
    if (all) art::monitor_wait_set::NotifyAll(monitor->waiting, monitor->waking);
    else art::monitor_wait_set::Notify(monitor->waiting, monitor->waking);
    return 0;
}
