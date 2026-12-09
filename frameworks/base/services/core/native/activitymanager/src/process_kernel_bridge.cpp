// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <cerrno>
#include <cstdint>

#if defined(__ANDROID__)
#include <binder/IPCThreadState.h>
#include <signal.h>
#include <sys/socket.h>
#include <arpa/inet.h>
#include <unistd.h>

#include <liblmkd_utils.h>
#endif

extern "C" int native_activity_manager_lmkd_connect() {
#if defined(__ANDROID__)
    const int socket = lmkd_connect();
    return socket >= 0 ? socket : -errno;
#else
    return -ENOSYS;
#endif
}

extern "C" int native_activity_manager_lmkd_set_oom_adj(int socket, int32_t pid, uint32_t uid,
                                                          int32_t adjustment) {
#if defined(__ANDROID__)
    lmk_procprio request{};
    request.pid = pid;
    request.uid = uid;
    request.oomadj = adjustment;
    request.ptype = PROC_TYPE_APP;
    return lmkd_register_proc(socket, &request) == 0 ? 0 : (errno != 0 ? errno : EIO);
#else
    (void)socket;
    (void)pid;
    (void)uid;
    (void)adjustment;
    return ENOSYS;
#endif
}

extern "C" int native_activity_manager_lmkd_remove(int socket, int32_t pid) {
#if defined(__ANDROID__)
    lmk_procremove request{};
    request.pid = pid;
    return lmkd_unregister_proc(socket, &request) == 0 ? 0 : (errno != 0 ? errno : EIO);
#else
    (void)socket;
    (void)pid;
    return ENOSYS;
#endif
}

extern "C" int native_activity_manager_lmkd_write_targets(int socket, const int32_t* words) {
#if defined(__ANDROID__)
    uint32_t packet[13];
    for (int i = 0; i < 13; ++i) packet[i] = htonl(static_cast<uint32_t>(words[i]));
    const ssize_t sent = send(socket, packet, sizeof(packet), MSG_NOSIGNAL);
    return sent == static_cast<ssize_t>(sizeof(packet)) ? 0 : (sent < 0 ? errno : EIO);
#else
    (void)socket;
    (void)words;
    return ENOSYS;
#endif
}

extern "C" int native_activity_manager_lmkd_drain(int socket) {
#if defined(__ANDROID__)
    uint8_t buffer[222];
    const ssize_t size = recv(socket, buffer, sizeof(buffer), MSG_DONTWAIT);
    return size >= 0 ? static_cast<int>(size) : -errno;
#else
    (void)socket;
    return -ENOSYS;
#endif
}

extern "C" void native_activity_manager_lmkd_close(int socket) {
#if defined(__ANDROID__)
    if (socket >= 0) {
        close(socket);
    }
#else
    (void)socket;
#endif
}

extern "C" int native_activity_manager_freeze_binder(int32_t pid, uint8_t freeze,
                                                        uint32_t timeout_millis) {
#if defined(__ANDROID__)
    if (pid <= 0) {
        return -EINVAL;
    }
    return android::IPCThreadState::freeze(pid, freeze != 0, timeout_millis);
#else
    (void)pid;
    (void)freeze;
    (void)timeout_millis;
    return -ENOSYS;
#endif
}
