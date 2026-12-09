// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <grp.h>
#include <pwd.h>
#include <stdlib.h>

#include <string>

namespace {

int idForName(const char* value, size_t length, bool uid) {
    if (value == nullptr || length == 0) {
        return -1;
    }
    std::string name(value, length);
    for (char character : name) {
        if (character < '0' || character > '9') {
            if (uid) {
                passwd* entry = getpwnam(name.c_str());
                return entry == nullptr ? -1 : static_cast<int>(entry->pw_uid);
            }
            group* entry = getgrnam(name.c_str());
            return entry == nullptr ? -1 : static_cast<int>(entry->gr_gid);
        }
    }
    return atoi(name.c_str());
}

}  // namespace

extern "C" int native_system_config_uid_for_name(const char* value, size_t length) {
    return idForName(value, length, true);
}

extern "C" int native_system_config_gid_for_name(const char* value, size_t length) {
    return idForName(value, length, false);
}
