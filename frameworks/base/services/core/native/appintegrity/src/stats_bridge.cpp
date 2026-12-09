// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <statslog.h>

#include <cstddef>
#include <cstdint>
#include <string>

namespace {

bool Copy(const uint8_t* bytes, size_t size, std::string* value) {
    if (value == nullptr || (size != 0 && bytes == nullptr)) {
        return false;
    }
    value->assign(reinterpret_cast<const char*>(bytes), size);
    return true;
}

}  // namespace

extern "C" void native_app_integrity_report_rules_pushed(
        bool success, const uint8_t* provider, size_t provider_size, const uint8_t* version,
        size_t version_size) {
    std::string provider_string;
    std::string version_string;
    if (!Copy(provider, provider_size, &provider_string) ||
        !Copy(version, version_size, &version_string)) {
        return;
    }
    (void)::android::util::stats_write(::android::util::INTEGRITY_RULES_PUSHED, success,
                                      provider_string.c_str(), version_string.c_str());
}

extern "C" void native_app_integrity_report_check_result(
        const uint8_t* package_name, size_t package_name_size, const uint8_t* certificates,
        size_t certificates_size, int64_t version_code, const uint8_t* installer,
        size_t installer_size, int32_t response, bool caused_by_app_cert_rule,
        bool caused_by_installer_rule) {
    std::string package_string;
    std::string certificate_string;
    std::string installer_string;
    if (!Copy(package_name, package_name_size, &package_string) ||
        !Copy(certificates, certificates_size, &certificate_string) ||
        !Copy(installer, installer_size, &installer_string)) {
        return;
    }
    (void)::android::util::stats_write(
            ::android::util::INTEGRITY_CHECK_RESULT_REPORTED, package_string.c_str(),
            certificate_string.c_str(), version_code, installer_string.c_str(), response,
            caused_by_app_cert_rule, caused_by_installer_rule);
}
