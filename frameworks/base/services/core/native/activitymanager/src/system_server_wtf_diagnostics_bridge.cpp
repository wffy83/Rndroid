// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <log/log_event_list.h>

#include <cstddef>
#include <cstdint>
#include <string>

namespace {

constexpr int32_t kAmWtfTag = 30040;
constexpr char kSystemServerProcess[] = "system_server";

struct NativeStringSlice {
    const uint8_t* data;
    size_t len;
};

std::string copyString(NativeStringSlice value) {
    if (value.len == 0) {
        return {};
    }
    return std::string(reinterpret_cast<const char*>(value.data), value.len);
}

} // namespace

// ABI-INTEROP: EventLogHelper::writeEventArray
extern "C" void native_activity_manager_write_system_server_wtf(int32_t user_id,
                                                                int32_t calling_pid,
                                                                NativeStringSlice tag,
                                                                NativeStringSlice message,
                                                                int32_t /*calling_uid*/) {
    const std::string tag_string = copyString(tag);
    const std::string message_string = copyString(message);

    android_log_event_list event(kAmWtfTag);
    // EventLogHelper.writeEventArray renders each null element as the literal "NULL".
    event << user_id << calling_pid << kSystemServerProcess << -1;
    event << (tag.data == nullptr ? "NULL" : tag_string.c_str());
    event << (message.data == nullptr ? "NULL" : message_string.c_str());
    event.write(LOG_ID_EVENTS);

}
