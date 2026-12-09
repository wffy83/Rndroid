// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Numeric InetAddressUtils path through the original Linux.android_getaddrinfo primitive.
#define LOG_TAG "libcore"
#include <cerrno>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <memory>
#include <vector>
#include <netinet/in.h>
#include <log/log.h>
#include "Portability.h"

extern "C" size_t native_platform_string_encode(const uint16_t*, size_t, char*);

struct NumericAddress {
    uint8_t bytes[16];
    int32_t length;
    int32_t scope_id;
};

// The input is a non-null Java UTF-16 string, borrowed for this call. The caller handles
// a null String at its original dereference boundary. Output is valid only on true.
extern "C" bool native_inet_address_parse_numeric(const uint16_t* input, size_t length,
        NumericAddress* output) {
    std::vector<char> node(length * 3 + 1);
    native_platform_string_encode(input, length, node.data());
    addrinfo hints{};
    hints.ai_flags = AI_NUMERICHOST;
    addrinfo* addresses = nullptr;
    errno = 0;
    const int status = android_getaddrinfofornet(node.data(), nullptr, &hints,
            0 /* NETID_UNSET */, 0 /* mark */, &addresses);
    const std::unique_ptr<addrinfo, decltype(&freeaddrinfo)> release(addresses, freeaddrinfo);
    // InetAddressUtils catches the original GaiException and returns null.
    if (status != 0) return false;

    const addrinfo* first = nullptr;
    for (const addrinfo* ai = addresses; ai != nullptr; ai = ai->ai_next) {
        if (ai->ai_family == AF_INET || ai->ai_family == AF_INET6) {
            if (first == nullptr) first = ai;
        } else {
            ALOGE("android_getaddrinfo unexpected ai_family %i", ai->ai_family);
        }
    }
    if (first == nullptr) return false;
    // Linux's second traversal also logs unknown families. Array allocation is a VM
    // representation detail; this caller only observes the first supported result.
    for (const addrinfo* ai = addresses; ai != nullptr; ai = ai->ai_next) {
        if (ai->ai_family != AF_INET && ai->ai_family != AF_INET6) {
            ALOGE("android_getaddrinfo unexpected ai_family %i", ai->ai_family);
        }
    }
    *output = {};
    if (first->ai_family == AF_INET) {
        const auto* address = reinterpret_cast<const sockaddr_in*>(first->ai_addr);
        output->length = 4;
        std::memcpy(output->bytes, &address->sin_addr, 4);
    } else {
        const auto* address = reinterpret_cast<const sockaddr_in6*>(first->ai_addr);
        if (IN6_IS_ADDR_V4MAPPED(&address->sin6_addr)) {
            output->length = 4;
            std::memcpy(output->bytes, &address->sin6_addr.s6_addr[12], 4);
        } else {
            output->length = 16;
            std::memcpy(output->bytes, &address->sin6_addr, 16);
            // NetworkUtilities passes the signed JNI int; Inet6Address only retains >0.
            const int32_t scope = static_cast<int32_t>(address->sin6_scope_id);
            output->scope_id = scope > 0 ? scope : 0;
        }
    }
    return true;
}
