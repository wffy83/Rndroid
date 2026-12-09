// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <android-base/properties.h>
#include <unicode/uchar.h>
#include <cstdint>
#include <string>
#include <vector>

namespace {
std::vector<std::string> JavaSplitComma(const std::string& value) {
    std::vector<std::string> parts;
    size_t start = 0;
    for (;;) {
        const size_t comma = value.find(',', start);
        if (comma == std::string::npos) {
            parts.emplace_back(value.substr(start));
            break;
        }
        parts.emplace_back(value.substr(start, comma - start));
        start = comma + 1;
    }
    while (!parts.empty() && parts.back().empty()) {
        parts.pop_back();
    }
    return parts;
}

} // namespace

extern "C" int32_t native_package_parsing_decimal_digit(uint16_t character) {
    return u_digit(character, 10);
}

extern "C" bool native_package_parsing_matches_required_system_properties(const char* raw_names,
                                                                          const char* raw_values) {
    const bool names_empty = raw_names == nullptr || raw_names[0] == '\0';
    const bool values_empty = raw_values == nullptr || raw_values[0] == '\0';
    if (names_empty || values_empty) {
        return names_empty && values_empty;
    }
    const std::vector<std::string> names = JavaSplitComma(raw_names);
    const std::vector<std::string> values = JavaSplitComma(raw_values);
    if (names.size() != values.size()) {
        return false;
    }
    for (size_t index = 0; index < names.size(); ++index) {
        if (android::base::GetProperty(names[index], "") != values[index]) {
            return false;
        }
    }
    return true;
}
