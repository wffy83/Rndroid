// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <android-base/file.h>
#include <android-base/properties.h>
#include <android-base/stringprintf.h>
#include <android-base/unique_fd.h>
#include <arpa/inet.h>
#include <cutils/sockets.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <unistd.h>

#include <cerrno>
#include <chrono>
#include <climits>
#include <cstdio>
#include <cstring>
#include <mutex>
#include <string>
#include <thread>

#include "native_recovery_system_bcb.h"

namespace {

constexpr char kUncryptBinary[] = "/system/bin/uncrypt";
constexpr char kUncryptInitRc[] = "/system/etc/init/uncrypt.rc";
constexpr char kUncryptSocket[] = "uncrypt";
constexpr char kInitUncrypt[] = "init.svc.uncrypt";
constexpr char kInitSetupBcb[] = "init.svc.setup-bcb";
constexpr char kInitClearBcb[] = "init.svc.clear-bcb";
constexpr int kMaximumRetries = 30;
constexpr auto kRetryDelay = std::chrono::seconds(1);

std::mutex gRequestLock;

void SetError(char* error, size_t error_size, const std::string& message) {
    if (error == nullptr || error_size == 0) return;
    std::snprintf(error, error_size, "%s", message.c_str());
}

int32_t ErrnoStatus(const char* operation, char* error, size_t error_size) {
    const int saved_errno = errno;
    SetError(error, error_size,
             android::base::StringPrintf("%s failed: %s", operation, std::strerror(saved_errno)));
    return saved_errno == 0 ? -EIO : -saved_errno;
}

bool UncryptServiceRunning() {
    return android::base::GetProperty(kInitUncrypt, "") == "running" ||
            android::base::GetProperty(kInitSetupBcb, "") == "running" ||
            android::base::GetProperty(kInitClearBcb, "") == "running";
}

bool WaitUntilAvailable() {
    for (int retry = 0; retry < kMaximumRetries; ++retry) {
        if (!UncryptServiceRunning()) return true;
        std::this_thread::sleep_for(kRetryDelay);
    }
    return false;
}

android::base::unique_fd ConnectUncrypt() {
    for (int retry = 0; retry < kMaximumRetries; ++retry) {
        android::base::unique_fd socket(socket_local_client(kUncryptSocket,
                                                            ANDROID_SOCKET_NAMESPACE_RESERVED,
                                                            SOCK_STREAM));
        if (socket.ok()) return socket;
        std::this_thread::sleep_for(kRetryDelay);
    }
    return {};
}

} // namespace

extern "C" int32_t native_recovery_bcb_ensure_ready(char* error, size_t error_size) {
    struct stat metadata = {};
    if (stat(kUncryptBinary, &metadata) != 0) {
        return ErrnoStatus("stat(/system/bin/uncrypt)", error, error_size);
    }
    if (!S_ISREG(metadata.st_mode) || access(kUncryptBinary, X_OK) != 0) {
        SetError(error, error_size, "init-managed /system/bin/uncrypt is not executable");
        return -ENODEV;
    }
    metadata = {};
    if (stat(kUncryptInitRc, &metadata) != 0) {
        return ErrnoStatus("stat(/system/etc/init/uncrypt.rc)", error, error_size);
    }
    if (!S_ISREG(metadata.st_mode) || access(kUncryptInitRc, R_OK) != 0) {
        SetError(error, error_size,
                 "build-produced /system/etc/init/uncrypt.rc is not readable");
        return -ENODEV;
    }
    return 0;
}

extern "C" int32_t native_recovery_setup_bcb(const char* command, char* error, size_t error_size) {
    if (command == nullptr || command[0] == '\0') {
        SetError(error, error_size, "recovery command is empty");
        return -EINVAL;
    }
    const size_t command_size = std::strlen(command);
    if (command_size > INT32_MAX) {
        SetError(error, error_size, "recovery command exceeds the uncrypt protocol limit");
        return -E2BIG;
    }

    std::lock_guard lock(gRequestLock);
    if (!WaitUntilAvailable()) {
        SetError(error, error_size, "uncrypt/setup-bcb/clear-bcb remained busy for 30 seconds");
        return -EBUSY;
    }
    if (!android::base::SetProperty("ctl.start", "setup-bcb")) {
        SetError(error, error_size, "init rejected ctl.start=setup-bcb");
        return -EIO;
    }

    android::base::unique_fd socket = ConnectUncrypt();
    if (!socket.ok()) {
        SetError(error, error_size, "timed out connecting to /dev/socket/uncrypt");
        return -ETIMEDOUT;
    }

    const uint32_t network_length = htonl(static_cast<uint32_t>(command_size));
    if (!android::base::WriteFully(socket, &network_length, sizeof(network_length)) ||
        !android::base::WriteFully(socket, command, command_size)) {
        return ErrnoStatus("write setup-bcb command", error, error_size);
    }

    uint32_t network_status = 0;
    if (!android::base::ReadFully(socket, &network_status, sizeof(network_status))) {
        return ErrnoStatus("read setup-bcb status", error, error_size);
    }
    const uint32_t ack = 0;
    if (!android::base::WriteFully(socket, &ack, sizeof(ack))) {
        return ErrnoStatus("acknowledge setup-bcb status", error, error_size);
    }
    const int32_t status = static_cast<int32_t>(ntohl(network_status));
    if (status != 100) {
        SetError(error, error_size,
                 android::base::StringPrintf("setup-bcb returned status %d", status));
        return -EIO;
    }
    return 0;
}
