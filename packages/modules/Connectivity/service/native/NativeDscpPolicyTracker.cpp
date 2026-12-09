// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

/*
 * Android 14 DscpPolicyTracker's constructor-only BpfMap opens. The maps belong to the
 * tracker instance on the ConnectivityService handler thread while their FDs belong to the
 * original shared BpfMap cache; no policy rules are invented.
 */
#include <native_bpf_map/BorrowedBpfMap.h>

#include <cstdint>
#include <memory>

namespace {
constexpr const char* kIpv4Map =
        "/sys/fs/bpf/net_shared/map_dscpPolicy_ipv4_dscp_policies_map";
constexpr const char* kIpv6Map =
        "/sys/fs/bpf/net_shared/map_dscpPolicy_ipv6_dscp_policies_map";

// DscpPolicyValue.java's exact Struct field order, including its explicit three-byte tail pad.
struct __attribute__((packed)) DscpPolicyValue {
    uint8_t src46[16];
    uint8_t dst46[16];
    int32_t ifIndex;
    uint16_t srcPort;
    uint16_t dstPortStart;
    uint16_t dstPortEnd;
    uint8_t proto;
    int8_t dscp;
    uint8_t mask;
    uint8_t padding[3];
};
static_assert(sizeof(DscpPolicyValue) == 48);

struct TrackerMaps {
    android::bpf::BorrowedBpfMap<int32_t, DscpPolicyValue> ipv4;
    android::bpf::BorrowedBpfMap<int32_t, DscpPolicyValue> ipv6;
};
}

// Zero indicates the original successful constructor. A positive errno is the first map-open
// failure; the Java constructor catches only that ErrnoException and continues without a tracker.
extern "C" void* native_connectivity_dscp_tracker_new(int* error) {
    auto tracker = std::make_unique<TrackerMaps>();
    auto ipv4 = tracker->ipv4.init(kIpv4Map);
    if (!ipv4.ok()) {
        if (error) *error = ipv4.error().code();
        return nullptr;
    }
    auto ipv6 = tracker->ipv6.init(kIpv6Map);
    if (!ipv6.ok()) {
        if (error) *error = ipv6.error().code();
        return nullptr;
    }
    if (error) *error = 0;
    return tracker.release();
}

extern "C" void native_connectivity_dscp_tracker_delete(void* tracker) {
    delete static_cast<TrackerMaps*>(tracker);
}
