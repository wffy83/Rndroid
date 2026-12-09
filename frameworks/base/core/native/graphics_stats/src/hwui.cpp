// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Original GraphicsStatsService JNI boundaries, now called by the same
// Framework-owned Native service. HWUI's mature ProfileData/protobuf/file/stat
// implementation and libstats puller stay unchanged.
#undef LOG_TAG
#define LOG_TAG "GraphicsStatsService"
#include <service/GraphicsStatsService.h>
#include <ProfileData.h>
#include <log/log.h>
#include <stats_pull_atom_callback.h>
#include <statslog_hwui.h>
#include <atomic>
#include <cstring>
#include <memory>
#include <string>
using android::uirenderer::GraphicsStatsService;
using android::uirenderer::ProfileData;
namespace {
using Pull = bool (*)(const void*, bool, void*);
using Release = void (*)(const void*);
struct GlobalService {
    const void* const object;
    const Pull pull;
    const Release release;
    ~GlobalService() { release(object); }
};
// The original gGraphicsStatsServiceObject global reference. A callback's
// local shared reference is solely the Native counterpart of its live JNI
// receiver; concurrent nativeDestructor cannot retire it mid-invocation.
std::shared_ptr<GlobalService> service;
AStatsManager_PullAtomCallbackReturn pull(int32_t, AStatsEventList* data, void*) {
    auto current = std::atomic_load(&service);
    if (!current) {
        ALOGE("Failed to get graphicsstats service");
        return AStatsManager_PULL_SKIP;
    }
    for (bool lastFullDay : {true, false}) {
        if (!current->pull(current->object, lastFullDay, data)) {
            // Rust has described and cleared the same original Throwable.
            ALOGE("Failed to invoke graphicsstats service");
            return AStatsManager_PULL_SKIP;
        }
    }
    return AStatsManager_PULL_SUCCESS;
}
std::string text(const char* value, size_t size) {
    LOG_ALWAYS_FATAL_IF(!value || size == 0, "Failed to get path chars");
    return std::string(value, size);
}
void data(ProfileData* out, const uint8_t* value, size_t size) {
    LOG_ALWAYS_FATAL_IF(size != sizeof(ProfileData) || !value,
                        "Buffer size %zu doesn't match expected %zu!", size, sizeof(ProfileData));
    // Original byte[] payload, placed in correctly aligned native storage.
    // This does not recalculate, merge, reset or cache any graphics statistic.
    std::memcpy(static_cast<void*>(out), value, size);
}
}
// ABI-INTEROP: getAshmemSize
extern "C" __attribute__((visibility("default"))) int32_t native_graphics_stats_ashmem_size() { return sizeof(ProfileData); }
// ABI-INTEROP: nativeInit
extern "C" __attribute__((visibility("default"))) void native_graphics_stats_init(
        const void* object, Pull callback, Release release) {
    auto current = std::shared_ptr<GlobalService>(new GlobalService{object, callback, release});
    std::atomic_store(&service, std::move(current));
    auto* metadata = AStatsManager_PullAtomMetadata_obtain();
    AStatsManager_PullAtomMetadata_setCoolDownMillis(metadata, 10);
    AStatsManager_PullAtomMetadata_setTimeoutMillis(metadata, 2000);
    AStatsManager_setPullAtomCallback(android::uirenderer::stats::GRAPHICS_STATS, metadata, &pull,
                                     nullptr);
    AStatsManager_PullAtomMetadata_release(metadata);
}
// ABI-INTEROP: nativeDestructor
extern "C" __attribute__((visibility("default"))) void native_graphics_stats_destroy() {
    AStatsManager_clearPullAtomCallback(android::uirenderer::stats::GRAPHICS_STATS);
    std::atomic_store(&service, std::shared_ptr<GlobalService>{});
}
// ABI-INTEROP: saveBuffer
extern "C" __attribute__((visibility("default"))) void native_graphics_stats_save(const char* path, size_t pathSize,
    const char* package, size_t packageSize, int64_t version, int64_t start, int64_t end,
    const uint8_t* bytes, size_t length) {
    ProfileData profile;
    data(&profile, bytes, length);
    GraphicsStatsService::saveBuffer(text(path, pathSize), text(package, packageSize),
                                    version, start, end, &profile);
}
// ABI-INTEROP: createDump
extern "C" __attribute__((visibility("default"))) void* native_graphics_stats_dump_create(int32_t fd, bool proto) {
    return GraphicsStatsService::createDump(fd, proto ? GraphicsStatsService::DumpType::Protobuf
                                                    : GraphicsStatsService::DumpType::Text);
}
// ABI-INTEROP: addToDump
extern "C" __attribute__((visibility("default"))) void native_graphics_stats_dump_buffer(void* dump, const char* path, size_t pathSize,
    const char* package, size_t packageSize, int64_t version, int64_t start, int64_t end,
    const uint8_t* bytes, size_t length) {
    LOG_ALWAYS_FATAL_IF(!dump, "null passed for dump pointer");
    ProfileData profile;
    data(&profile, bytes, length);
    GraphicsStatsService::addToDump(static_cast<GraphicsStatsService::Dump*>(dump),
        path ? text(path, pathSize) : std::string{}, text(package, packageSize),
        version, start, end, &profile);
}
// ABI-INTEROP: addToDump
extern "C" __attribute__((visibility("default"))) void native_graphics_stats_dump_file(void* dump, const char* path, size_t size) {
    GraphicsStatsService::addToDump(static_cast<GraphicsStatsService::Dump*>(dump), text(path, size));
}
// ABI-INTEROP: finishDumpInMemory
extern "C" __attribute__((visibility("default"))) void native_graphics_stats_dump_finish_memory(void* dump, void* pulledData, bool lastFullDay) {
    GraphicsStatsService::finishDumpInMemory(static_cast<GraphicsStatsService::Dump*>(dump),
                                           static_cast<AStatsEventList*>(pulledData), lastFullDay);
}
