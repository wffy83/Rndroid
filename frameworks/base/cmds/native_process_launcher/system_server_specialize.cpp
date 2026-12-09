// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <errno.h>
#include <grp.h>
#include <linux/capability.h>
#include <sys/capability.h>
#include <sys/prctl.h>
#include <sys/stat.h>
#include <sys/types.h>
#include <unistd.h>
#include "specialize_common.h"

#include <array>
#include <cstdint>
#include <cstdio>
#include <cstring>

namespace {

constexpr std::array<int, 4> kLauncherOnlyCapabilities = {
        CAP_SETGID,
        CAP_SETPCAP,
        CAP_SETUID,
        CAP_SYS_ADMIN,
};

constexpr std::array<int, 13> kSystemServerCapabilities = {
        CAP_IPC_LOCK,      CAP_KILL,     CAP_NET_ADMIN,      CAP_NET_BIND_SERVICE,
        CAP_NET_BROADCAST, CAP_NET_RAW,  CAP_SYS_MODULE,     CAP_SYS_NICE,
        CAP_SYS_PTRACE,    CAP_SYS_TIME, CAP_SYS_TTY_CONFIG, CAP_WAKE_ALARM,
        CAP_BLOCK_SUSPEND,
};

constexpr std::array<gid_t, 26> kSystemServerSupplementaryGroups = {
        1001, 1002, 1003, 1004, 1005, 1006, 1007, 1008, 1009, 1010, 1018, 1021, 1023,
        1024, 1032, 1065, 3001, 3002, 3003, 3005, 3006, 3007, 3009, 3010, 3011, 3012,
};

bool HasCapability(const std::array<__user_cap_data_struct, 2>& data, int capability,
                   uint32_t __user_cap_data_struct::*field) {
    const size_t word = static_cast<size_t>(CAP_TO_INDEX(capability));
    return (data[word].*field & CAP_TO_MASK(capability)) != 0;
}

void SetError(char* output, size_t capacity, const char* operation) {
    if (output == nullptr || capacity == 0) return;
    snprintf(output, capacity, "%s: %s", operation, strerror(errno));
}

} // namespace

extern "C" int native_system_server_restrict_launcher_capabilities(char* error,
                                                                   size_t error_capacity) {
    if (getuid() != 0 || geteuid() != 0 || getgid() != 0 || getegid() != 0) {
        errno = EPERM;
        SetError(error, error_capacity, "native system_server bootstrap did not start as root");
        return errno;
    }

    __user_cap_header_struct header = {};
    header.version = _LINUX_CAPABILITY_VERSION_3;
    std::array<__user_cap_data_struct, 2> available = {};
    if (capget(&header, available.data()) != 0) {
        SetError(error, error_capacity, "reading bootstrap capabilities");
        return errno;
    }
    for (int capability : kLauncherOnlyCapabilities) {
        const int bounded = prctl(PR_CAPBSET_READ, capability, 0, 0, 0);
        if (bounded != 1 ||
            !HasCapability(available, capability, &__user_cap_data_struct::effective) ||
            !HasCapability(available, capability, &__user_cap_data_struct::permitted)) {
            if (bounded == 0) errno = EPERM;
            SetError(error, error_capacity,
                     "launcher capability missing from bootstrap/bounding set");
            return errno != 0 ? errno : EPERM;
        }
    }

    if (prctl(PR_CAP_AMBIENT, PR_CAP_AMBIENT_CLEAR_ALL, 0, 0, 0) != 0) {
        SetError(error, error_capacity, "clearing ambient capabilities");
        return errno;
    }
    if (prctl(PR_SET_KEEPCAPS, 1, 0, 0, 0) != 0) {
        SetError(error, error_capacity, "retaining capabilities across UID transition");
        return errno;
    }
    uint64_t capabilities = 0;
    for (int capability : kSystemServerCapabilities) {
        // ZygoteInit.forkSystemServer intersects its request with capget().effective.
        if (HasCapability(available, capability, &__user_cap_data_struct::effective)) {
            capabilities |= UINT64_C(1) << capability;
        }
    }
    std::string detail;
    // Shared SpecializeCommon order: populate inheritable while privileges are available,
    // then drop every bounding capability. No executable helper needs a retained bounding set.
    if (!android::native_zygote::SetInheritableCapabilities(capabilities, &detail) ||
        !android::native_zygote::DropCapabilityBoundingSet(&detail)) {
        if (error != nullptr && error_capacity != 0) {
            snprintf(error, error_capacity, "%s", detail.c_str());
        }
        return EINVAL;
    }
    if (!android::native_zygote::MountEmulatedStorage(1000, 1, &detail) ||
        !android::native_zygote::EnsureInAppMountNamespace(&detail)) {
        if (error != nullptr && error_capacity != 0) {
            snprintf(error, error_capacity, "%s", detail.c_str());
        }
        return EINVAL;
    }
    if (setgroups(kSystemServerSupplementaryGroups.size(),
                  kSystemServerSupplementaryGroups.data()) != 0) {
        SetError(error, error_capacity, "setting system_server supplementary groups");
        return errno;
    }
    if (setresgid(1000, 1000, 1000) != 0) {
        SetError(error, error_capacity, "setting system_server GID");
        return errno;
    }
    android::native_zygote::SetUpSeccompFilter(1000);
    if (!android::native_zygote::SetScheduler(false, &detail)) {
        if (error != nullptr && error_capacity != 0) {
            snprintf(error, error_capacity, "%s", detail.c_str());
        }
        return EINVAL;
    }
    if (setresuid(1000, 1000, 1000) != 0) {
        SetError(error, error_capacity, "setting system_server UID");
        return errno;
    }

    // Zygote intersects the requested system_server set with capabilities available in its
    // container. No service image is loaded until this child specialization has completed.
    if (!android::native_zygote::SetCapabilities(capabilities, &detail)) {
        if (error != nullptr && error_capacity != 0) {
            snprintf(error, error_capacity, "%s", detail.c_str());
        }
        return EINVAL;
    }
    // AOSP's non-exec SpecializeCommon leaves PR_SET_KEEPCAPS set after installing the final
    // capability sets. Do not apply an exec-launcher's extra flag reset to this child.
    if (getuid() != 1000 || geteuid() != 1000 || getgid() != 1000 || getegid() != 1000) {
        errno = EPERM;
        SetError(error, error_capacity, "system_server UID/GID transition did not stick");
        return errno;
    }
    // ZygoteInit.handleSystemServerProcess applies this process-wide mask after specialization
    // and before entering SystemServer. FileOutputStream/AtomicFile and every other owner must
    // inherit this same policy; an owner-local creation mode is not a substitute.
    umask(S_IRWXG | S_IRWXO);
    return 0;
}
