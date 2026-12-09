// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// UserInfo snapshot predicates. The UTF-16 pointers borrow the original snapshot value only
// during the call; null is the original null userType, not a null UserInfo.
bool native_user_info_is_admin(int32_t flags);
bool native_user_info_is_managed_profile(const uint16_t* user_type, size_t length);
bool native_user_info_is_clone_profile(const uint16_t* user_type, size_t length);

#ifdef __cplusplus
}
#endif
