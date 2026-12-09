// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <statslog.h>
#include <cstddef>
#include <cstdint>
#include <string>
#include <vector>

struct ChainedTag {
    const uint8_t* data;
    size_t length;
};

// ABI-INTEROP: stats_write
extern "C" void native_battery_power_save_mode_state_changed(bool enabled) {
    (void)android::util::stats_write(android::util::BATTERY_SAVER_MODE_STATE_CHANGED,
            enabled ? android::util::BATTERY_SAVER_MODE_STATE_CHANGED__STATE__ON
                    : android::util::BATTERY_SAVER_MODE_STATE_CHANGED__STATE__OFF);
}

// ABI-INTEROP: stats_write
extern "C" void native_battery_kernel_wakeup_reported(const uint8_t* reason, size_t length,
        int64_t duration_us, int64_t elapsed_ms) {
    const std::string text(reinterpret_cast<const char*>(reason), length);
    (void)android::util::stats_write(android::util::KERNEL_WAKEUP_REPORTED,
            text.c_str(), duration_us, elapsed_ms);
}

// ABI-INTEROP: stats_write
extern "C" void native_battery_kernel_wakeup_attributed(int32_t type, int32_t subsystem,
        const int32_t* uids, size_t uid_count, int64_t elapsed_ms,
        const int32_t* proc_states, size_t state_count) {
    using namespace android::util;
    const int32_t stats_type = type == 1 ? KERNEL_WAKEUP_ATTRIBUTED__TYPE__TYPE_IRQ
            : type == 2 ? KERNEL_WAKEUP_ATTRIBUTED__TYPE__TYPE_ABNORMAL
                        : KERNEL_WAKEUP_ATTRIBUTED__TYPE__TYPE_UNKNOWN;
    int32_t reason = KERNEL_WAKEUP_ATTRIBUTED__REASON__UNKNOWN;
    switch (subsystem) {
        case 1: reason = KERNEL_WAKEUP_ATTRIBUTED__REASON__ALARM; break;
        case 2: reason = KERNEL_WAKEUP_ATTRIBUTED__REASON__WIFI; break;
        case 3: reason = KERNEL_WAKEUP_ATTRIBUTED__REASON__SOUND_TRIGGER; break;
        case 4: reason = KERNEL_WAKEUP_ATTRIBUTED__REASON__SENSOR; break;
        case 5: reason = KERNEL_WAKEUP_ATTRIBUTED__REASON__CELLULAR_DATA; break;
    }
    std::vector<int32_t> owned_uids;
    std::vector<int32_t> owned_states;
    if (uid_count != 0) owned_uids.assign(uids, uids + uid_count);
    if (state_count != 0) owned_states.assign(proc_states, proc_states + state_count);
    (void)stats_write(KERNEL_WAKEUP_ATTRIBUTED, stats_type, reason,
            owned_uids, elapsed_ms, owned_states);
}

// ABI-INTEROP: stats_write
extern "C" void native_battery_isolated_uid_removed(int32_t uid) {
    (void)android::util::stats_write(android::util::ISOLATED_UID_CHANGED, -1, uid,
                                   android::util::ISOLATED_UID_CHANGED__EVENT__REMOVED);
}

extern "C" void native_battery_uid_process_state_changed(int32_t uid, int32_t proto_state) {
    // BatteryStatsImpl.noteUidProcessStateLocked writes this atom before getUidStatsLocked.
    (void)android::util::stats_write(android::util::UID_PROCESS_STATE_CHANGED,
                                     uid, proto_state);
}

extern "C" void native_battery_wakelock_state_changed(int32_t uid,
                                                        const uint8_t* name,
                                                        size_t name_length,
                                                        int32_t level,
                                                        int32_t state,
                                                        int32_t process_state) {
    const std::string tag(reinterpret_cast<const char*>(name), name_length);
    (void)android::util::stats_write_non_chained(
            android::util::WAKELOCK_STATE_CHANGED, uid, nullptr,
            level,
            tag.c_str(), state, process_state);
}

extern "C" void native_battery_chained_wakelock_state_changed(
        const int32_t* uids, const ChainedTag* tags, size_t count,
        const uint8_t* name, size_t name_length, int32_t level, int32_t state,
        int32_t process_state) {
    // FrameworkStatsLog.write(WAKELOCK_STATE_CHANGED, wc.getUids(), wc.getTags(), ...)
    // consumes only the WorkChain's active prefix. Keep null tags distinct from empty tags.
    std::vector<std::string> owned_tags(count);
    std::vector<const char*> tag_views(count);
    for (size_t index = 0; index < count; ++index) {
        if (tags[index].data == nullptr) {
            tag_views[index] = nullptr;
        } else {
            owned_tags[index].assign(reinterpret_cast<const char*>(tags[index].data),
                                     tags[index].length);
            tag_views[index] = owned_tags[index].c_str();
        }
    }
    const std::string wake_name(reinterpret_cast<const char*>(name), name_length);
    (void)android::util::stats_write(
            android::util::WAKELOCK_STATE_CHANGED, uids, count, tag_views,
            level,
            wake_name.c_str(), state, process_state);
}
