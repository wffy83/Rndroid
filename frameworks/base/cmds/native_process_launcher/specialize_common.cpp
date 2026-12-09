// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include "specialize_common.h"
#include <android-base/logging.h>
#include <android-base/properties.h>
#include <android-base/stringprintf.h>
#include <errno.h>
#include <processgroup/processgroup.h>
#include <processgroup/sched_policy.h>
#include <string.h>
#include <sys/capability.h>
#include <sys/prctl.h>
#include <private/android_filesystem_config.h>
#include <seccomp_policy.h>
#include <selinux/selinux.h>
#include <selinux/android.h>
#include <cutils/fs.h>
#include <cutils/multiuser.h>
#include <list>
#include <mntent.h>
#include <sched.h>
#include <stdlib.h>
#include <sys/mount.h>

namespace android::native_zygote {
using android::base::StringPrintf;
namespace {
bool gIsSecurityEnforced = true;
bool gInAppMountNamespace = false;
}

void InitializeSecurity() {
    // API 34 nativeInit snapshots this once in Zygote; forked children inherit the value.
    gIsSecurityEnforced = security_getenforce();
    // nativeInit preloads the mature libselinux seapp-context cache before any child exists.
    selinux_android_seapp_context_init();
}

void SetUpSeccompFilter(uid_t uid) {
    if (!gIsSecurityEnforced) {
        LOG(INFO) << "seccomp disabled by setenforce 0";
        return;
    }
    // These are the reached ordinary-app and system-server branches of SpecializeCommon.
    // The original wrapper delegates installation/failure handling to bionic.
    if (uid >= AID_APP_START) {
        set_app_seccomp_filter();
    } else {
        set_system_seccomp_filter();
    }
}

bool SetInheritableCapabilities(uint64_t capabilities, std::string* error) {
    __user_cap_header_struct header = {};
    header.version = _LINUX_CAPABILITY_VERSION_3;
    __user_cap_data_struct data[2] = {};
    if (capget(&header, data) != 0) {
        *error = StringPrintf("capget failed: %s", strerror(errno));
        return false;
    }
    data[0].inheritable = static_cast<uint32_t>(capabilities);
    data[1].inheritable = static_cast<uint32_t>(capabilities >> 32);
    if (capset(&header, data) != 0) {
        *error = StringPrintf("setting inheritable capabilities failed: %s", strerror(errno));
        return false;
    }
    return true;
}

bool DropCapabilityBoundingSet(std::string* error) {
    for (int capability = 0; prctl(PR_CAPBSET_READ, capability, 0, 0, 0) >= 0; ++capability) {
        if (prctl(PR_CAPBSET_DROP, capability, 0, 0, 0) != 0) {
            if (errno == EINVAL) {
                LOG(ERROR) << "PR_CAPBSET_DROP returned EINVAL for capability " << capability;
                continue;
            }
            *error = StringPrintf("dropping capability %d from bounding set failed: %s", capability,
                                  strerror(errno));
            return false;
        }
    }
    return true;
}

bool SetCapabilities(uint64_t capabilities, std::string* error) {
    __user_cap_header_struct header = {};
    header.version = _LINUX_CAPABILITY_VERSION_3;
    __user_cap_data_struct data[2] = {};
    data[0].effective = static_cast<uint32_t>(capabilities);
    data[1].effective = static_cast<uint32_t>(capabilities >> 32);
    data[0].permitted = data[0].effective;
    data[1].permitted = data[1].effective;
    data[0].inheritable = data[0].effective;
    data[1].inheritable = data[1].effective;
    if (capset(&header, data) != 0) {
        *error = StringPrintf("setting process capabilities failed: %s", strerror(errno));
        return false;
    }
    return true;
}


bool SetScheduler(bool top_app, std::string* error) {
    const SchedPolicy policy = top_app ? SP_TOP_APP : SP_DEFAULT;
    if (top_app && cpusets_enabled()) {
        const int status = set_cpuset_policy(0, policy);
        if (status != 0) {
            *error = StringPrintf("set_cpuset_policy failed: %s", strerror(-status));
            return false;
        }
    }
    const int status = set_sched_policy(0, policy);
    if (status != 0) {
        *error = StringPrintf("set_sched_policy failed: %s", strerror(-status));
        return false;
    }
    DropTaskProfilesResourceCaching();
    return true;
}

bool PrepareDirectory(const std::string& path, mode_t mode, uid_t uid, gid_t gid,
                      std::string* error) {
    if (fs_prepare_dir(path.c_str(), mode, uid, gid) != 0) {
        *error = StringPrintf("fs_prepare_dir failed on %s: %s", path.c_str(), strerror(errno));
        return false;
    }
    return true;
}

void UnmountTree(const char* path) {
    const size_t path_length = strlen(path);
    FILE* mounts = setmntent("/proc/mounts", "r");
    if (mounts == nullptr) {
        LOG(ERROR) << "opening /proc/mounts failed: " << strerror(errno);
        return;
    }
    std::list<std::string> targets;
    while (mntent* entry = getmntent(mounts)) {
        if (strncmp(entry->mnt_dir, path, path_length) == 0) {
            targets.push_front(entry->mnt_dir);
        }
    }
    endmntent(mounts);
    for (const std::string& target : targets) {
        if (umount2(target.c_str(), MNT_DETACH) != 0) {
            LOG(WARNING) << "unmounting " << target << " failed: " << strerror(errno);
        }
    }
}

bool InitializeStorage(std::string* error) {
    // This is the Zygote namespace, not a child's namespace. Keep the child guard false.
    if (unshare(CLONE_NEWNS) != 0 ||
        mount("rootfs", "/", nullptr, MS_SLAVE | MS_REC, nullptr) != 0) {
        *error = StringPrintf("Zygote storage namespace initialization failed: %s", strerror(errno));
        return false;
    }
    const char* target = getenv("EMULATED_STORAGE_TARGET");
    if (target != nullptr) {
        const std::string options = StringPrintf("uid=0,gid=%d,mode=0751", AID_SDCARD_R);
        if (mount("tmpfs", target, "tmpfs", MS_NOSUID | MS_NODEV, options.c_str()) != 0) {
            *error = StringPrintf("Zygote staging tmpfs mount failed: %s", strerror(errno));
            return false;
        }
    }
    UnmountTree("/storage");
    return true;
}

bool EnsureInAppMountNamespace(std::string* error) {
    if (gInAppMountNamespace) return true;
    if (unshare(CLONE_NEWNS) != 0) {
        *error = StringPrintf("creating child mount namespace failed: %s", strerror(errno));
        return false;
    }
    gInAppMountNamespace = true;
    return true;
}

bool MountEmulatedStorage(uid_t uid, int mount_mode, std::string* error) {
    if (mount_mode < 0 || mount_mode >= 5) {
        *error = "unknown external-storage mount mode";
        return false;
    }
    if (mount_mode == 0) return true;
    if (!EnsureInAppMountNamespace(error)) return false;
    const userid_t user_id = multiuser_get_user_id(uid);
    const std::string user_source = StringPrintf("/mnt/user/%u", user_id);
    if (!PrepareDirectory(user_source, 0710, user_id == 0 ? AID_SHELL : AID_ROOT,
                          multiuser_get_uid(user_id, AID_EVERYBODY), error)) {
        return false;
    }
    std::string source = user_source;
    switch (mount_mode) {
        case 1:
            break;
        case 2:
            source = StringPrintf("/mnt/installer/%u", user_id);
            break;
        case 3:
            source = StringPrintf("/mnt/pass_through/%u", user_id);
            if (!PrepareDirectory(source, 0710, AID_ROOT, AID_MEDIA_RW, error)) return false;
            break;
        case 4:
            if (android::base::GetBoolProperty("persist.sys.vold_app_data_isolation_enabled",
                                               false)) {
                source = StringPrintf("/mnt/androidwritable/%u", user_id);
            }
            break;
        default:
            *error = "unknown external-storage mount mode";
            return false;
    }
    if (mount(source.c_str(), "/storage", nullptr, MS_BIND | MS_REC, nullptr) != 0) {
        *error = StringPrintf("binding %s on /storage failed: %s", source.c_str(), strerror(errno));
        return false;
    }
    return true;
}
}  // namespace android::native_zygote
