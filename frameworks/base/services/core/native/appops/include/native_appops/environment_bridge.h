// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <stdint.h>

// Existing platform_compat_native owner queries. Results are written only after a successful
// Binder transaction.
extern "C" int32_t native_appops_is_change_enabled_by_package(int64_t change_id,
                                                              const char* package_name,
                                                              int32_t user_id, int32_t* enabled);
extern "C" int32_t native_appops_is_change_enabled_by_uid(int64_t change_id, int32_t uid,
                                                          int32_t* enabled);
