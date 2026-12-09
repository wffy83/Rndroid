// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

/*
 * Android 14 BpfNetMaps.ensureInitialized's narrow Native entry. The original TrafficController
 * remains the mature C++ owner. Java BpfMap setup immediately preceding native_init reaches
 * the one original process-wide BpfMap FD cache rather than opening separate C++ map FDs.
 */
#include "TrafficController.h"

#include <native_bpf_map/BorrowedBpfMap.h>
#include <netd.h>
#include <private/android_filesystem_config.h>
#include <log/log.h>
#include <unistd.h>
#include <algorithm>
#include <cstdlib>
#include <mutex>
#include <unordered_set>
#include <vector>

namespace {
std::mutex gInitLock;
// BpfNetMaps.java's sUidOwnerMap and sUidRulesConfigBpfMapLock are distinct monitors.
std::recursive_mutex gUidOwnerLock;
std::mutex gUidRulesConfigLock;
std::mutex gCurrentStatsMapConfigLock;
bool gInitialized = false;
bool gStartSkDestroyListener = false;
android::bpf::BorrowedBpfMap<uint32_t, uint32_t> gConfigurationMap;
android::bpf::BorrowedBpfMap<uint32_t, UidOwnerValue> gUidOwnerMap;
android::bpf::BorrowedBpfMap<uint32_t, uint8_t> gUidPermissionMap;
android::bpf::BorrowedBpfMap<uint64_t, UidTagValue> gCookieTagMap;
android::net::TrafficController gTrafficController;
}

namespace {
int negErrno(const android::base::Result<void>& result) {
    return result.ok() ? 0 : -result.error().code();
}

int matchForChain(int chain, uint32_t* match, bool* allowlist) {
    switch (chain) {
        case 1: *match = DOZABLE_MATCH; *allowlist = true; return 0;
        case 2: *match = STANDBY_MATCH; *allowlist = false; return 0;
        case 3: *match = POWERSAVE_MATCH; *allowlist = true; return 0;
        case 4: *match = RESTRICTED_MATCH; *allowlist = true; return 0;
        case 5: *match = LOW_POWER_STANDBY_MATCH; *allowlist = true; return 0;
        case 7: *match = OEM_DENY_1_MATCH; *allowlist = false; return 0;
        case 8: *match = OEM_DENY_2_MATCH; *allowlist = false; return 0;
        case 9: *match = OEM_DENY_3_MATCH; *allowlist = false; return 0;
        default: return -EINVAL;
    }
}

// Caller owns gUidOwnerLock. Preserve the iif field unless the IIF rule itself changes.
int changeUidRule(uint32_t uid, uint32_t match, bool add) {
    const auto old = gUidOwnerMap.readValue(uid);
    if (!old.ok() && old.error().code() != ENOENT) return -old.error().code();
    if (!add && !old.ok()) return -ENOENT;
    UidOwnerValue value = old.ok() ? old.value() : UidOwnerValue{0, 0};
    if (add) value.rule |= match;
    else value.rule &= ~match;
    if (!add && value.rule == 0) return negErrno(gUidOwnerMap.deleteValue(uid));
    return negErrno(gUidOwnerMap.writeValue(uid, value, BPF_ANY));
}
}

// API-34 BpfNetMaps Java-map branch. The same pinned maps opened by ensureInitialized are
// operated on here; no second map or process-local policy table is constructed.
extern "C" int native_connectivity_bpf_change_uid_metered(int uid, bool allowlist, bool add) {
    std::lock_guard guard(gUidOwnerLock);
    return changeUidRule(static_cast<uint32_t>(uid),
                         allowlist ? HAPPY_BOX_MATCH : PENALTY_BOX_MATCH, add);
}

extern "C" int native_connectivity_bpf_set_child_chain(int chain, bool enable) {
    uint32_t match = 0;
    bool allowlist = false;
    const int valid = matchForChain(chain, &match, &allowlist);
    if (valid != 0) return valid;
    std::lock_guard guard(gUidRulesConfigLock);
    const auto old = gConfigurationMap.readValue(uint32_t{UID_RULES_CONFIGURATION_KEY});
    if (!old.ok()) return -old.error().code();
    const uint32_t next = enable ? old.value() | match : old.value() & ~match;
    return negErrno(gConfigurationMap.writeValue(uint32_t{UID_RULES_CONFIGURATION_KEY}, next,
                                                  BPF_ANY));
}

extern "C" int native_connectivity_bpf_set_uid_rule(int chain, int uid, int rule) {
    uint32_t match = 0;
    bool allowlist = false;
    const int valid = matchForChain(chain, &match, &allowlist);
    if (valid != 0) return valid;
    const bool add = (rule == 1 && allowlist) || (rule == 2 && !allowlist);
    std::lock_guard guard(gUidOwnerLock);
    return changeUidRule(static_cast<uint32_t>(uid), match, add);
}

