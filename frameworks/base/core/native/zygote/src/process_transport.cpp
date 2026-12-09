// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <android-base/unique_fd.h>
#include <native_activity_manager/process_launcher_protocol.h>
#include <errno.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>

// ZygoteProcess's one-shot ABI query. No fork policy, cache or authority lives in this bridge.
extern "C" int native_zygote_query_abi(const char* socket_name) {
    using namespace android::native_activity_manager;
    if (strcmp(socket_name, kPrimaryNativeZygoteSocket) != 0 &&
        strcmp(socket_name, kSecondaryNativeZygoteSocket) != 0) return EINVAL;
    android::base::unique_fd fd(socket(AF_UNIX, SOCK_SEQPACKET | SOCK_CLOEXEC, 0));
    if (fd.get() < 0) return errno;
    sockaddr_un address = {.sun_family = AF_UNIX};
    snprintf(address.sun_path, sizeof(address.sun_path), "/dev/socket/%s", socket_name);
    if (connect(fd.get(), reinterpret_cast<sockaddr*>(&address), sizeof(address)) != 0) return errno;
    // As in ZygoteState.connect/getAbiList, wait for a response without an invented deadline.
    const auto request = MakeHeader(ZygoteMessageType::kAbiListQuery, sizeof(ZygoteFrameHeader));
    ssize_t count;
    do { count = send(fd.get(), &request, sizeof(request), MSG_NOSIGNAL); }
    while (count < 0 && errno == EINTR);
    if (count < 0) return errno;
    if (count != static_cast<ssize_t>(sizeof(request))) return EIO;
    ZygoteAbiListResponse response {};
    do { count = recv(fd.get(), &response, sizeof(response), MSG_TRUNC); }
    while (count < 0 && errno == EINTR);
    if (count < 0) return errno;
    if (count != static_cast<ssize_t>(sizeof(response)) ||
        !HasValidHeader(response, ZygoteMessageType::kAbiListResponse) ||
        strnlen(response.abi_list, sizeof(response.abi_list)) == sizeof(response.abi_list)) {
        return EPROTO;
    }
    return 0;
}
