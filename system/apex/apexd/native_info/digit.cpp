// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <stdint.h>
#include <unicode/uchar.h>

// Long.parseLong consumes UTF-16 units through Character.digit, whose Unicode data belongs to ICU.
extern "C" int32_t native_apex_info_decimal_digit(uint16_t value) {
    return u_digit(value, 10);
}
