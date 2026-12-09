// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <statslog.h>

#include <cstddef>
#include <cstdint>
#include <string>

extern "C" void native_app_hibernation_write_user_state_change(const uint8_t* package,
        size_t length, int32_t user_id, bool hibernated) {
    const std::string package_name(reinterpret_cast<const char*>(package), length);
    (void)::android::util::stats_write(
            ::android::util::USER_LEVEL_HIBERNATION_STATE_CHANGED,
            package_name.c_str(), user_id, hibernated);
}
