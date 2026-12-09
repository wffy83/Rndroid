// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Native transport for the existing idmap2d AIDL. Lifecycle belongs to IdmapDaemon in Rust.
#include <android/os/IIdmap2.h>
#include <binder/IServiceManager.h>
#include <log/log.h>
#include <cstdio>
#include <memory>
#include <optional>
#include <string>
#include <vector>

using android::binder::Status;
using android::os::IIdmap2;
using android::sp;
namespace {
struct Death final : android::IBinder::DeathRecipient {
    void binderDied(const android::wp<android::IBinder>&) override {
        __android_log_buf_print(LOG_ID_SYSTEM, ANDROID_LOG_WARN, "OverlayManager", "service 'idmap' died");
    }
};
struct Connection {
    sp<IIdmap2> service;
    sp<android::IBinder> binder;
    sp<Death> death;
    ~Connection() { binder->unlinkToDeath(death); }
};
bool Report(const Status& status, char* error, size_t capacity) {
    if (status.isOk()) return true;
    if (error && capacity) std::snprintf(error, capacity, "%s", status.toString8().c_str());
    return false;
}
using StringReceiver = void (*)(void*, const char*);
}

extern "C" void* native_overlay_idmap_lookup(char* error, size_t capacity) {
    auto binder = android::defaultServiceManager()->checkService(android::String16("idmap"));
    if (!binder) return nullptr;
    auto death = sp<Death>::make();
    auto status = binder->linkToDeath(death);
    if (status != android::OK) {
        if (error && capacity) std::snprintf(error, capacity, "idmap linkToDeath: %d", status);
        return nullptr;
    }
    return new Connection{android::interface_cast<IIdmap2>(binder), binder, death};
}
extern "C" void native_overlay_idmap_release(void* raw) {
    delete static_cast<Connection*>(raw);
}
extern "C" bool native_overlay_idmap_verify(void* raw, const char* target, const char* overlay,
        const char* name, int32_t policies, bool enforce, int32_t user, bool* result,
        char* error, size_t capacity) {
    return Report(static_cast<Connection*>(raw)->service->verifyIdmap(
            target, overlay, name, policies, enforce, user, result), error, capacity);
}
extern "C" bool native_overlay_idmap_create(void* raw, const char* target, const char* overlay,
        const char* name, int32_t policies, bool enforce, int32_t user,
        StringReceiver receive, void* context, char* error, size_t capacity) {
    std::optional<std::string> result;
    if (!Report(static_cast<Connection*>(raw)->service->createIdmap(
            target, overlay, name, policies, enforce, user, &result), error, capacity)) return false;
    receive(context, result ? result->c_str() : nullptr);
    return true;
}
extern "C" bool native_overlay_idmap_path(void* raw, const char* overlay, int32_t user,
        StringReceiver receive, void* context, char* error, size_t capacity) {
    std::string result;
    if (!Report(static_cast<Connection*>(raw)->service->getIdmapPath(overlay, user, &result),
                error, capacity)) return false;
    receive(context, result.c_str());
    return true;
}
extern "C" bool native_overlay_idmap_remove(void* raw, const char* overlay, int32_t user,
        bool* result, char* error, size_t capacity) {
    return Report(static_cast<Connection*>(raw)->service->removeIdmap(overlay, user, result),
                  error, capacity);
}
extern "C" bool native_overlay_idmap_delete_fabricated(void* raw, const char* path,
        bool* result, char* error, size_t capacity) {
    return Report(static_cast<Connection*>(raw)->service->deleteFabricatedOverlay(path, result),
                  error, capacity);
}
extern "C" bool native_overlay_idmap_fabricated_paths(void* raw, StringReceiver receive,
        void* context, char* error, size_t capacity) {
    const auto service = static_cast<Connection*>(raw)->service;
    int32_t iterator = -1;
    if (!Report(service->acquireFabricatedOverlayIterator(&iterator), error, capacity)) return false;
    // Java's finally releases the iterator even after a failed page, ignoring a release failure.
    struct IteratorLease {
        sp<IIdmap2> service;
        int32_t id;
        ~IteratorLease() { if (id != -1) service->releaseFabricatedOverlayIterator(id); }
    } lease{service, iterator};
    for (;;) {
        std::vector<android::os::FabricatedOverlayInfo> page;
        if (!Report(service->nextFabricatedOverlayInfos(iterator, &page), error, capacity)) return false;
        if (page.empty()) return true;
        for (const auto& info : page) receive(context, info.path.c_str());
    }
}
