// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Native counterpart of android_util_Binder.cpp's proxy death-recipient bridge.
// Binder transport, proxy identity and obituary dispatch remain owned by libbinder.
#define LOG_TAG "JavaBinder"
#include <android/binder_libbinder.h>
#include <binder/IBinder.h>
#include <binder/BpBinder.h>
#include <binder/Status.h>
#include <log/log.h>
#include <utils/Errors.h>
#include <cerrno>
#include <memory>
#include <mutex>
#include <vector>

namespace {
using namespace android;
struct Callback {
    void* context;
    void (*invoke)(void*, AIBinder*); // transfers one owned AIBinder reference, or null
    void (*destroy)(void*);
    ~Callback() { destroy(context); }
};
// One original JavaDeathRecipient strong global-reference lease. This is part
// of the existing per-Binder registration, not a second owner or registration
// map. The creating Rust owner supplies its same enclosing allocation.
struct RegistrationRoot {
    const void* object;
    void (*release)(const void*);
    RegistrationRoot(const void* value, void (*retain)(const void*), void (*destroy)(const void*))
        : object(value), release(destroy) { retain(object); }
    ~RegistrationRoot() { release(object); }
};
struct Recipient;
struct RecipientList {
    std::mutex mutex;
    std::vector<sp<Recipient>> entries;
    ~RecipientList();
    void remove(const sp<Recipient>& recipient);
};

struct Recipient final : IBinder::DeathRecipient {
    std::shared_ptr<Callback> strong;
    std::weak_ptr<Callback> weak;
    std::weak_ptr<RecipientList> list;
    std::shared_ptr<RegistrationRoot> registrationRoot;
    Recipient(std::shared_ptr<Callback> callback, std::shared_ptr<RecipientList> owner,
              std::shared_ptr<RegistrationRoot> root)
        : strong(std::move(callback)), list(owner), registrationRoot(std::move(root)) {}
    ~Recipient() override {
        // Foreign closure release returns before its supplying enclosing root
        // can release the last code/source lease.
        strong.reset();
        registrationRoot.reset();
    }

    void binderDied(const wp<IBinder>& who) override {
        const auto owner = list.lock();
        std::shared_ptr<RegistrationRoot> root;
        std::shared_ptr<Callback> callback;
        if (owner) {
            std::lock_guard guard(owner->mutex);
            callback = strong;
            root = registrationRoot;
        } else {
            callback = strong;
            root = registrationRoot;
        }
        if (!callback) return;
        callback->invoke(callback->context, AIBinder_fromPlatformBinder(who.promote()));
        // The local reference keeps callback destruction outside the list monitor.
        if (owner) {
            std::lock_guard guard(owner->mutex);
            weak = strong;
            strong.reset();
            // The local copy prevents last-root destruction under the list
            // monitor and retains the whole owner through callback return.
            registrationRoot.reset();
        }
    }
    bool matches(const std::shared_ptr<Callback>& callback) const {
        return (strong ? strong : weak.lock()) == callback;
    }
};

RecipientList::~RecipientList() {
    for (const auto& recipient : entries) {
        if (recipient->strong) {
            ALOGW("BinderProxy is being destroyed without unlinkToDeath; releasing death recipient");
        }
    }
}
void RecipientList::remove(const sp<Recipient>& recipient) {
    std::lock_guard guard(mutex);
    for (auto it = entries.begin(); it != entries.end(); ++it) {
        if (*it == recipient) { entries.erase(it); return; }
    }
}

// One key in this shared DSO, never one key/list per Rust client image. No global Binder map.
const char kRecipientListKey = 0;
void destroyList(const void*, void* object, void*) {
    delete static_cast<std::shared_ptr<RecipientList>*>(object);
}
std::shared_ptr<RecipientList> getList(const sp<IBinder>& binder) {
    auto* existing = static_cast<std::shared_ptr<RecipientList>*>(
        binder->findObject(&kRecipientListKey));
    if (existing) return *existing;
    auto candidate = std::make_unique<std::shared_ptr<RecipientList>>(
        std::make_shared<RecipientList>());
    existing = static_cast<std::shared_ptr<RecipientList>*>(binder->attachObject(
        &kRecipientListKey, candidate.get(), nullptr, destroyList));
    if (existing) return *existing;
    return *candidate.release();
}
} // namespace

extern "C" void* native_binder_death_recipient_create(
        void* context, void (*invoke)(void*, AIBinder*), void (*destroy)(void*)) {
    return new std::shared_ptr<Callback>(new Callback{context, invoke, destroy});
}