extern "C" int native_connectivity_bpf_replace_uid_chain(int chain,
        const int* uids, size_t length, void* context, bool (*reportMissing)(void*)) {
    uint32_t match = 0;
    bool allowlist = false;
    const int valid = matchForChain(chain, &match, &allowlist);
    if (valid != 0) return valid;
    std::unordered_set<uint32_t> requested;
    requested.reserve(length);
    for (size_t index = 0; index < length; ++index) {
        requested.insert(static_cast<uint32_t>(uids[index]));
    }
    std::vector<int32_t> remove;
    std::lock_guard guard(gUidOwnerLock);
    const auto& ownerMap = static_cast<const android::bpf::BorrowedBpfMap<uint32_t, UidOwnerValue>&>(
            gUidOwnerMap);
    auto scanned = ownerMap.iterateWithValue([&](const uint32_t& uid,
            const UidOwnerValue* value,
            const android::bpf::BorrowedBpfMap<uint32_t, UidOwnerValue>&)
            -> android::base::Result<void> {
        if (value == nullptr) {
            // Java Log.wtf runs under this same recursive map monitor. The platform caller
            // retains RuntimeInit/Throwable; no copy of that owner belongs in this APEX.
            // ECANCELED stops iteration only; the caller returns the original logging failure.
            if (!reportMissing(context)) return android::base::Error(ECANCELED);
        } else if (requested.find(uid) == requested.end() && (value->rule & match) != 0) {
            remove.push_back(static_cast<int32_t>(uid));
        }
        return {};
    });
    if (!scanned.ok()) return -scanned.error().code();
    // Original ArraySet<Integer> uses signed Integer hash order, not BPF key iteration order.
    std::sort(remove.begin(), remove.end());
    remove.erase(std::unique(remove.begin(), remove.end()), remove.end());
    for (const int32_t uid : remove) {
        const int result = changeUidRule(uid, match, false);
        if (result != 0) return result;
    }
    for (size_t index = 0; index < length; ++index) {
        const int result = changeUidRule(static_cast<uint32_t>(uids[index]), match, true);
        if (result != 0) return result;
    }
    return 0;
}

// API-34 BpfNetMaps.swapActiveStatsMap's Java-map branch. Do not call the legacy
// TrafficController swap: its monitor and map owner are distinct from this Java branch.
extern "C" int native_connectivity_bpf_swap_active_stats_map(int* stage) {
    {
        std::lock_guard guard(gCurrentStatsMapConfigLock);
        const auto old = gConfigurationMap.readValue(uint32_t{CURRENT_STATS_MAP_CONFIGURATION_KEY});
        if (!old.ok()) {
            if (stage) *stage = 1;
            return -old.error().code();
        }
        // BpfNetMaps.STATS_SELECT_MAP_A/B are 0/1 in this Java-map branch.
        const uint32_t next = old.value() == 0 ? 1 : 0;
        const auto write = gConfigurationMap.writeValue(
                uint32_t{CURRENT_STATS_MAP_CONFIGURATION_KEY}, next, BPF_ANY);
        if (!write.ok()) {
            if (stage) *stage = 2;
            return -write.error().code();
        }
    }
    // Java releases sCurrentStatsMapConfigLock before synchronizeKernelRCU(). A failed RCU
    // does not roll back the already-swapped map selector.
    const int status = android::bpf::synchronizeKernelRCU();
    if (status != 0 && stage) *stage = 3;
    return status;
}

// BpfNetMaps.setNetPermForUids on API 34: every ErrnoException is caught and logged separately,
// so a failed UID does not prevent later UID updates. The callback reports that caught errno to
// the original BpfNetMaps logging owner instead of changing the method's exception behavior.
extern "C" void native_connectivity_bpf_set_net_perm_for_uids(int permission,
        const int32_t* uids, size_t length, void* context,
        void (*reportFailure)(void*, int32_t, int)) {
    for (size_t index = 0; index < length; ++index) {
        const int32_t uid = uids[index];
        const auto result = (permission == -1 || permission == 4)
                ? gUidPermissionMap.deleteValue(static_cast<uint32_t>(uid))
                : gUidPermissionMap.writeValue(static_cast<uint32_t>(uid),
                        static_cast<uint8_t>(permission), BPF_ANY);
        if (!result.ok()) reportFailure(context, uid, result.error().code());
    }
}

