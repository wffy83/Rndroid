// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

/*
 * ClatCoordinator.Dependencies' three constructor-time pinned-map opens. The already mature
 * shared BpfMap cache owns the map FDs; no CLAT program or packet processing is reimplemented
 * here. Each Java getter catches its own ErrnoException and returns null, so
 * one caught open failure must not suppress a later open. An exception from the original
 * WTF report still escapes at its own getter and releases the incomplete holder.
 */
#define LOG_TAG "ClatCoordinator"
#include <native_bpf_map/BorrowedBpfMap.h>
#include <log/log.h>

#include <array>
#include <cstdint>
#include <new>
#include <string>

namespace {
struct ClatIngress6Key {
    int32_t iif;
    std::array<uint8_t, 16> pfx96;
    std::array<uint8_t, 16> local6;
};
struct ClatIngress6Value {
    int32_t oif;
    std::array<uint8_t, 4> local4;
};
struct ClatEgress4Key {
    int32_t iif;
    std::array<uint8_t, 4> local4;
};
struct ClatEgress4Value {
    int32_t oif;
    std::array<uint8_t, 16> local6;
    std::array<uint8_t, 16> pfx96;
    uint8_t oifIsEthernet;
    uint8_t padding[3];
};
struct CookieTagMapKey {
    int64_t socketCookie;
};
struct CookieTagMapValue {
    int32_t uid;
    uint32_t tag;
};

static_assert(sizeof(ClatIngress6Key) == 36);
static_assert(sizeof(ClatIngress6Value) == 8);
static_assert(sizeof(ClatEgress4Key) == 8);
static_assert(sizeof(ClatEgress4Value) == 40);
static_assert(sizeof(CookieTagMapKey) == 8);
static_assert(sizeof(CookieTagMapValue) == 8);

constexpr char kIngressPath[] = "/sys/fs/bpf/net_shared/map_clatd_clat_ingress6_map";
constexpr char kEgressPath[] = "/sys/fs/bpf/net_shared/map_clatd_clat_egress4_map";
constexpr char kCookiePath[] = "/sys/fs/bpf/netd_shared/map_netd_cookie_tag_map";

struct ClatCoordinatorMaps {
    android::bpf::BorrowedBpfMap<ClatIngress6Key, ClatIngress6Value> ingress;
    android::bpf::BorrowedBpfMap<ClatEgress4Key, ClatEgress4Value> egress;
    android::bpf::BorrowedBpfMap<CookieTagMapKey, CookieTagMapValue> cookie;
};
} // namespace

using ReportWtf = void* (*)(void*, const char*, size_t);

extern "C" void* native_connectivity_clat_maps_new(void* context, ReportWtf reportWtf,
                                                  void** ownedFailure) {
    *ownedFailure = nullptr;
    auto* maps = new (std::nothrow) ClatCoordinatorMaps();
    if (!maps) return nullptr;

    auto ingress = maps->ingress.init(kIngressPath);
    if (!ingress.ok()) {
        ALOGE("Cannot create ingress6 map: %s", ingress.error().message().c_str());
    }
    auto egress = maps->egress.init(kEgressPath);
    if (!egress.ok()) {
        ALOGE("Cannot create egress4 map: %s", egress.error().message().c_str());
    }
    auto cookie = maps->cookie.init(kCookiePath);
    if (!cookie.ok()) {
        const std::string message = "Cannot open cookie tag map: " + cookie.error().message();
        void* failure = reportWtf(context, message.data(), message.size());
        if (failure) {
            *ownedFailure = failure;
            delete maps;
            return nullptr;
        }
    }
    return maps;
}

extern "C" void native_connectivity_clat_maps_delete(void* maps) {
    delete static_cast<ClatCoordinatorMaps*>(maps);
}
