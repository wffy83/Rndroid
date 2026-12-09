// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#define LOG_TAG "native_process_launcher"
#include "specialize_common.h"
#include <fd_utils.h>
#include <android/fdsan.h>
#include <android/graphics/jni_runtime.h>
#include <stats_socket.h>

#include <android-base/logging.h>
#include <android-base/properties.h>
#include <android-base/stringprintf.h>
#include <android-base/unique_fd.h>
#include <android_runtime/RuntimeLocale.h>
#include <android_runtime/native_exit.h>
#include <native_process/name.h>
#include <binder/IPCThreadState.h>
#include <hwbinder/IPCThreadState.h>
#include <bionic/malloc.h>
#include <cutils/fs.h>
#include <cutils/multiuser.h>
#include <cutils/properties.h>
#include <cutils/sockets.h>
#include <dirent.h>
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <grp.h>
#include <inttypes.h>
#include <link.h>
#include <log/log.h>
#include <malloc.h>
#include <mntent.h>
#include <native_activity_manager/process_launcher_protocol.h>
#include <native_app_process.h>
#include <native_zygote/resource_preload.h>
#include <AsynchronousCloseMonitor.h>
#include <native_nio_thread.h>
#include <native_thread.h>
#include <native_thread_primitives.h>
#include <native_runtime_state.h>
#include <native_system_output.h>
#include <native_system_property_init.h>
#include <nativeloader/native_image_pages.h>
#include <nativeloader/native_loader.h>
#include <poll.h>
#include <private/android_filesystem_config.h>
#include <processgroup/processgroup.h>
#include <processgroup/sched_policy.h>
#include <sched.h>
#include <selinux/android.h>
#include <selinux/selinux.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/capability.h>
#include <sys/mman.h>
#include <sys/mount.h>
#include <sys/prctl.h>
#include <sys/resource.h>
#include <sys/random.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/types.h>
#include <ui/GraphicBufferMapper.h>
#include <vulkan/vulkan.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#include <algorithm>
#include <chrono>
#include <list>
#include <optional>
#include <map>
#include <string>
#include <string_view>
#include <vector>

#if defined(__BIONIC__) && !defined(NO_RESET_STACK_PROTECTOR)
extern "C" void android_reset_stack_guards();
#endif

extern "C" int native_system_server_restrict_launcher_capabilities(char* error, size_t capacity);
// Null is normal completion; non-null transfers one original Runtime failure lease.
extern "C" void* native_zygote_wait_for_connection(const char* socket_name);
// Consumes that lease into the already-attached child's original Thread pending slot.
extern "C" void native_zygote_wait_pend_failure(void* failure);