extern "C" void native_binder_death_log_failure() {
    ALOGW("Failed trying to log exception, msg='*** Uncaught exception returned from death notification!'\n");
}

extern "C" [[noreturn]] void native_binder_death_fatal(const uint8_t* description, size_t length) {
    LOG_ALWAYS_FATAL("java.lang.Error thrown during binder transaction: %.*s",
                     static_cast<int>(length), reinterpret_cast<const char*>(description));
    __builtin_unreachable();
}

// Same identity used by AIBinder_lt/SpIBinder equality. The caller must retain the Binder
// for as long as this key is stored; this is neither an allocated capability nor a wire ID.
extern "C" uint64_t native_binder_object_identity(AIBinder* target) {
    static_assert(alignof(android::IBinder) >= 2, "canonical Binder identity uses an aligned object");
    const auto binder = AIBinder_toPlatformBinder(target);
    LOG_ALWAYS_FATAL_IF(!binder, "Identity requires a retained Binder");
    return reinterpret_cast<uintptr_t>(binder.get());
}
extern "C" int32_t native_binder_object_identity_hash_code(AIBinder* target) {
    const auto binder = AIBinder_toPlatformBinder(target);
    LOG_ALWAYS_FATAL_IF(!binder, "Identity hash requires a retained Binder");
    // Object's VM hash-generation/storage mechanism is not an Android ABI. Derive a
    // stable hash from the same mature identity as SpIBinder equality, not the address
    // of an AIBinder view. This shared implementation needs no per-owner cache, global
    // registry, entropy service or extra Binder reference. Collisions remain legal.
    uint64_t value = reinterpret_cast<uintptr_t>(binder.get());
    value ^= value >> 33;
    value *= UINT64_C(0xff51afd7ed558ccd);
    value ^= value >> 33;
    value *= UINT64_C(0xc4ceb9fe1a85ec53);
    value ^= value >> 33;
    const int32_t hash = static_cast<int32_t>(value & 0x7fffffffU);
    return hash == 0 ? 1 : hash;
}
extern "C" void native_binder_death_recipient_release(void* handle) {
    // Original recipient destruction does not forcibly unlink other live registrations.
    delete static_cast<std::shared_ptr<Callback>*>(handle);
}
extern "C" int32_t native_binder_death_link(AIBinder* target, const void* handle,
        const void* root, void (*retainRoot)(const void*), void (*releaseRoot)(const void*)) {
    const auto binder = AIBinder_toPlatformBinder(target);
    if (!binder || !handle) return android::UNEXPECTED_NULL;
    if (binder->localBinder()) return android::OK;
    if (root && (!retainRoot || !releaseRoot)) return android::UNEXPECTED_NULL;
    const auto list = getList(binder);
    std::shared_ptr<RegistrationRoot> registrationRoot;
    if (root) registrationRoot = std::make_shared<RegistrationRoot>(root, retainRoot, releaseRoot);
    const auto recipient = android::sp<Recipient>::make(
        *static_cast<const std::shared_ptr<Callback>*>(handle), list, std::move(registrationRoot));
    {
        std::lock_guard guard(list->mutex);
        list->entries.push_back(recipient);
    }
    const auto status = binder->linkToDeath(recipient, nullptr, 0);
    if (status != android::OK) list->remove(recipient);
    return status;
}
extern "C" int32_t native_binder_death_unlink(AIBinder* target, const void* handle) {
    const auto binder = AIBinder_toPlatformBinder(target);
    if (!binder || !handle) return android::UNEXPECTED_NULL;
    if (binder->localBinder()) return 1; // Binder.java's local unlinkToDeath returns true.
    const auto list = getList(binder);
    android::sp<Recipient> recipient;
    {
        std::lock_guard guard(list->mutex);
        for (const auto& item : list->entries) {
            if (item->matches(*static_cast<const std::shared_ptr<Callback>*>(handle))) {
                recipient = item;
                break; // Original DeathRecipientList.find is FIFO, not NDK reverse-cookie lookup.
            }
        }
    }
    if (!recipient) return android::NAME_NOT_FOUND;
    android::wp<android::IBinder::DeathRecipient> removed;
    const auto status = binder->unlinkToDeath(recipient, nullptr, 0, &removed);
    if (status == android::OK && removed != nullptr) {
        list->remove(recipient);
        // This is the exact JavaDeathRecipient.clearReference producer fact.
        // DEAD_OBJECT also returns true to Java, but keeps the registered root
        // until obituary dispatch has captured and returned from its callback.
        return 2;
    }
    if (status == android::OK || status == android::DEAD_OBJECT) return 1;
    return status;
}

