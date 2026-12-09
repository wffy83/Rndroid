// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <statslog.h>

#include <cstddef>
#include <cstdint>
#include <string>

namespace {

void AppendVarint(std::string* output, size_t value) {
    while (value >= 0x80) {
        output->push_back(static_cast<char>((value & 0x7f) | 0x80));
        value >>= 7;
    }
    output->push_back(static_cast<char>(value));
}

} // namespace

extern "C" void native_cross_profile_apps_log_device_policy_event(int32_t event_id,
                                                                  const uint8_t* package_name,
                                                                  size_t package_name_length,
                                                                  int32_t integer_value,
                                                                  bool boolean_value) {
    std::string string_list;
    string_list.push_back(static_cast<char>(0x0a));
    AppendVarint(&string_list, package_name_length);
    if (package_name_length != 0 && package_name != nullptr) {
        string_list.append(reinterpret_cast<const char*>(package_name), package_name_length);
    }
    const ::android::util::BytesField strings(string_list.data(), string_list.size());
    (void)::android::util::stats_write(::android::util::DEVICE_POLICY_EVENT, event_id,
                                       static_cast<const char*>(nullptr), integer_value,
                                       boolean_value, static_cast<int64_t>(0), strings);
}
