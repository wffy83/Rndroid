// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <cstddef>
#include <cstdint>
#include <ctime>

extern "C" size_t native_settings_provider_format_time(int64_t timestamp_millis, char* output,
                                                       size_t output_size) {
    if (output == nullptr || output_size == 0) {
        return 0;
    }
    const time_t seconds = static_cast<time_t>(timestamp_millis / 1000);
    struct tm local_time = {};
    if (localtime_r(&seconds, &local_time) == nullptr) {
        return 0;
    }
    return strftime(output, output_size, "%Y-%m-%d %H:%M:%S", &local_time);
}
