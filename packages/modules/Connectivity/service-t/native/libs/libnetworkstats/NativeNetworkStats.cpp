/*
 * Copyright (C) 2026 The Android Open Source Project
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *      http://www.apache.org/licenses/LICENSE-2.0
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

#include <cstring>
#include <inttypes.h>
#include <memory>
#include <vector>
#include "netdbpf/BpfNetworkStats.h"
#include "netdbpf/NetworkTraceHandler.h"

// Original NetworkStatsService.nativeInitNetworkTracing entry. The existing shared owner
// retains its Perfetto data source and poller; neither is copied into the SystemServer host.
extern "C" void native_network_stats_init_network_tracing() {
    android::bpf::NetworkTraceHandler::InitPerfettoTracing();
}

// Replaces only NetworkStatsFactory's JNI row transport. Map selection, accounting,
// cleaning, logging and tracing remain in the original shared libnetworkstats algorithms.
struct NativeNetworkStatsRow {
    char iface[32];
    uint32_t uid;
    uint32_t set;
    uint32_t tag;
    int64_t rx_bytes;
    int64_t rx_packets;
    int64_t tx_bytes;
    int64_t tx_packets;
};

using Rows = std::vector<android::bpf::stats_line>;

// A successful result transfers one immutable temporary snapshot, not an open map or
// service authority. The caller must release it here, including on later conversion failure.
extern "C" int32_t native_network_stats_read(bool detail, void** output) {
    *output = nullptr;
    auto rows = std::make_unique<Rows>();
    const int result = detail ? android::bpf::parseBpfNetworkStatsDetail(rows.get())
                              : android::bpf::parseBpfNetworkStatsDev(rows.get());
    if (result < 0) return -1;  // Original JNI maps every negative parser result to -1.
    *output = rows.release();
    return 0;
}

extern "C" size_t native_network_stats_row_count(const void* snapshot) {
    return static_cast<const Rows*>(snapshot)->size();
}

// index is less than row_count(snapshot). Neither side exposes a C++ or Rust container ABI.
extern "C" void native_network_stats_get_row(const void* snapshot, size_t index,
                                              NativeNetworkStatsRow* output) {
    const auto& row = (*static_cast<const Rows*>(snapshot))[index];
    // Do not transport unused/uninitialized bytes beyond the original NUL terminator.
    std::memset(output->iface, 0, sizeof(output->iface));
    std::memcpy(output->iface, row.iface, std::strlen(row.iface) + 1);
    output->uid = row.uid;
    output->set = row.set;
    output->tag = row.tag;
    output->rx_bytes = row.rxBytes;
    output->rx_packets = row.rxPackets;
    output->tx_bytes = row.txBytes;
    output->tx_packets = row.txPackets;
}

extern "C" void native_network_stats_release(void* snapshot) {
    delete static_cast<Rows*>(snapshot);
}