namespace {

using android::base::StringPrintf;
using android::native_zygote::SetInheritableCapabilities;
using android::native_zygote::DropCapabilityBoundingSet;
using android::native_zygote::SetCapabilities;
using android::native_zygote::SetScheduler;
using android::native_activity_manager::HasValidHeader;
using android::native_activity_manager::MakeHeader;
using android::native_activity_manager::ZygoteExitEvent;
using android::native_activity_manager::ZygoteFrameHeader;
using android::native_activity_manager::ZygoteMessageType;
using android::native_activity_manager::ZygoteOperationResponse;
using android::native_activity_manager::ZygoteProcessRequest;
using android::native_activity_manager::ZygoteSpawnRequest;
using android::native_activity_manager::ZygoteSpawnResponse;
using android::native_activity_manager::ZygoteSpawnFailureStage;
using android::native_activity_manager::ZygoteSubscribeRequest;

constexpr std::string_view kSystemServerContext = "u:r:system_server:s0";
#if defined(__LP64__)
constexpr const char* kAppProcessImage = "/system/lib64/libnative_app_process_image.so";
#else
constexpr const char* kAppProcessImage = "/system/lib/libnative_app_process_image.so";
#endif
constexpr uint32_t kRuntimeProcessFlags = (1U << 0) | (1U << 1) | (1U << 2);
constexpr uint32_t kProcessFlagDebuggable = 1U << 3;
constexpr uint32_t kProcessFlagProfileableFromShell = 1U << 4;
constexpr uint32_t kKnownProcessFlags =
        kRuntimeProcessFlags | kProcessFlagDebuggable | kProcessFlagProfileableFromShell;
#if defined(__aarch64__)
constexpr uint32_t kMemoryTagLevelTbi = 1U << 19;
constexpr uint32_t kMemoryTagLevelAsync = 2U << 19;
constexpr uint32_t kMemoryTagLevelSync = 3U << 19;
constexpr uint32_t kMemoryTagLevelMask = kMemoryTagLevelTbi | kMemoryTagLevelAsync;
#else
constexpr uint32_t kMemoryTagLevelMask = 0;
#endif
constexpr uint32_t kGwpAsanLevelMask = (1U << 21) | (1U << 22);
constexpr uint32_t kGwpAsanLevelLottery = 1U << 21;
constexpr uint32_t kGwpAsanLevelAlways = 2U << 21;
constexpr uint32_t kGwpAsanLevelDefault = 3U << 21;
constexpr uint32_t kNativeHeapZeroInitEnabled = 1U << 23;
constexpr uint32_t kKnownNativeMemorySafetyFlags =
        kMemoryTagLevelMask | kGwpAsanLevelMask | kNativeHeapZeroInitEnabled;
constexpr int kSpawnHandshakeTimeoutMillis =
        android::native_activity_manager::kZygoteHandshakeTimeoutMillis;
constexpr int kChildLoadHandshakeTimeoutMillis = kSpawnHandshakeTimeoutMillis - 1'000;
constexpr uint32_t kSpawnMessageMagic = 0x4e415053; // "NAPS"
constexpr uint32_t kSpawnMessageFailure = 1;
constexpr uint32_t kSpawnMessageHostLoaded = 2;

struct SpawnMessage {
    uint32_t magic;
    uint32_t type;
    int32_t pid;
    int32_t error;
    char detail[android::native_activity_manager::kMaximumErrorDetail];
};

struct Config {
    std::string runtime;
    std::string nice_name;
    std::string package_name;
    uid_t uid = 0;
    gid_t gid = 0;
    std::vector<gid_t> gids;
    std::string se_info;
    int target_sdk = -1;
    int mount_external = -1;
    bool top_app = false;
    uint64_t start_seq = 0;
    uint32_t process_flags = 0;
    uint32_t native_memory_safety_flags = 0;
};

bool WriteAll(int fd, const void* data, size_t size) {
    const auto* cursor = static_cast<const uint8_t*>(data);
    while (size != 0) {
        ssize_t count;
        do {
            count = write(fd, cursor, size);
        } while (count < 0 && errno == EINTR);
        if (count <= 0) return false;
        cursor += count;
        size -= static_cast<size_t>(count);
    }
    return true;
}

bool SendMessage(int fd, uint32_t type, pid_t pid, int error, const std::string& detail) {
    SpawnMessage message = {
            .magic = kSpawnMessageMagic,
            .type = type,
            .pid = pid,
            .error = error,
            .detail = {},
    };
    snprintf(message.detail, sizeof(message.detail), "%s", detail.c_str());
    return WriteAll(fd, &message, sizeof(message));
}

[[noreturn]] void ChildFailure(int status_fd, int error, const std::string& detail) {
    SendMessage(status_fd, kSpawnMessageFailure, getpid(), error, detail);
    _exit(127);
}

std::optional<std::string_view> ValueFor(std::string_view argument, std::string_view name) {
    if (argument.size() <= name.size() || argument.substr(0, name.size()) != name ||
        argument[name.size()] != '=') {
        return std::nullopt;
    }
    return argument.substr(name.size() + 1);
}


bool ReadChildMessage(int fd, SpawnMessage* message, bool* eof, std::string* error,
                      std::chrono::steady_clock::time_point deadline) {
    *eof = false;
    auto* cursor = reinterpret_cast<uint8_t*>(message);
    size_t remaining = sizeof(*message);
    while (remaining != 0) {
        const auto now = std::chrono::steady_clock::now();
        if (now >= deadline) {
            errno = ETIMEDOUT;
            *error = "timed out waiting for specialized child";
            return false;
        }
        const auto timeout = std::chrono::duration_cast<std::chrono::milliseconds>(deadline - now);
        pollfd ready = {.fd = fd, .events = POLLIN | POLLHUP, .revents = 0};
        int result;
        do {
            result = poll(&ready, 1, static_cast<int>(timeout.count()));
        } while (result < 0 && errno == EINTR);
        if (result == 0) {
            errno = ETIMEDOUT;
            *error = "timed out waiting for specialized child";
            return false;
        }
        if (result < 0) {
            *error = StringPrintf("polling specialized child failed: %s", strerror(errno));
            return false;
        }
        ssize_t count;
        do {
            count = read(fd, cursor, remaining);
        } while (count < 0 && errno == EINTR);
        if (count == 0) {
            *eof = true;
            return remaining == sizeof(*message);
        }
        if (count < 0) {
            *error = StringPrintf("reading specialized child failed: %s", strerror(errno));
            return false;
        }
        cursor += count;
        remaining -= static_cast<size_t>(count);
    }
    return true;
}

void CleanupFailedChild(uid_t uid, pid_t child) {
    // The launcher remains the unreaped child's parent, so this raw PID cannot be recycled. The
    // process-group call removes the exact cgroup created during specialization before waitpid
    // releases the PID back to the kernel.
    kill(child, SIGKILL);
    killProcessGroup(uid, child, SIGKILL);
    int status;
    pid_t result;
    do {
        result = waitpid(child, &status, 0);
    } while (result < 0 && errno == EINTR);
}

bool ReadEffectiveCapabilities(uint64_t* capabilities, std::string* error) {
    __user_cap_header_struct header = {};
    header.version = _LINUX_CAPABILITY_VERSION_3;
    __user_cap_data_struct data[2] = {};
    if (capget(&header, data) != 0) {
        *error = StringPrintf("capget failed: %s", strerror(errno));
        return false;
    }
    *capabilities = data[0].effective | (static_cast<uint64_t>(data[1].effective) << 32);
    return true;
}

uint64_t RequestedCapabilities(const Config& config) {
    uint64_t capabilities = 0;
    const appid_t app_id = multiuser_get_app_id(config.uid);
    if (app_id == AID_BLUETOOTH) {
        capabilities |= UINT64_C(1) << CAP_WAKE_ALARM;
        capabilities |= UINT64_C(1) << CAP_NET_ADMIN;
        capabilities |= UINT64_C(1) << CAP_NET_RAW;
        capabilities |= UINT64_C(1) << CAP_NET_BIND_SERVICE;
        capabilities |= UINT64_C(1) << CAP_SYS_NICE;
    }
    if (app_id == AID_NETWORK_STACK) {
        capabilities |= UINT64_C(1) << CAP_NET_ADMIN;
        capabilities |= UINT64_C(1) << CAP_NET_BROADCAST;
        capabilities |= UINT64_C(1) << CAP_NET_BIND_SERVICE;
        capabilities |= UINT64_C(1) << CAP_NET_RAW;
    }
    if (config.gid == AID_WAKELOCK ||
        std::find(config.gids.begin(), config.gids.end(), AID_WAKELOCK) != config.gids.end()) {
        capabilities |= UINT64_C(1) << CAP_BLOCK_SUSPEND;
    }
    return capabilities;
}

uint64_t RequiredLauncherCapabilities() {
    return (UINT64_C(1) << CAP_SETGID) | (UINT64_C(1) << CAP_SETPCAP) |
            (UINT64_C(1) << CAP_SETUID) | (UINT64_C(1) << CAP_SYS_ADMIN);
}





void EnableDebugger() {
    if (prctl(PR_SET_DUMPABLE, 1, 0, 0, 0) != 0) {
        LOG(ERROR) << "PR_SET_DUMPABLE for debuggable process failed: " << strerror(errno);
    }
    if (prctl(PR_SET_PTRACER, PR_SET_PTRACER_ANY, 0, 0, 0) != 0 && errno != EINVAL) {
        LOG(ERROR) << "PR_SET_PTRACER for debuggable process failed: " << strerror(errno);
    }
    if (!android::base::GetBoolProperty("persist.zygote.core_dump", false)) {
        rlimit core_limit;
        if (getrlimit(RLIMIT_CORE, &core_limit) != 0) {
            LOG(ERROR) << "reading debuggable process core limit failed: " << strerror(errno);
        } else {
            core_limit.rlim_cur = 0;
            if (setrlimit(RLIMIT_CORE, &core_limit) != 0) {
                LOG(ERROR) << "setting debuggable process core limit failed: " << strerror(errno);
            }
        }
    }
}

void ConfigureNativeMemorySafety(const Config& config) {
#if defined(__aarch64__)
    HeapTaggingLevel heap_tagging_level = M_HEAP_TAGGING_LEVEL_NONE;
    switch (config.native_memory_safety_flags & kMemoryTagLevelMask) {
        case kMemoryTagLevelTbi:
            heap_tagging_level = M_HEAP_TAGGING_LEVEL_TBI;
            break;
        case kMemoryTagLevelAsync:
            heap_tagging_level = M_HEAP_TAGGING_LEVEL_ASYNC;
            break;
        case kMemoryTagLevelSync:
            heap_tagging_level = M_HEAP_TAGGING_LEVEL_SYNC;
            break;
        default:
            break;
    }
    mallopt(M_BIONIC_SET_HEAP_TAGGING_LEVEL, heap_tagging_level);
#endif
    if ((config.native_memory_safety_flags & kNativeHeapZeroInitEnabled) == 0) {
        // Zygote disables bionic's default zero initialization unless the manifest/compat
        // decision explicitly enables it for this process.
        mallopt(M_BIONIC_ZERO_INIT, 0);
    }

    android_mallopt_gwp_asan_options_t options;
    options.program_name = config.nice_name.c_str();
    switch (config.native_memory_safety_flags & kGwpAsanLevelMask) {
        case kGwpAsanLevelDefault:
            options.desire =
                    android::base::GetBoolProperty("persist.device_config.memory_safety_native."
                                                   "gwp_asan_recoverable_apps",
                                                   true)
                    ? android_mallopt_gwp_asan_options_t::TURN_ON_FOR_APP_SAMPLED_NON_CRASHING
                    : android_mallopt_gwp_asan_options_t::DONT_TURN_ON_UNLESS_OVERRIDDEN;
            break;
        case kGwpAsanLevelLottery:
            options.desire = android_mallopt_gwp_asan_options_t::TURN_ON_WITH_SAMPLING;
            break;
        case kGwpAsanLevelAlways:
            options.desire = android_mallopt_gwp_asan_options_t::TURN_ON_FOR_APP;
            break;
        default:
            options.desire = android_mallopt_gwp_asan_options_t::DONT_TURN_ON_UNLESS_OVERRIDDEN;
            break;
    }
    android_mallopt(M_INITIALIZE_GWP_ASAN, &options, sizeof(options));
}

void SetProcessName(const std::string& process_name) {
    constexpr size_t kTaskNameLength = 15;
    std::string_view name(process_name);
    if (name.size() > kTaskNameLength && name.find('@') == std::string_view::npos &&
        name.find('.') != std::string_view::npos) {
        name.remove_prefix(name.size() - kTaskNameLength);
    }
    std::string task_name(name.substr(0, kTaskNameLength));
    prctl(PR_SET_NAME, task_name.c_str(), 0, 0, 0);
    android::base::SetDefaultTag(task_name);
}

__attribute__((no_stack_protector)) void PreApplicationInit() {
#if defined(__BIONIC__) && !defined(NO_RESET_STACK_PROTECTOR)
    android_reset_stack_guards();
#endif
    // Preserve Zygote's bionic child transition and application decay policy before the child
    // performs any specialization work or allocation-heavy host loading.
    android_mallopt(M_SET_ZYGOTE_CHILD, nullptr, 0);
    mallopt(M_DECAY_TIME, 1);
}

bool Specialize(const Config& config, std::string* error) {
    uint64_t available_capabilities;
    if (!ReadEffectiveCapabilities(&available_capabilities, error)) return false;
    const uint64_t required_capabilities = RequiredLauncherCapabilities();
    if ((available_capabilities & required_capabilities) != required_capabilities) {
        *error =
                StringPrintf("Native launcher lacks specialization capabilities: available=%" PRIx64
                             " required=%" PRIx64,
                             available_capabilities, required_capabilities);
        errno = EPERM;
        return false;
    }
    const uint64_t capabilities = RequestedCapabilities(config);
    if ((available_capabilities & capabilities) != capabilities) {
        *error = StringPrintf("Native launcher cannot grant requested app capabilities: "
                              "available=%" PRIx64 " requested=%" PRIx64,
                              available_capabilities, capabilities);
        errno = EPERM;
        return false;
    }
    if (prctl(PR_SET_KEEPCAPS, 1, 0, 0, 0) != 0) {
        *error = StringPrintf("PR_SET_KEEPCAPS failed: %s", strerror(errno));
        return false;
    }
    if (!SetInheritableCapabilities(capabilities, error) || !DropCapabilityBoundingSet(error) ||
        !android::native_zygote::MountEmulatedStorage(config.uid, config.mount_external, error) ||
        !android::native_zygote::EnsureInAppMountNamespace(error)) {
        return false;
    }
    const int process_group = createProcessGroup(config.uid, getpid());
    if (process_group != 0) {
        *error = StringPrintf("createProcessGroup(%u, %d) failed: %s", config.uid, getpid(),
                              strerror(-process_group));
        return false;
    }
    if (setgroups(config.gids.size(), config.gids.empty() ? nullptr : config.gids.data()) != 0) {
        *error = StringPrintf("setgroups failed: %s", strerror(errno));
        return false;
    }
    if (setresgid(config.gid, config.gid, config.gid) != 0) {
        *error = StringPrintf("setresgid(%u) failed: %s", config.gid, strerror(errno));
        return false;
    }
    android::native_zygote::SetUpSeccompFilter(config.uid);
    if (!SetScheduler(config.top_app, error)) return false;
    if (setresuid(config.uid, config.uid, config.uid) != 0) {
        *error = StringPrintf("setresuid(%u) failed: %s", config.uid, strerror(errno));
        return false;
    }
    const int dumpable = prctl(PR_GET_DUMPABLE, 0, 0, 0, 0);
    if (dumpable < 0) {
        *error = StringPrintf("PR_GET_DUMPABLE failed: %s", strerror(errno));
        return false;
    }
    if (dumpable == 2 && config.uid >= AID_APP_START && prctl(PR_SET_DUMPABLE, 0, 0, 0, 0) != 0) {
        *error = StringPrintf("PR_SET_DUMPABLE failed: %s", strerror(errno));
        return false;
    }
    if ((config.process_flags & kProcessFlagDebuggable) != 0) {
        EnableDebugger();
    }
    if ((config.process_flags & kProcessFlagProfileableFromShell) != 0 &&
        prctl(PR_SET_DUMPABLE, 1, 0, 0, 0) != 0) {
        *error =
                StringPrintf("PR_SET_DUMPABLE for profileable process failed: %s", strerror(errno));
        return false;
    }
    ConfigureNativeMemorySafety(config);
    if (!SetCapabilities(capabilities, error)) return false;
    if (selinux_android_setcontext(config.uid, false, config.se_info.c_str(),
                                   config.nice_name.c_str()) != 0) {
        *error = StringPrintf("selinux_android_setcontext(%u, %s, %s) failed: %s", config.uid,
                              config.se_info.c_str(), config.nice_name.c_str(), strerror(errno));
        return false;
    }
    // The child continues in-place, retaining the final effective/permitted capability set.
    // Do not raise ambient capabilities: there is no exec boundary to carry them across.
    SetProcessName(config.nice_name);
    struct sigaction child_action = {};
    child_action.sa_handler = SIG_DFL;
    sigemptyset(&child_action.sa_mask);
    if (sigaction(SIGCHLD, &child_action, nullptr) != 0) {
        *error = StringPrintf("resetting SIGCHLD failed: %s", strerror(errno));
        return false;
    }
    struct sigaction hup_action = {};
    hup_action.sa_handler = SIG_IGN;
    sigemptyset(&hup_action.sa_mask);
    if (sigaction(SIGHUP, &hup_action, nullptr) != 0) {
        *error = StringPrintf("ignoring SIGHUP failed: %s", strerror(errno));
        return false;
    }
    return true;
}

struct NativeZygoteChild {
    pid_t pid;
    uid_t uid;
    uint64_t start_seq;
    uint64_t generation;
};

#if defined(__aarch64__)
constexpr std::string_view kNativeZygoteInstructionSet = "arm64";
#elif defined(__x86_64__)
constexpr std::string_view kNativeZygoteInstructionSet = "x86_64";
#elif defined(__riscv) && __riscv_xlen == 64
constexpr std::string_view kNativeZygoteInstructionSet = "riscv64";
#else
#error Unsupported Native Zygote instruction set
#endif
constexpr uint32_t kNativeZygoteElfClass = 64;

struct NativeZygoteState {
    int listen_fd = -1;
    int signal_read_fd = -1;
    int signal_write_fd = -1;
    int exit_subscriber_fd = -1;
    std::string socket_name;
    std::string abi_list;
    bool start_system_server = false;
    bool lazy_preload = false;
    uint64_t generation_seed = 0;
    uint64_t next_generation = 0;
    std::map<pid_t, NativeZygoteChild> children;
    std::optional<ZygoteExitEvent> pending_exit;
};

std::unique_ptr<FileDescriptorTable> gOpenFdTable;

[[noreturn]] void ForkFdFailure(std::string error) {
    LOG(FATAL) << "Native Zygote FD failure: " << error;
    _exit(127);
}

std::vector<int> ForkControlDescriptors(const NativeZygoteState& state) {
    std::vector<int> descriptors;
    for (int fd : {state.listen_fd, state.signal_read_fd, state.signal_write_fd,
                   state.exit_subscriber_fd}) {
        if (fd >= 0) descriptors.push_back(fd);
    }
    return descriptors;
}

android_fdsan_error_level PrepareForkDescriptors(const std::vector<int>& ignored) {
    // Called with SIGCHLD blocked, just like ForkCommon: logging must not reopen an unchecked FD.
    __android_log_close();
    AStatsSocket_close();
    if (gOpenFdTable == nullptr) {
        gOpenFdTable.reset(FileDescriptorTable::Create(ignored, ForkFdFailure));
    } else {
        gOpenFdTable->Restat(ignored, ForkFdFailure);
    }
    const android_fdsan_error_level level = android_fdsan_get_error_level();
    // Both original forkSystemServer and forkAndSpecialize use ForkCommon's purge=true default.
    // Preserve its bionic purge/fallback before fork to limit avoidable copy-on-write dirties.
    if (mallopt(M_PURGE_ALL, 0) != 1) mallopt(M_PURGE, 0);
    return level;
}

void RestoreForkDescriptors(const std::vector<int>& detached,
                            android_fdsan_error_level fdsan_level) {
    // Preserve descriptor numbers while severing the child's access to Zygote's transports.
    const int null_fd = open("/dev/null", O_RDWR | O_CLOEXEC);
    if (null_fd < 0) ForkFdFailure("opening /dev/null for child detach failed");
    for (int fd : detached) {
        if (TEMP_FAILURE_RETRY(dup3(null_fd, fd, O_CLOEXEC)) == -1) {
            ForkFdFailure(StringPrintf("detaching control fd %d failed: %s", fd, strerror(errno)));
        }
    }
    close(null_fd);
    gOpenFdTable->ReopenOrDetach(ForkFdFailure);
    android_fdsan_set_error_level(fdsan_level);
}

int gNativeZygoteSignalWriteFd = -1;
volatile sig_atomic_t gNativeSystemServerPid = 0;
void SetChildArgv0(const char* name) {
    if (native_process_set_arg_v0(reinterpret_cast<const uint8_t*>(name), strlen(name)) != 0) {
        LOG(FATAL) << "Process.setArgV0 failed during child startup";
    }
}

void NativeZygoteSigChld(int) {
    const int saved_errno = errno;
    // This check cannot depend on AMS having subscribed to application exit notifications.
    // Like AOSP's SIGCHLD path, a dead system_server immediately brings down its Zygote.
    const pid_t system_server = gNativeSystemServerPid;
    if (system_server > 0) {
        int status;
        if (waitpid(system_server, &status, WNOHANG) == system_server) {
            kill(getpid(), SIGKILL);
            _exit(1);
        }
    }
    const uint8_t value = 1;
    if (gNativeZygoteSignalWriteFd >= 0) {
        ssize_t ignored = write(gNativeZygoteSignalWriteFd, &value, sizeof(value));
        (void)ignored;
    }
    errno = saved_errno;
}

bool IsTerminatedString(const char* value, size_t capacity) {
    return value != nullptr && value[0] != '\0' && strnlen(value, capacity) < capacity;
}

bool ValidateSystemServerPeer(int fd, std::string* error) {
    ucred credentials {};
    socklen_t size = sizeof(credentials);
    if (getsockopt(fd, SOL_SOCKET, SO_PEERCRED, &credentials, &size) != 0 ||
        size != sizeof(credentials) || credentials.uid != AID_SYSTEM || credentials.pid <= 1) {
        *error = "Native Zygote command peer is not system_server UID";
        return false;
    }
    char* context = nullptr;
    if (getpeercon(fd, &context) < 0) {
        *error = StringPrintf("cannot read Native Zygote peer context: %s", strerror(errno));
        return false;
    }
    const bool valid = context != nullptr && std::string_view(context) == kSystemServerContext;
    if (!valid) {
        *error = StringPrintf("Native Zygote peer context is %s, expected %.*s",
                              context == nullptr ? "<null>" : context,
                              static_cast<int>(kSystemServerContext.size()),
                              kSystemServerContext.data());
    }
    freecon(context);
    return valid;
}

bool IsSingleThreaded(std::string* error) {
    DIR* directory = opendir("/proc/self/task");
    if (directory == nullptr) {
        *error = StringPrintf("opening /proc/self/task failed: %s", strerror(errno));
        return false;
    }
    size_t threads = 0;
    while (dirent* entry = readdir(directory)) {
        if (entry->d_name[0] >= '0' && entry->d_name[0] <= '9') ++threads;
    }
    closedir(directory);
    if (threads != 1) {
        *error = StringPrintf("Native Zygote fork rejected with %zu live threads", threads);
        errno = EBUSY;
        return false;
    }
    return true;
}

uint64_t AllocateGeneration(NativeZygoteState* state) {
    uint64_t generation;
    do {
        state->next_generation++;
        generation = state->generation_seed ^ state->next_generation;
    } while (generation == 0);
    return generation;
}

bool SendFrame(int fd, const void* frame, size_t size) {
    ssize_t count;
    do {
        count = send(fd, frame, size, MSG_NOSIGNAL);
    } while (count < 0 && errno == EINTR);
    return count == static_cast<ssize_t>(size);
}

void SendSpawnFailure(int fd, const ZygoteSpawnRequest* request, int status,
                      const std::string& detail,
                      ZygoteSpawnFailureStage failure_stage =
                              ZygoteSpawnFailureStage::kNativeInvariant) {
    ZygoteSpawnResponse response = {
            .header = MakeHeader(ZygoteMessageType::kSpawnResponse, sizeof(response)),
            .status = status > 0 ? status : EINVAL,
            .pid = -1,
            .uid = request == nullptr ? 0 : request->uid,
            .failure_stage = failure_stage,
            .start_seq = request == nullptr ? 0 : request->start_seq,
            .generation = 0,
            .detail = {},
    };
    snprintf(response.detail, sizeof(response.detail), "%s", detail.c_str());
    SendFrame(fd, &response, sizeof(response));
}

bool ConfigFromRequest(const ZygoteSpawnRequest& request, Config* config, std::string* error) {
    if (!HasValidHeader(request, ZygoteMessageType::kSpawnRequest) || request.start_seq == 0 ||
        request.uid < AID_SYSTEM || request.gid != request.uid ||
        request.gids_count > android::native_activity_manager::kMaximumSupplementaryGids ||
        request.target_sdk_version > INT32_MAX || request.mount_external < 0 ||
        request.mount_external > 4 || request.top_app > 1 || request.rlimit_count != 0 ||
        request.reserved != 0 || request.expected_elf_class != kNativeZygoteElfClass ||
        !IsTerminatedString(request.runtime, sizeof(request.runtime)) ||
        !IsTerminatedString(request.nice_name, sizeof(request.nice_name)) ||
        !IsTerminatedString(request.package_name, sizeof(request.package_name)) ||
        !IsTerminatedString(request.se_info, sizeof(request.se_info)) ||
        !IsTerminatedString(request.instruction_set, sizeof(request.instruction_set)) ||
        std::string_view(request.instruction_set) != kNativeZygoteInstructionSet) {
        *error = "invalid Native Zygote spawn frame";
        return false;
    }
    for (size_t index = request.gids_count;
         index < android::native_activity_manager::kMaximumSupplementaryGids; ++index) {
        if (request.gids[index] != 0) {
            *error = "Native Zygote spawn frame has nonzero unused gids";
            return false;
        }
    }
    config->runtime = request.runtime;
    config->nice_name = request.nice_name;
    config->package_name = request.package_name;
    config->uid = request.uid;
    config->gid = request.gid;
    config->gids.assign(request.gids, request.gids + request.gids_count);
    config->se_info = request.se_info;
    config->target_sdk = request.target_sdk_version;
    config->mount_external = request.mount_external;
    config->top_app = request.top_app != 0;
    config->start_seq = request.start_seq;
    config->process_flags = request.process_flags;
    config->native_memory_safety_flags = request.native_memory_safety_flags;
    const uint32_t unknown_memory_safety_flags =
            config->native_memory_safety_flags & ~kKnownNativeMemorySafetyFlags;
    if (unknown_memory_safety_flags != 0) {
        *error = StringPrintf("Native Zygote spawn has unknown memory-safety flags 0x%08" PRIx32,
                              unknown_memory_safety_flags);
        return false;
    }
    const std::string_view runtime(config->runtime);
    const std::string_view package(config->package_name);
    if (runtime != kAppProcessImage || package.empty() ||
        package.find('/') != std::string_view::npos ||
        package.find("..") != std::string_view::npos ||
        (config->process_flags & ~kKnownProcessFlags) != 0 ||
        access(config->runtime.c_str(), R_OK) != 0) {
        *error = "Native Zygote spawn values do not match the installed Framework process host";
        return false;
    }
    return true;
}

[[noreturn]] void RunNativeZygoteChild(const Config& config, int status_fd) {
    std::string error;
    if (!Specialize(config, &error)) {
        ChildFailure(status_fd, errno != 0 ? errno : EPERM, error);
    }
    // Selected non-child-Zygote application path: ART's nativePostForkChild transition.
    native_art_runtime_set_zygote(false);
    std::vector<std::string> arguments = {
            "--nice-name=" + config.nice_name,
            "--package=" + config.package_name,
            "--uid=" + std::to_string(config.uid),
            "--user=" + std::to_string(multiuser_get_user_id(config.uid)),
            "--target-sdk=" + std::to_string(config.target_sdk),
            "--start-seq=" + std::to_string(config.start_seq),
            "--process-flags=" + std::to_string(config.process_flags & kRuntimeProcessFlags),
    };
    SetChildArgv0(config.nice_name.c_str());
    std::vector<const char*> argv;
    for (const std::string& argument : arguments) argv.push_back(argument.c_str());
    // Load the Framework process host only. ActivityThread owns the later Package image load.
    void* image = dlopen(kAppProcessImage, RTLD_NOW | RTLD_GLOBAL);
    if (image == nullptr) {
        ChildFailure(status_fd, ENOEXEC, StringPrintf("loading app_process failed: %s", dlerror()));
    }
    auto entry = reinterpret_cast<decltype(&native_app_process_main)>(
            dlsym(image, "native_app_process_main"));
    if (entry == nullptr) {
        ChildFailure(status_fd, ENOEXEC, "app_process image entry is absent");
    }
    // Reports specialization and host loading, not application readiness. A later child death is
    // delivered through the ordinary generation-bound waitpid path, as after the original fork.
    if (!SendMessage(status_fd, kSpawnMessageHostLoaded, getpid(), 0, {})) _exit(127);
    close(status_fd);
    entry(config.package_name.c_str(), static_cast<uint32_t>(argv.size()), argv.data());
    // Preserve the existing pre-Binder pending error completion until its explicit-result
    // caller migration. Group/attachment teardown is gone; this is the same live OS thread.
    native_thread_peer_handle_pending_failure();
    ::exit(0);
}

bool AwaitNativeZygoteChild(pid_t child, int status_fd, std::string* error) {
    const auto deadline = std::chrono::steady_clock::now() +
            std::chrono::milliseconds(kChildLoadHandshakeTimeoutMillis);
    SpawnMessage message = {};
    bool eof = false;
    if (!ReadChildMessage(status_fd, &message, &eof, error, deadline) || eof ||
        message.magic != kSpawnMessageMagic || message.pid != child ||
        message.type != kSpawnMessageHostLoaded) {
        if (message.type == kSpawnMessageFailure && message.detail[0] != '\0') {
            *error = message.detail;
            errno = message.error;
        }
        return false;
    }
    return true;
}

void HandleSpawn(NativeZygoteState* state, int fd, const ZygoteSpawnRequest& request) {
    Config config;
    std::string error;
    if (!ConfigFromRequest(request, &config, &error) || !IsSingleThreaded(&error)) {
        SendSpawnFailure(fd, &request, errno != 0 ? errno : EINVAL, error);
        return;
    }
    int child_status[2];
    if (pipe2(child_status, O_CLOEXEC) != 0) {
        SendSpawnFailure(fd, &request, errno, "creating Native Zygote child handshake failed");
        return;
    }
    android::base::unique_fd status_read(child_status[0]);
    android::base::unique_fd status_write(child_status[1]);
    sigset_t blocked;
    sigemptyset(&blocked);
    sigaddset(&blocked, SIGCHLD);
    if (sigprocmask(SIG_BLOCK, &blocked, nullptr) != 0) {
        SendSpawnFailure(fd, &request, errno, "blocking SIGCHLD around fork failed");
        return;
    }
    std::vector<int> detached = ForkControlDescriptors(*state);
    detached.push_back(fd);
    detached.push_back(status_read.get());
    std::vector<int> ignored = detached;
    ignored.push_back(status_write.get());
    const android_fdsan_error_level fdsan_level = PrepareForkDescriptors(ignored);
    const pid_t child = fork();
    if (child == 0) {
        PreApplicationInit();
        // The read endpoint is replaced by /dev/null below, so disown its RAII wrapper before
        // fd replacement and fdsan restoration. The parent still owns its independent wrapper.
        (void)status_read.release();
        RestoreForkDescriptors(detached, fdsan_level);
        (void)sigprocmask(SIG_UNBLOCK, &blocked, nullptr);
        RunNativeZygoteChild(config, status_write.release());
    }
    if (child < 0) {
        const int saved_errno = errno;
        (void)sigprocmask(SIG_UNBLOCK, &blocked, nullptr);
        SendSpawnFailure(fd, &request, saved_errno, "forking Native app failed",
                         ZygoteSpawnFailureStage::kForkFailure);
        return;
    }
    status_write.reset();
    NativeZygoteChild record = {
            .pid = child,
            .uid = config.uid,
            .start_seq = config.start_seq,
            .generation = AllocateGeneration(state),
    };
    state->children.emplace(child, record);
    (void)sigprocmask(SIG_UNBLOCK, &blocked, nullptr);
    if (!AwaitNativeZygoteChild(child, status_read.get(), &error)) {
        // Keep the original fork/specialization/host-load failure observable before cleanup.
        // ProcessList may consume the concurrent SIGCHLD before its spawn reply and must not
        // have to infer the cause from a later service-connection timeout.
        LOG(ERROR) << "Native Zygote app start failed: package=" << config.package_name
                   << " uid=" << config.uid << " pid=" << child << ": " << error;
        CleanupFailedChild(config.uid, child);
        state->children.erase(child);
        SendSpawnFailure(fd, &request, errno != 0 ? errno : ECHILD, error);
        return;
    }
    ZygoteSpawnResponse response = {
            .header = MakeHeader(ZygoteMessageType::kSpawnResponse, sizeof(response)),
            .status = 0,
            .pid = child,
            .uid = config.uid,
            .failure_stage = ZygoteSpawnFailureStage::kNativeInvariant,
            .start_seq = config.start_seq,
            .generation = record.generation,
            .detail = {},
    };
    if (!SendFrame(fd, &response, sizeof(response))) {
        CleanupFailedChild(config.uid, child);
        state->children.erase(child);
    }
}

const NativeZygoteChild* FindChild(const NativeZygoteState& state,
                                   const ZygoteProcessRequest& request) {
    const auto found = state.children.find(request.pid);
    if (found == state.children.end()) return nullptr;
    const NativeZygoteChild& child = found->second;
    if (child.uid != request.uid || child.start_seq != request.start_seq ||
        (request.generation != 0 && child.generation != request.generation)) {
        return nullptr;
    }
    return &child;
}

void HandleProcessOperation(NativeZygoteState* state, int fd,
                            const ZygoteProcessRequest& request) {
    const bool valid_header =
            HasValidHeader(request, ZygoteMessageType::kValidateRequest) ||
            HasValidHeader(request, ZygoteMessageType::kKillRequest);
    const bool valid_request = valid_header && request.pid > 0 && request.start_seq != 0;
    const NativeZygoteChild* child = valid_request ? FindChild(*state, request) : nullptr;
    int status = child == nullptr ? ESRCH : 0;
    uint64_t generation = child == nullptr ? 0 : child->generation;
    std::string detail;
    if (status == 0 && request.header.type == ZygoteMessageType::kKillRequest &&
        kill(child->pid, SIGKILL) != 0 && errno != ESRCH) {
        status = errno;
        detail = StringPrintf("signalling Native app generation failed: %s", strerror(errno));
    }
    ZygoteOperationResponse response = {
            .header = MakeHeader(ZygoteMessageType::kOperationResponse, sizeof(response)),
            .status = status,
            .reserved = 0,
            .generation = generation,
            .detail = {},
    };
    snprintf(response.detail, sizeof(response.detail), "%s", detail.c_str());
    SendFrame(fd, &response, sizeof(response));
}

bool HandlePeer(NativeZygoteState* state, int fd) {
    std::string error;
    if (!ValidateSystemServerPeer(fd, &error)) {
        LOG(ERROR) << error;
        return false;
    }
    ZygoteFrameHeader header {};
    ssize_t count = recv(fd, &header, sizeof(header), MSG_PEEK);
    if (count != static_cast<ssize_t>(sizeof(header)) ||
        header.magic != android::native_activity_manager::kNativeZygoteMagic ||
        header.version != android::native_activity_manager::kNativeZygoteProtocolVersion ||
        header.reserved != 0) {
        SendSpawnFailure(fd, nullptr, EPROTO, "malformed Native Zygote frame header");
        return false;
    }
    if (header.type == ZygoteMessageType::kAbiListQuery && header.size == sizeof(header)) {
        ZygoteFrameHeader request {};
        if (recv(fd, &request, sizeof(request), MSG_TRUNC) !=
            static_cast<ssize_t>(sizeof(request))) return false;
        android::native_activity_manager::ZygoteAbiListResponse response {};
        response.header = MakeHeader(ZygoteMessageType::kAbiListResponse, sizeof(response));
        snprintf(response.abi_list, sizeof(response.abi_list), "%s", state->abi_list.c_str());
        SendFrame(fd, &response, sizeof(response));
    } else if (header.type == ZygoteMessageType::kSpawnRequest && header.size == sizeof(ZygoteSpawnRequest)) {
        ZygoteSpawnRequest request {};
        if (recv(fd, &request, sizeof(request), MSG_WAITALL) ==
            static_cast<ssize_t>(sizeof(request))) {
            HandleSpawn(state, fd, request);
        }
    } else if ((header.type == ZygoteMessageType::kValidateRequest ||
                header.type == ZygoteMessageType::kKillRequest) &&
               header.size == sizeof(ZygoteProcessRequest)) {
        ZygoteProcessRequest request {};
        if (recv(fd, &request, sizeof(request), MSG_WAITALL) ==
            static_cast<ssize_t>(sizeof(request))) {
            HandleProcessOperation(state, fd, request);
        }
    } else if (header.type == ZygoteMessageType::kSubscribeExits &&
               header.size == sizeof(ZygoteSubscribeRequest)) {
        ZygoteSubscribeRequest request {};
        ucred credentials {};
        socklen_t size = sizeof(credentials);
        if (recv(fd, &request, sizeof(request), MSG_WAITALL) !=
                    static_cast<ssize_t>(sizeof(request)) ||
            !HasValidHeader(request, ZygoteMessageType::kSubscribeExits) ||
            getsockopt(fd, SOL_SOCKET, SO_PEERCRED, &credentials, &size) != 0 ||
            size != sizeof(credentials) || request.reserved != 0 ||
            request.subscriber_pid != static_cast<uint32_t>(credentials.pid)) {
            return false;
        }
        ZygoteOperationResponse response = {
                .header = MakeHeader(ZygoteMessageType::kSubscribeResponse, sizeof(response)),
                .status = state->exit_subscriber_fd >= 0 ? EBUSY : 0,
                .reserved = 0,
                .generation = state->generation_seed,
                .detail = {},
        };
        if (response.status != 0) {
            snprintf(response.detail, sizeof(response.detail), "%s",
                     "Native Zygote already has its sole ProcessList exit subscriber");
        }
        if (!SendFrame(fd, &response, sizeof(response))) return false;
        if (response.status != 0) return false;
        state->exit_subscriber_fd = fd;
        return true;
    }
    return false;
}

[[noreturn]] void ShutdownForSystemServerLoss(NativeZygoteState* state,
                                               const char* detail) {
    LOG(ERROR) << "Native Zygote lost its sole ProcessList authority: " << detail;
    for (const auto& [pid, child] : state->children) {
        (void)kill(pid, SIGKILL);
        (void)killProcessGroup(child.uid, pid, SIGKILL);
    }
    for (const auto& [pid, child] : state->children) {
        (void)child;
        int status;
        pid_t result;
        do {
            result = waitpid(pid, &status, 0);
        } while (result < 0 && errno == EINTR);
    }
    _exit(1);
}

bool DeliverExit(NativeZygoteState* state, const ZygoteExitEvent& event) {
    if (state->exit_subscriber_fd < 0) {
        state->pending_exit = event;
        return false;
    }
    ssize_t count;
    do {
        count = send(state->exit_subscriber_fd, &event, sizeof(event),
                     MSG_NOSIGNAL | MSG_DONTWAIT);
    } while (count < 0 && errno == EINTR);
    if (count == static_cast<ssize_t>(sizeof(event))) return true;
    if (count < 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) {
        state->pending_exit = event;
        return false;
    }
    ShutdownForSystemServerLoss(state, "exit status stream closed during delivery");
}

void ReapChildren(NativeZygoteState* state) {
    if (state->exit_subscriber_fd < 0 || state->pending_exit.has_value()) return;
    while (true) {
        int status = 0;
        const pid_t pid = waitpid(-1, &status, WNOHANG);
        if (pid == 0 || (pid < 0 && errno == ECHILD)) return;
        if (pid < 0) {
            if (errno == EINTR) continue;
            LOG(ERROR) << "Native Zygote waitpid failed: " << strerror(errno);
            return;
        }
        if (pid == gNativeSystemServerPid) {
            kill(getpid(), SIGKILL);
            _exit(1);
        }
        const auto found = state->children.find(pid);
        if (found == state->children.end()) {
            LOG(ERROR) << "Native Zygote reaped unregistered child " << pid;
            continue;
        }
        const NativeZygoteChild child = found->second;
        state->children.erase(found);
        if (WIFEXITED(status) && WEXITSTATUS(status) == 0) {
            LOG(INFO) << "Native Zygote app child exited: pid=" << pid
                      << " uid=" << child.uid << " startSeq=" << child.start_seq
                      << " waitStatus=" << status;
        } else {
            LOG(ERROR) << "Native Zygote app child exited: pid=" << pid
                       << " uid=" << child.uid << " startSeq=" << child.start_seq
                       << " waitStatus=" << status;
        }
        ZygoteExitEvent event = {
                .header = MakeHeader(ZygoteMessageType::kExitEvent, sizeof(event)),
                .pid = pid,
                .uid = child.uid,
                .start_seq = child.start_seq,
                .generation = child.generation,
                .wait_status = status,
                .reserved = 0,
        };
        const bool delivered = DeliverExit(state, event);
        if (!delivered) return;
    }
}

bool ParseZygoteArguments(int argc, char** argv, NativeZygoteState* state) {
    if ((argc < 4 || argc > 6) || strcmp(argv[1], "--zygote") != 0) return false;
    for (int index = 2; index < argc; ++index) {
        std::string_view argument(argv[index]);
        if (argument == "--start-system-server" && !state->start_system_server) {
            state->start_system_server = true;
        } else if (argument == "--enable-lazy-preload" && !state->lazy_preload) {
            state->lazy_preload = true;
        } else if (auto value = ValueFor(argument, "--socket-name")) state->socket_name = *value;
        else if (auto value = ValueFor(argument, "--abi-list")) state->abi_list = *value;
        else {
            return false;
        }
    }
    return (!state->start_system_server ||
            state->socket_name == android::native_activity_manager::kPrimaryNativeZygoteSocket) &&
            (state->socket_name == android::native_activity_manager::kPrimaryNativeZygoteSocket ||
            state->socket_name == android::native_activity_manager::kSecondaryNativeZygoteSocket) &&
            !state->abi_list.empty() && state->abi_list.size() < 256 &&
            !(state->start_system_server && state->lazy_preload);
}

bool ForkSystemServer(const NativeZygoteState& state) {
    sigset_t blocked;
    sigset_t previous;
    sigemptyset(&blocked);
    sigaddset(&blocked, SIGCHLD);
    if (sigprocmask(SIG_BLOCK, &blocked, &previous) != 0) return false;
    const std::vector<int> detached = ForkControlDescriptors(state);
    const android_fdsan_error_level fdsan_level = PrepareForkDescriptors(detached);
    const pid_t pid = fork();
    if (pid == 0) {
        PreApplicationInit();
        RestoreForkDescriptors(detached, fdsan_level);
        gNativeSystemServerPid = 0;
        gNativeZygoteSignalWriteFd = -1;
        struct sigaction action = {};
        action.sa_handler = SIG_DFL;
        sigemptyset(&action.sa_mask);
        if (sigaction(SIGCHLD, &action, nullptr) != 0 ||
            sigprocmask(SIG_SETMASK, &previous, nullptr) != 0) _exit(127);
        char identity_error[256] = {};
        if (native_system_server_restrict_launcher_capabilities(identity_error,
                                                               sizeof(identity_error)) != 0 ||
            selinux_android_setcontext(AID_SYSTEM, true, nullptr, "system_server") != 0) {
            LOG(ERROR) << "system_server specialization failed: " << identity_error;
            _exit(127);
        }
        // SpecializeCommon names the main thread before the post-fork system-server hook.
        SetProcessName("system_server");
        // ART's SetAsSystemServer before the system_server managed entry.
        native_art_runtime_set_zygote(false);
        // AOSP SpecializeCommon transitions after the system-server post-fork hook, while
        // still single-threaded, before generic child hooks and the SystemServer entry.
        // The startup domain is not authorized as a Zygote client; never accept it instead.
        if (selinux_android_setcon(kSystemServerContext.data()) != 0) {
            LOG(FATAL) << "selinux_android_setcon(" << kSystemServerContext
                       << ") failed: " << strerror(errno);
        }
        // ZygoteInit.forkSystemServer waits in the specialized child, before the host entry.
        // The original condition compares the complete device and current Zygote ABI lists.
        if (android::base::GetProperty("ro.product.cpu.abilist", "") != state.abi_list) {
            if (void* failure = native_zygote_wait_for_connection(
                        android::native_activity_manager::kSecondaryNativeZygoteSocket)) {
                native_zygote_wait_pend_failure(failure);
                // Match the existing escaped-startup boundary below: uncaught dispatch,
                // the same pending dispatch and final producer release precede process exit.
                // Never continue into SystemServer after a thrown Slog.wtf failure.
                native_thread_peer_handle_pending_failure();
                ::exit(0);
            }
        }
        // AndroidRuntime.setArgv0 updates the entire original argv block and bionic's progname.
        // Do this only in the forked child; the parent retains its Zygote arguments.
        SetChildArgv0("system_server");
#if defined(__LP64__)
        constexpr const char* kSystemServerImage = "/system/lib64/libnative_system_server_image.so";
#else
        constexpr const char* kSystemServerImage = "/system/lib/libnative_system_server_image.so";
#endif
        // Do not exec: the child must retain the preloaded address space and shared runtime.
        // Loading this one host image does not itself implement the still-pending preload.
        char* load_error = nullptr;
        void* image = android::OpenNativeLibraryForPlatformArtifact(
                kSystemServerImage, RTLD_NOW | RTLD_GLOBAL, &load_error);
        if (image == nullptr) {
            LOG(ERROR) << "loading system_server image failed: "
                       << (load_error == nullptr ? "unknown native loader error" : load_error);
            android::NativeLoaderFreeErrorMessage(load_error);
            _exit(127);
        }
        android::NativeLoaderFreeErrorMessage(load_error);
        auto entry = reinterpret_cast<void (*)()>(dlsym(image, "native_system_server_main"));
        if (entry == nullptr) {
            LOG(ERROR) << "system_server image entry is absent: " << dlerror();
            _exit(127);
        }
        const auto read_only = android::GetReadOnlyImagePages(android::base::GetBoolProperty(
                "ro.boot.native_services_readonly_demand_read", false)
                ? android::ReadOnlyImagePages::Demand : android::ReadOnlyImagePages::DiscardMappings);
        android::AdviseNativeImagePages("libnative_system_server_image.so", 0, true, read_only,
                                        kSystemServerImage);
        entry();
        // Same original pre-Binder startup-exception return as the application child above.
        native_thread_peer_handle_pending_failure();
        ::exit(0);
    }
    if (pid > 0) gNativeSystemServerPid = pid;
    const int saved_errno = errno;
    if (sigprocmask(SIG_SETMASK, &previous, nullptr) != 0) return false;
    if (pid < 0) {
        errno = saved_errno;
        return false;
    }
    // Close the publication/early-death window even if SIGCHLD was consumed before publication.
    int status;
    if (waitpid(pid, &status, WNOHANG) == pid) {
        kill(getpid(), SIGKILL);
        _exit(1);
    }
    if (UsePerAppMemcg() && !SetTaskProfiles(pid, {"SystemMemoryProcess"})) {
        LOG(ERROR) << "could not assign system_server to SystemMemoryProcess";
    }
    return true;
}

int NativeZygoteMain(int argc, char** argv) {
    // This executable only implements the original Zygote (empty AppRuntime.mClassName)
    // launch mode. Preserve its onExit cleanup in this original launcher owner.
    native_android_runtime_set_on_exit([](int) {
        android::IPCThreadState::self()->stopProcess();
        android::hardware::IPCThreadState::self()->stopProcess();
    });
    native_art_runtime_set_exit_hook(native_android_runtime_exit);
    // Original Runtime is created with -Xzygote before entering ZygoteInit.main.
    native_art_runtime_set_zygote(true);
    NativeZygoteState state;
    if (!ParseZygoteArguments(argc, argv, &state) || getuid() != 0 || getgid() != 0 ||
        getppid() != 1) {
        LOG(ERROR) << "Native Zygote requires an exact init-owned ABI/socket configuration";
        return 127;
    }
    // Original JavaVMExt construction initializes the shared native loader before VM
    // native-method registration. Keep this mature library prerequisite without a VM.
    android::InitializeNativeLoader();
    // Original Runtime::InitNativeMethods -> libjavacore registration performs this before
    // entering ZygoteInit. Keep the mature libandroidio signal/monitor owner in its APEX,
    // initialized once before preload and fork; both child kinds inherit the handler.
    // ART's main native thread exists before library registration/preload. Retain its native
    // interrupt/monitor peer in one shared runtime, inherited across the single-threaded fork.
    const void* main_thread = native_thread_current_acquire();
    native_thread_release(main_thread); // The original peer retains it through actual thread exit.
    // Preserve Android's selected locale input and original byte limit. Java classpaths,
    // VM metadata and dalvik.vm.extra-opts are not Native startup prerequisites.
    const std::string runtime_locale = android::readLocale().substr(0, PROPERTY_VALUE_MAX);
    async_close_monitor_static_init();
    // libopenjdk OnLoad registers System before other registrations that can initialize it;
    // NativeThread registration follows later. Preserve that order after libjavacore's
    // monitor initialization and before NIO/preload/fork. Full System readiness is pending.
    const auto properties = native_system_initialize_android_properties(runtime_locale.c_str());
    if (properties.phase != 0) {
        LOG(ERROR) << "Native System property initialization failed: phase=" << properties.phase
                   << " code=" << properties.result.code << " errno=" << properties.result.error_number
                   << " index=" << properties.result.index;
        return 127;
    }
    native_system_streams_initialize_defaults();
    // Runtime::InitNativeMethods then loads libopenjdk: OnLoad registers NativeThread and
    // installs its original NIO signal handler before Zygote preload. Children inherit it.
    if (native_nio_thread_initialize() < 0) {
        PLOG(ERROR) << "Native Zygote NIO thread signal initialization failed";
        return 127;
    }
    android::native_zygote::InitializeSecurity();
    std::string storage_error;
    if (!android::native_zygote::InitializeStorage(&storage_error)) {
        LOG(ERROR) << storage_error;
        return 127;
    }
    if (!SetTaskProfiles(0, {})) {
        LOG(ERROR) << "Native Zygote SetTaskProfiles initialization failed";
        return 127;
    }
    state.listen_fd = android_get_control_socket(state.socket_name.c_str());
    int socket_type = 0;
    socklen_t socket_type_size = sizeof(socket_type);
    if (state.listen_fd < 0 ||
        getsockopt(state.listen_fd, SOL_SOCKET, SO_TYPE, &socket_type, &socket_type_size) != 0 ||
        socket_type != SOCK_SEQPACKET || listen(state.listen_fd, 8) != 0) {
        LOG(ERROR) << "Native Zygote did not receive its init SOCK_SEQPACKET";
        return 127;
    }
    int signal_pipe[2];
    if (pipe2(signal_pipe, O_CLOEXEC | O_NONBLOCK) != 0) return 127;
    state.signal_read_fd = signal_pipe[0];
    state.signal_write_fd = signal_pipe[1];
    gNativeZygoteSignalWriteFd = state.signal_write_fd;
    if (getrandom(&state.generation_seed, sizeof(state.generation_seed), 0) !=
                static_cast<ssize_t>(sizeof(state.generation_seed)) ||
        state.generation_seed == 0) {
        state.generation_seed =
                static_cast<uint64_t>(getpid()) << 32 ^ static_cast<uint64_t>(time(nullptr));
    }
    struct sigaction action = {};
    action.sa_handler = NativeZygoteSigChld;
    sigemptyset(&action.sa_mask);
    action.sa_flags = SA_RESTART | SA_NOCLDSTOP;
    if (sigaction(SIGCHLD, &action, nullptr) != 0) return 127;
    signal(SIGHUP, SIG_IGN);
    // ZygoteInit.main's no-thread section starts before setpgid and lasts through preload.
    native_art_runtime_set_zygote_no_thread_section(true);
    if (setpgid(0, 0) != 0) {
        PLOG(ERROR) << "Failed to setpgid(0,0)";
        return 127;
    }
    // Original preloaded-class slot, before resource preload and child fork. The Zygote
    // owner preserves temporary credentials and initializes the same shared Framework DSOs.
    if (!state.lazy_preload && !native_zygote_preload_framework()) return 127;
    // Original resource RuntimeException catch remains in the prefork owner. An escaping
    // Throwable has already passed ZygoteInit.main's catch; closeServerSocket precedes
    // AndroidRuntime's existing detach/uncaught return. No fork/readiness follows failure.
    if (!state.lazy_preload && !native_zygote_preload_resources()) {
        if (state.listen_fd >= 0 && close(state.listen_fd) != 0) {
            PLOG(ERROR) << "Zygote:  error closing descriptor";
        }
        state.listen_fd = -1;
        native_thread_peer_handle_pending_failure();
        return 0;
    }
    if (!state.lazy_preload) {
        android::GraphicBufferMapper::preloadHal();
        if (!android::base::GetBoolProperty("ro.zygote.disable_gl_preload", false)) {
            zygote_preload_graphics();
            const auto egl_driver = android::base::GetProperty(
                    "persist.graphics.egl", android::base::GetProperty("ro.hardware.egl", ""));
            if (egl_driver == "angle") {
                // Android's EGL loader selects Vulkan when using ANGLE.
                // Reuse the Vulkan Zygote preload without initializing EGL.
                uint32_t api_version = 0;
                (void)vkEnumerateInstanceVersion(&api_version);
            }
        }
    }
    // Original stopZygoteNoThreadCreation, after preload and before child creation. Remaining
    // startup/GC-independent initialization is not claimed complete by this transition.
    native_art_runtime_set_zygote_no_thread_section(false);
    if (state.start_system_server && !ForkSystemServer(state)) {
        PLOG(ERROR) << "Native Zygote could not fork system_server";
        return 127;
    }
    while (true) {
        pollfd fds[3] = {
                {.fd = state.listen_fd, .events = POLLIN, .revents = 0},
                {.fd = state.signal_read_fd, .events = POLLIN, .revents = 0},
                {.fd = state.exit_subscriber_fd,
                 .events = static_cast<short>(POLLIN | POLLHUP | POLLERR |
                                              (state.pending_exit.has_value() ? POLLOUT : 0)),
                 .revents = 0},
        };
        int result;
        do {
            result = poll(fds, state.exit_subscriber_fd >= 0 ? 3 : 2, -1);
        } while (result < 0 && errno == EINTR);
        if (result < 0) return 127;
        if ((fds[2].revents & (POLLIN | POLLHUP | POLLERR | POLLNVAL)) != 0) {
            ShutdownForSystemServerLoss(&state, "exit subscription fd closed or violated protocol");
        }
        if ((fds[0].revents & POLLIN) != 0) {
            android::base::unique_fd peer(accept4(state.listen_fd, nullptr, nullptr, SOCK_CLOEXEC));
            if (peer.get() >= 0 && HandlePeer(&state, peer.get())) (void)peer.release();
        }
        if (state.exit_subscriber_fd >= 0 && state.pending_exit.has_value()) {
            const ZygoteExitEvent event = *state.pending_exit;
            state.pending_exit.reset();
            DeliverExit(&state, event);
        }
        if ((fds[1].revents & POLLIN) != 0) {
            uint8_t buffer[64];
            while (read(state.signal_read_fd, buffer, sizeof(buffer)) > 0) {}
        }
        ReapChildren(&state);
    }
}

} // namespace

int main(int argc, char** argv) {
    native_android_runtime_set_argument_block(argv[0],
            reinterpret_cast<uintptr_t>(argv[argc - 1]) + strlen(argv[argc - 1]) + 1 -
            reinterpret_cast<uintptr_t>(argv[0]));
    android::base::InitLogging(argv, android::base::LogdLogger());
    // Framework is linked by the launcher before main. Forked apps inherit its VMA advice.
#if defined(__LP64__)
    constexpr const char* kFrameworkImage = "/system/lib64/libnative_framework.dylib.so";
#else
    constexpr const char* kFrameworkImage = "/system/lib/libnative_framework.dylib.so";
#endif
    android::AdviseNativeImagePages("libnative_framework.dylib.so", 0, true,
                                    android::GetReadOnlyImagePages(), kFrameworkImage);
    return NativeZygoteMain(argc, argv);
}