// StatsManager.NETWORK_BPF_MAP_INFO uses three separate forEach calls over these very maps.
// Iteration can restart after concurrent deletion; count distinct keys, not callback visits.
extern "C" int native_connectivity_bpf_map_info_counts(int32_t* cookie,
        int32_t* owner, int32_t* permission) {
    if (cookie == nullptr || owner == nullptr || permission == nullptr) return -EINVAL;
    std::unordered_set<uint64_t> cookieKeys;
    const auto& cookieMap = static_cast<const android::bpf::BorrowedBpfMap<uint64_t,
            UidTagValue>&>(gCookieTagMap);
    const auto cookies = cookieMap.iterateWithValue([&](const uint64_t& key,
            const UidTagValue*, const auto&) -> android::base::Result<void> {
        cookieKeys.insert(key);
        return {};
    });
    if (!cookies.ok()) return -cookies.error().code();
    *cookie = static_cast<int32_t>(cookieKeys.size());

    std::unordered_set<uint32_t> ownerKeys;
    const auto& ownerMap = static_cast<const android::bpf::BorrowedBpfMap<uint32_t,
            UidOwnerValue>&>(gUidOwnerMap);
    const auto owners = ownerMap.iterateWithValue([&](const uint32_t& key,
            const UidOwnerValue*, const auto&) -> android::base::Result<void> {
        ownerKeys.insert(key);
        return {};
    });
    if (!owners.ok()) return -owners.error().code();
    *owner = static_cast<int32_t>(ownerKeys.size());

    std::unordered_set<uint32_t> permissionKeys;
    const auto& permissionMap = static_cast<const android::bpf::BorrowedBpfMap<uint32_t,
            uint8_t>&>(gUidPermissionMap);
    const auto permissions = permissionMap.iterateWithValue([&](const uint32_t& key,
            const uint8_t*, const auto&) -> android::base::Result<void> {
        permissionKeys.insert(key);
        return {};
    });
    if (!permissions.ok()) return -permissions.error().code();
    *permission = static_cast<int32_t>(permissionKeys.size());
    return 0;
}

extern "C" bool native_connectivity_bpf_is_sk_destroy_listener_running() {
    // BpfNetMaps returns !sEnableJavaBpfMap, not a probe of a separate listener object.
    std::lock_guard lock(gInitLock);
    return gStartSkDestroyListener;
}

// Stage is the first original Java operation that failed: open config; write rules; write stats;
// open owner; clear owner; open permission; open cookie; TrafficController.native_init.
extern "C" int native_connectivity_bpf_net_maps_init(bool startSkDestroyListener, int* stage) {
    std::lock_guard lock(gInitLock);
    if (gInitialized) return 0;
    auto fail = [stage](int step, int code) {
        if (stage) *stage = step;
        return code > 0 ? -code : code;
    };

    if (!gConfigurationMap.isValid()) {
        auto result = gConfigurationMap.init(CONFIGURATION_MAP_PATH);
        if (!result.ok()) return fail(1, result.error().code());
    }
    {
        auto result = gConfigurationMap.writeValue(uint32_t{UID_RULES_CONFIGURATION_KEY},
                                                   uint32_t{0}, BPF_ANY);
        if (!result.ok()) return fail(2, result.error().code());
    }
    {
        auto result = gConfigurationMap.writeValue(uint32_t{CURRENT_STATS_MAP_CONFIGURATION_KEY},
                                                   uint32_t{0}, BPF_ANY);
        if (!result.ok()) return fail(3, result.error().code());
    }
    if (!gUidOwnerMap.isValid()) {
        auto result = gUidOwnerMap.init(UID_OWNER_MAP_PATH);
        if (!result.ok()) return fail(4, result.error().code());
    }
    {
        auto result = gUidOwnerMap.clear();
        if (!result.ok()) return fail(5, result.error().code());
    }
    if (!gUidPermissionMap.isValid()) {
        auto result = gUidPermissionMap.init(UID_PERMISSION_MAP_PATH);
        if (!result.ok()) return fail(6, result.error().code());
    }
    if (!gCookieTagMap.isValid()) {
        auto result = gCookieTagMap.init(COOKIE_TAG_MAP_PATH);
        if (!result.ok()) return fail(7, result.error().code());
    }

    const auto status = gTrafficController.start(startSkDestroyListener);
    if (!android::netdutils::isOk(status)) {
        ALOGE("BpfNetMaps native init failed, error code = %d, uid = %d",
              status.code(), getuid());
        if (getuid() == AID_SYSTEM || getuid() == AID_NETWORK_STACK) abort();
        // The original JNI native_init logs and returns for other UIDs; Java still marks
        // sInitialized true. Do not turn that non-system path into a constructor failure.
    }
    gStartSkDestroyListener = startSkDestroyListener;
    gInitialized = true;
    return 0;
}