// Final owner retirement of this SAME original registration. This is not
// Binder.unlinkToDeath's public exception boundary: explicit release still uses that path.
// BpBinder.cpp unlinkToDeath returns only NO_ERROR (removed), DEAD_OBJECT (obituary already
// selected), or NAME_NOT_FOUND (already absent) for this build's enabled kernel/RPC transport.
// Disarm and remove our own recipient in every case. An already selected callback/root has
// independent local leases in Recipient::binderDied; their release remains outside this lock.
// ABI-INTEROP: BpBinder::unlinkToDeath
extern "C" void native_binder_death_retire(AIBinder* target, const void* handle) {
    const auto binder = AIBinder_toPlatformBinder(target);
    if (!binder || !handle || binder->localBinder()) return;
    auto* holder = static_cast<std::shared_ptr<RecipientList>*>(binder->findObject(&kRecipientListKey));
    if (!holder) return; // No original registration ever existed; do not allocate a new list.
    const auto list = *holder;
    const auto callback = *static_cast<const std::shared_ptr<Callback>*>(handle);
    for (;;) {
        android::sp<Recipient> recipient;
        {
            std::lock_guard guard(list->mutex);
            for (const auto& entry : list->entries) {
                if (entry->matches(callback)) { recipient = entry; break; }
            }
        }
        if (!recipient) return;
        // Same mature proxy/obituary removal; no Rust CF or Java error is manufactured here.
        binder->unlinkToDeath(recipient, nullptr, 0, nullptr);
        std::shared_ptr<Callback> retiredCallback;
        std::shared_ptr<RegistrationRoot> retiredRoot;
        {
            std::lock_guard guard(list->mutex);
            retiredCallback = std::move(recipient->strong);
            recipient->weak.reset();
            retiredRoot = std::move(recipient->registrationRoot);
            for (auto it = list->entries.begin(); it != list->entries.end(); ++it) {
                if (*it == recipient) { list->entries.erase(it); break; }
            }
        }
        // Foreign destructor returns before its enclosing root retires. Neither runs under
        // RecipientList's data mutex, and a selected obituary keeps its own independent copies.
        retiredCallback.reset();
        retiredRoot.reset();
    }
}

// signalExceptionForError(..., canThrowRemoteException=true), for linkToDeath failures.
// Only these unchecked exceptions have Parcel.writeException encodings. All other uncaught
// failures leave JavaBBinder.onTransact with UNKNOWN_TRANSACTION, not IllegalStateException.
extern "C" int32_t native_binder_death_link_exception_code(int32_t status) {
    using namespace android;
    using android::binder::Status;
    switch (status) {
        case INVALID_OPERATION: return Status::EX_UNSUPPORTED_OPERATION;
        case BAD_VALUE: case BAD_TYPE: return Status::EX_ILLEGAL_ARGUMENT;
        case PERMISSION_DENIED: return Status::EX_SECURITY;
        case UNEXPECTED_NULL: return Status::EX_NULL_POINTER;
        default: return 0;
    }
}

extern "C" bool native_binder_death_link_remote_failure(int32_t status) {
    using namespace android;
    switch (status) {
        case OK: case UNKNOWN_ERROR: case NO_MEMORY: case INVALID_OPERATION:
        case BAD_VALUE: case BAD_INDEX: case BAD_TYPE: case NAME_NOT_FOUND:
        case PERMISSION_DENIED: case NOT_ENOUGH_DATA: case NO_INIT: case ALREADY_EXISTS:
        case UNKNOWN_TRANSACTION: case FDS_NOT_ALLOWED: case UNEXPECTED_NULL:
        case -EBADF: case -ENFILE: case -EMFILE: case -EFBIG: case -ENOSPC:
        case -ESPIPE: case -EROFS: case -EMLINK:
            return false;
        default: return true;
    }
}

extern "C" void native_binder_death_unlink_message(int32_t status, void* context,
        void (*accept)(void*, const uint8_t*, size_t)) {
    const auto message = std::string("Death link does not exist (")
        + android::statusToString(status) + ")";
    accept(context, reinterpret_cast<const uint8_t*>(message.data()), message.size());
}
