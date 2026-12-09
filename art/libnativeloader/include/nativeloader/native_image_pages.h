// Copyright 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
#pragma once

#include <android-base/logging.h>
#include <android-base/properties.h>
#include <android-base/unique_fd.h>
#include <fcntl.h>
#include <link.h>
#include <sys/mman.h>
#include <unistd.h>

#include <cstdint>
#include <string_view>

namespace android {

enum class ReadOnlyImagePages { Unchanged, Demand, DiscardMappings, DiscardFileCache };

inline ReadOnlyImagePages GetReadOnlyImagePages(
        ReadOnlyImagePages default_mode = ReadOnlyImagePages::DiscardMappings) {
#if defined(__ANDROID__) && defined(__x86_64__)
    return static_cast<ReadOnlyImagePages>(android::base::GetIntProperty(
            "ro.boot.native_image_readonly_advice", static_cast<int>(default_mode), 0, 3));
#else
    (void)default_mode;
    return ReadOnlyImagePages::Unchanged;
#endif
}

// Select a trusted resident platform image by its linked SONAME or validated load bias.
// The caller keeps its original linker reference throughout the call.
inline void AdviseNativeImagePages(std::string_view soname, uintptr_t load_bias, bool executable,
                                   ReadOnlyImagePages read_only, const char* cache_path = nullptr) {
#if defined(__ANDROID__) && defined(__x86_64__)
    if (!executable && read_only == ReadOnlyImagePages::Unchanged) return;
    android::base::unique_fd file;
    if (cache_path != nullptr && read_only == ReadOnlyImagePages::DiscardFileCache) {
        file.reset(open(cache_path, O_RDONLY | O_CLOEXEC));
        if (file.get() < 0) PLOG(WARNING) << "Opening native image for file advice: " << cache_path;
    }
    struct Request {
        std::string_view soname;
        uintptr_t load_bias;
        uintptr_t mask;
        bool executable;
        ReadOnlyImagePages read_only;
        int file;
    } request{soname, load_bias, static_cast<uintptr_t>(getpagesize() - 1), executable, read_only,
              file.get()};
    int found = dl_iterate_phdr([](dl_phdr_info* info, size_t, void* context) {
        const auto& advice = *static_cast<const Request*>(context);
        std::string_view name(info->dlpi_name);
        if (advice.load_bias != 0) {
            if (info->dlpi_addr != advice.load_bias) return 0;
        } else {
            const auto leaf = name.substr(name.find_last_of('/') + 1);
            if (leaf != advice.soname) return 0;
        }
        for (size_t i = 0; i < info->dlpi_phnum; ++i) {
            const auto& segment = info->dlpi_phdr[i];
            if (segment.p_type != PT_LOAD || segment.p_filesz == 0) continue;
            const bool read_only = segment.p_flags == PF_R &&
                    advice.read_only != ReadOnlyImagePages::Unchanged;
            if (!read_only && !(advice.executable && (segment.p_flags & PF_X))) continue;
            const uintptr_t address = info->dlpi_addr + segment.p_vaddr;
            // Only full file-backed pages in a PF_R load segment may be discarded.
            // x86_64 rejects text relocations, and RELRO remains in its PF_W load segment.
            const uintptr_t start = (address + (read_only ? advice.mask : 0)) & ~advice.mask;
            const uintptr_t end = (address + segment.p_filesz + (read_only ? 0 : advice.mask)) &
                    ~advice.mask;
            if (start >= end) continue;
            auto* mapping = reinterpret_cast<void*>(start);
            const size_t length = end - start;
            if (madvise(mapping, length, MADV_RANDOM) != 0) {
                PLOG(WARNING) << "MADV_RANDOM failed for " << name;
            }
            if (!read_only || advice.read_only == ReadOnlyImagePages::Demand) continue;
            if (madvise(mapping, length, MADV_DONTNEED) != 0) {
                PLOG(WARNING) << "MADV_DONTNEED failed for " << name;
                continue;
            }
            if (advice.file >= 0) {
                const int error = posix_fadvise(advice.file, segment.p_offset + start - address,
                                                length, POSIX_FADV_DONTNEED);
                if (error != 0) LOG(WARNING) << "File page advice failed for " << name << ": " << error;
            }
        }
        return 1;
    }, &request);
    if (!found) LOG(WARNING) << "Native image mapping not found for " << soname;
#else
    (void)soname;
    (void)load_bias;
    (void)executable;
    (void)read_only;
    (void)cache_path;
#endif
}

} // namespace android
