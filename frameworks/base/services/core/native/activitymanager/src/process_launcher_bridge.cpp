// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <android-base/stringprintf.h>
#include <android-base/unique_fd.h>
#include <elf.h>
#include <errno.h>
#include <fcntl.h>
#include <native_activity_manager/process_launcher_protocol.h>
#include <poll.h>
#include <selinux/selinux.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <unistd.h>

#include <chrono>
#include <string>

namespace {

using android::native_activity_manager::HasValidHeader;
using android::native_activity_manager::kMaximumSupplementaryGids;
using android::native_activity_manager::kNativeZygoteProtocolVersion;
using android::native_activity_manager::kPrimaryNativeZygoteSocket;
using android::native_activity_manager::kSecondaryNativeZygoteSocket;
using android::native_activity_manager::kZygoteHandshakeTimeoutMillis;
using android::native_activity_manager::MakeHeader;
using android::native_activity_manager::SpawnFailureStage;
using android::native_activity_manager::ZygoteExitEvent;
using android::native_activity_manager::ZygoteMessageType;
using android::native_activity_manager::ZygoteOperationResponse;
using android::native_activity_manager::ZygoteProcessRequest;
using android::native_activity_manager::ZygoteSpawnRequest;
using android::native_activity_manager::ZygoteSpawnResponse;
using android::native_activity_manager::ZygoteSpawnFailureStage;
using android::native_activity_manager::ZygoteSubscribeRequest;

constexpr char kZygoteContext[] = "u:r:zygote:s0";

void SetError(char* output, size_t capacity, const std::string& message) {
    if (output == nullptr || capacity == 0) return;
    snprintf(output, capacity, "%s", message.c_str());
}

void SocketFailure(int32_t* stage, SpawnFailureStage value, int error,
                   char* output, size_t capacity) {
    if (stage == nullptr) return;
    *stage = static_cast<int32_t>(value);
    // jniThrowIOException's actual syscall message, not a Native diagnostic
    // subsequently parsed or used to infer an exception class.
    SetError(output, capacity, strerror(error));
}

bool CopyField(char* output, size_t capacity, const char* value, const char* label, char* error,
               size_t error_capacity) {
    if (value == nullptr || value[0] == '\0' || strnlen(value, capacity) >= capacity) {
        SetError(error, error_capacity,
                 android::base::StringPrintf("invalid or oversized %s", label));
        return false;
    }
    snprintf(output, capacity, "%s", value);
    return true;
}

bool IsTerminatedField(const char* value, size_t capacity) {
    return value != nullptr && strnlen(value, capacity) < capacity;
}

int ExpectedElfMachine(const char* instruction_set) {
    if (strcmp(instruction_set, "arm") == 0) return EM_ARM;
    if (strcmp(instruction_set, "arm64") == 0) return EM_AARCH64;
    if (strcmp(instruction_set, "x86") == 0) return EM_386;
    if (strcmp(instruction_set, "x86_64") == 0) return EM_X86_64;
    if (strcmp(instruction_set, "riscv64") == 0) return EM_RISCV;
    return EM_NONE;
}

int ValidateElfArtifact(const char* path, const char* instruction_set, int expected_elf_class,
                        char* error, size_t error_capacity) {
    const int expected_class = expected_elf_class == 32 ? ELFCLASS32
            : expected_elf_class == 64                  ? ELFCLASS64
                                                        : ELFCLASSNONE;
    const int expected_machine = ExpectedElfMachine(instruction_set);
    if (expected_class == ELFCLASSNONE || expected_machine == EM_NONE) {
        SetError(error, error_capacity,
                 android::base::StringPrintf("unsupported Package ISA %s/ELF%d", instruction_set,
                                             expected_elf_class));
        return EINVAL;
    }
    android::base::unique_fd descriptor(open(path, O_RDONLY | O_CLOEXEC | O_NOFOLLOW));
    if (descriptor.get() < 0) {
        const int saved_errno = errno;
        SetError(error, error_capacity,
                 android::base::StringPrintf("open Native app runtime %s failed: %s", path,
                                             strerror(saved_errno)));
        return saved_errno;
    }
    struct stat metadata {};
    if (fstat(descriptor.get(), &metadata) != 0 || !S_ISREG(metadata.st_mode)) {
        const int saved_errno = errno != 0 ? errno : EINVAL;
        SetError(error, error_capacity, "Native app runtime is not a regular installed ELF");
        return saved_errno;
    }
    unsigned char header[20] = {};
    ssize_t count;
    do {
        count = pread(descriptor.get(), header, sizeof(header), 0);
    } while (count < 0 && errno == EINTR);
    if (count != static_cast<ssize_t>(sizeof(header)) || memcmp(header, ELFMAG, SELFMAG) != 0 ||
        header[EI_VERSION] != EV_CURRENT || header[EI_CLASS] != expected_class ||
        (header[EI_DATA] != ELFDATA2LSB && header[EI_DATA] != ELFDATA2MSB)) {
        SetError(error, error_capacity, "Native app runtime ELF header does not match Package ABI");
        return ENOEXEC;
    }
    const bool little_endian = header[EI_DATA] == ELFDATA2LSB;
    const auto word = [&](size_t offset) {
        return little_endian ? static_cast<uint16_t>(header[offset]) |
                        static_cast<uint16_t>(header[offset + 1]) << 8
                             : static_cast<uint16_t>(header[offset]) << 8 |
                        static_cast<uint16_t>(header[offset + 1]);
    };
    if ((word(16) != ET_EXEC && word(16) != ET_DYN) || word(18) != expected_machine) {
        SetError(error, error_capacity, "Native app runtime ELF type/machine does not match Package ABI");
        return ENOEXEC;
    }
    return 0;
}

bool IsKnownSocket(const char* socket_name) {
    return socket_name != nullptr &&
            (strcmp(socket_name, kPrimaryNativeZygoteSocket) == 0 ||
             strcmp(socket_name, kSecondaryNativeZygoteSocket) == 0);
}

int ConnectZygote(const char* socket_name, char* error, size_t error_capacity,
                 int32_t* spawn_failure_stage = nullptr) {
    if (!IsKnownSocket(socket_name)) {
        SetError(error, error_capacity, "unknown Native Zygote ABI socket");
        return -EINVAL;
    }
    android::base::unique_fd socket_fd(socket(AF_UNIX, SOCK_SEQPACKET | SOCK_CLOEXEC, 0));
    if (socket_fd.get() < 0) {
        const int saved_errno = errno;
        SetError(error, error_capacity,
                 android::base::StringPrintf("create Native Zygote socket failed: %s",
                                             strerror(saved_errno)));
        SocketFailure(spawn_failure_stage, SpawnFailureStage::kSocketCreateIo, saved_errno,
                      error, error_capacity);
        return -saved_errno;
    }
    sockaddr_un address = {.sun_family = AF_UNIX};
    const int written = snprintf(address.sun_path, sizeof(address.sun_path), "/dev/socket/%s",
                                 socket_name);
    if (written <= 0 || static_cast<size_t>(written) >= sizeof(address.sun_path)) {
        SetError(error, error_capacity, "Native Zygote socket path is oversized");
        return -ENAMETOOLONG;
    }
    if (connect(socket_fd.get(), reinterpret_cast<sockaddr*>(&address), sizeof(address)) != 0) {
        const int saved_errno = errno != 0 ? errno : ENAMETOOLONG;
        SetError(error, error_capacity,
                 android::base::StringPrintf("connect Native Zygote %s failed: %s", socket_name,
                                             strerror(saved_errno)));
        SocketFailure(spawn_failure_stage, SpawnFailureStage::kConnectIo, saved_errno,
                      error, error_capacity);
        return -saved_errno;
    }
    ucred credentials {};
    socklen_t credentials_size = sizeof(credentials);
    if (getsockopt(socket_fd.get(), SOL_SOCKET, SO_PEERCRED, &credentials, &credentials_size) != 0 ||
        credentials_size != sizeof(credentials) || credentials.uid != 0 || credentials.pid <= 1) {
        SetError(error, error_capacity, "Native Zygote peer is not a root direct init service");
        return -EPERM;
    }
    char* context = nullptr;
    if (getpeercon(socket_fd.get(), &context) < 0 || context == nullptr ||
        strcmp(context, kZygoteContext) != 0) {
        SetError(error, error_capacity,
                 android::base::StringPrintf("Native Zygote peer context is %s, expected %s",
                                             context == nullptr ? "<unavailable>" : context,
                                             kZygoteContext));
        if (context != nullptr) freecon(context);
        return -EPERM;
    }
    freecon(context);
    timeval timeout = {
            .tv_sec = kZygoteHandshakeTimeoutMillis / 1000,
            .tv_usec = (kZygoteHandshakeTimeoutMillis % 1000) * 1000,
    };
    if (setsockopt(socket_fd.get(), SOL_SOCKET, SO_RCVTIMEO, &timeout, sizeof(timeout)) != 0 ||
        setsockopt(socket_fd.get(), SOL_SOCKET, SO_SNDTIMEO, &timeout, sizeof(timeout)) != 0) {
        const int saved_errno = errno;
        SetError(error, error_capacity,
                 android::base::StringPrintf("configure Native Zygote timeout failed: %s",
                                             strerror(saved_errno)));
        return -saved_errno;
    }
    return socket_fd.release();
}

template <typename Request, typename Response>
int Transact(const char* socket_name, const Request& request, Response* response,
             ZygoteMessageType response_type, char* error, size_t error_capacity,
             int32_t* spawn_failure_stage = nullptr) {
    const int connected = ConnectZygote(socket_name, error, error_capacity, spawn_failure_stage);
    if (connected < 0) return -connected;
    android::base::unique_fd socket_fd(connected);
    ssize_t count;
    do {
        count = send(socket_fd.get(), &request, sizeof(request), MSG_NOSIGNAL);
    } while (count < 0 && errno == EINTR);
    if (count != static_cast<ssize_t>(sizeof(request))) {
        const int saved_errno = errno != 0 ? errno : EPROTO;
        SetError(error, error_capacity, "Native Zygote request write was incomplete");
        SocketFailure(spawn_failure_stage, SpawnFailureStage::kWriteIo, saved_errno,
                      error, error_capacity);
        return saved_errno;
    }
    do {
        count = recv(socket_fd.get(), response, sizeof(*response), MSG_WAITALL);
    } while (count < 0 && errno == EINTR);
    if (count != static_cast<ssize_t>(sizeof(*response))) {
        const int saved_errno = count < 0 && errno != 0 ? errno : EPROTO;
        SetError(error, error_capacity, "Native Zygote returned a malformed response frame");
        SocketFailure(spawn_failure_stage, count < 0 ? SpawnFailureStage::kReadIo
                                                    : SpawnFailureStage::kReadEof,
                      saved_errno, error, error_capacity);
        return saved_errno;
    }
    if (!HasValidHeader(*response, response_type)) {
        SetError(error, error_capacity, "Native Zygote returned a malformed response frame");
        return EPROTO;
    }
    return 0;
}

} // namespace

extern "C" int native_activity_manager_spawn_app_process(
        const char* socket_name, const char* runtime_path, const char* expected_instruction_set,
        int expected_elf_class, const char* process_name, const char* package_name, uint32_t uid,
        const uint32_t* gids, size_t gids_count, const char* se_info, int target_sdk_version,
        int mount_external, int top_app, uint64_t start_seq, uint32_t process_flags,
        uint32_t native_memory_safety_flags, int* out_pid, uint64_t* out_generation, char* error,
        size_t error_capacity, int32_t* out_failure_stage) {
    if (out_failure_stage == nullptr) return EINVAL;
    *out_failure_stage = static_cast<int32_t>(SpawnFailureStage::kNativeInvariant);
    if (out_pid == nullptr || out_generation == nullptr || start_seq == 0 || uid == 0 ||
        target_sdk_version < 0 || mount_external < 0 || mount_external > 4 ||
        gids_count > kMaximumSupplementaryGids || (gids_count != 0 && gids == nullptr)) {
        SetError(error, error_capacity, "invalid Native Zygote spawn argument");
        return EINVAL;
    }
    *out_pid = -1;
    *out_generation = 0;
    int status = ValidateElfArtifact(runtime_path, expected_instruction_set, expected_elf_class,
                                     error, error_capacity);
    if (status != 0) return status;
    ZygoteSpawnRequest request {};
    request.header = MakeHeader(ZygoteMessageType::kSpawnRequest, sizeof(request));
    request.start_seq = start_seq;
    request.uid = uid;
    request.gid = uid;
    request.gids_count = gids_count;
    request.target_sdk_version = target_sdk_version;
    request.mount_external = mount_external;
    request.top_app = top_app != 0;
    request.process_flags = process_flags;
    request.native_memory_safety_flags = native_memory_safety_flags;
    request.expected_elf_class = expected_elf_class;
    request.rlimit_count = 0; // API-34 ProcessList passes null rlimits for application starts.
    for (size_t index = 0; index < gids_count; ++index) request.gids[index] = gids[index];
    if (!CopyField(request.runtime, sizeof(request.runtime), runtime_path, "runtime", error,
                   error_capacity) ||
        !CopyField(request.nice_name, sizeof(request.nice_name), process_name, "process name", error,
                   error_capacity) ||
        !CopyField(request.package_name, sizeof(request.package_name), package_name, "package name",
                   error, error_capacity) ||
        !CopyField(request.se_info, sizeof(request.se_info), se_info, "seInfo", error,
                   error_capacity) ||
        !CopyField(request.instruction_set, sizeof(request.instruction_set), expected_instruction_set,
                   "instruction set", error, error_capacity)) {
        return EINVAL;
    }
    ZygoteSpawnResponse response {};
    status = Transact(socket_name, request, &response, ZygoteMessageType::kSpawnResponse, error,
                      error_capacity, out_failure_stage);
    if (status != 0) return status;
    if ((response.failure_stage != ZygoteSpawnFailureStage::kNativeInvariant &&
         response.failure_stage != ZygoteSpawnFailureStage::kForkFailure) ||
        (response.status == 0 &&
         response.failure_stage != ZygoteSpawnFailureStage::kNativeInvariant) ||
        response.status < 0 ||
        !IsTerminatedField(response.detail, sizeof(response.detail)) ||
        (response.status != 0 &&
         (response.pid != -1 || response.generation != 0 || response.start_seq != start_seq ||
          response.uid != uid))) {
        SetError(error, error_capacity, "Native Zygote returned malformed spawn response fields");
        return EPROTO;
    }
    if (response.status != 0) {
        *out_failure_stage = static_cast<int32_t>(
                response.failure_stage == ZygoteSpawnFailureStage::kForkFailure
                        ? SpawnFailureStage::kForkFailure
                        : SpawnFailureStage::kNativeInvariant);
        SetError(error, error_capacity, response.detail);
        return response.status > 0 ? response.status : ECHILD;
    }
    if (response.pid <= 0 || response.uid != uid || response.start_seq != start_seq ||
        response.generation == 0) {
        SetError(error, error_capacity, "Native Zygote spawn identity response mismatch");
        return EPROTO;
    }
    *out_pid = response.pid;
    *out_generation = response.generation;
    return 0;
}

extern "C" int native_activity_manager_validate_app_process(
        const char* socket_name, int pid, uint32_t uid, uint64_t start_seq,
        uint64_t expected_generation, uint64_t* out_generation, char* error,
        size_t error_capacity) {
    if (pid <= 0 || start_seq == 0 || out_generation == nullptr) return EINVAL;
    ZygoteProcessRequest request {
            .header = MakeHeader(ZygoteMessageType::kValidateRequest, sizeof(request)),
            .pid = pid,
            .uid = uid,
            .start_seq = start_seq,
            .generation = expected_generation,
    };
    ZygoteOperationResponse response {};
    int status = Transact(socket_name, request, &response, ZygoteMessageType::kOperationResponse,
                          error, error_capacity);
    if (status != 0) return status;
    if (response.reserved != 0 || response.status < 0 ||
        !IsTerminatedField(response.detail, sizeof(response.detail))) {
        SetError(error, error_capacity,
                 "Native Zygote returned malformed validate response fields");
        return EPROTO;
    }
    if (response.status != 0) {
        SetError(error, error_capacity, response.detail);
        return response.status;
    }
    if (response.generation == 0 ||
        (expected_generation != 0 && response.generation != expected_generation)) {
        SetError(error, error_capacity, "Native Zygote validate generation mismatch");
        return EPROTO;
    }
    *out_generation = response.generation;
    return 0;
}

extern "C" int native_activity_manager_kill_app_process_generation(
        const char* socket_name, int pid, uint32_t uid, uint64_t start_seq, uint64_t generation,
        char* error, size_t error_capacity) {
    if (pid <= 0 || start_seq == 0) return EINVAL;
    ZygoteProcessRequest request {
            .header = MakeHeader(ZygoteMessageType::kKillRequest, sizeof(request)),
            .pid = pid,
            .uid = uid,
            .start_seq = start_seq,
            .generation = generation,
    };
    ZygoteOperationResponse response {};
    int status = Transact(socket_name, request, &response, ZygoteMessageType::kOperationResponse,
                          error, error_capacity);
    if (status != 0) return status;
    if (response.reserved != 0 || response.status < 0 ||
        !IsTerminatedField(response.detail, sizeof(response.detail))) {
        SetError(error, error_capacity, "Native Zygote returned malformed kill response fields");
        return EPROTO;
    }
    if (response.status != 0 && response.status != ESRCH) {
        SetError(error, error_capacity, response.detail);
        return response.status;
    }
    return 0;
}

extern "C" int native_activity_manager_subscribe_zygote_exits(const char* socket_name, char* error,
                                                                size_t error_capacity) {
    const int connected = ConnectZygote(socket_name, error, error_capacity);
    if (connected < 0) return connected;
    android::base::unique_fd socket_fd(connected);
    ZygoteSubscribeRequest request {
            .header = MakeHeader(ZygoteMessageType::kSubscribeExits, sizeof(request)),
            .subscriber_pid = static_cast<uint32_t>(getpid()),
            .reserved = 0,
    };
    ZygoteOperationResponse response {};
    ssize_t count;
    do {
        count = send(socket_fd.get(), &request, sizeof(request), MSG_NOSIGNAL);
    } while (count < 0 && errno == EINTR);
    if (count != static_cast<ssize_t>(sizeof(request))) return -(errno != 0 ? errno : EPROTO);
    do {
        count = recv(socket_fd.get(), &response, sizeof(response), MSG_WAITALL);
    } while (count < 0 && errno == EINTR);
    if (count != static_cast<ssize_t>(sizeof(response)) ||
        !HasValidHeader(response, ZygoteMessageType::kSubscribeResponse) ||
        response.reserved != 0 || response.status != 0 || response.generation == 0 ||
        !IsTerminatedField(response.detail, sizeof(response.detail))) {
        SetError(error, error_capacity,
                 response.detail[0] == '\0' ? "Native Zygote exit subscription failed"
                                             : response.detail);
        return -(response.status > 0 ? response.status : EPROTO);
    }
    const int flags = fcntl(socket_fd.get(), F_GETFL);
    if (flags < 0 || fcntl(socket_fd.get(), F_SETFL, flags | O_NONBLOCK) != 0) return -errno;
    return socket_fd.release();
}

extern "C" int native_activity_manager_read_zygote_exit(
        int fd, int* out_pid, uint32_t* out_uid, uint64_t* out_start_seq,
        uint64_t* out_generation, int* out_wait_status, char* error, size_t error_capacity) {
    if (fd < 0 || out_pid == nullptr || out_uid == nullptr || out_start_seq == nullptr ||
        out_generation == nullptr || out_wait_status == nullptr) {
        return EINVAL;
    }
    ZygoteExitEvent event {};
    ssize_t count;
    do {
        count = recv(fd, &event, sizeof(event), MSG_DONTWAIT);
    } while (count < 0 && errno == EINTR);
    if (count < 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) return EAGAIN;
    if (count == 0) return EPIPE;
    if (count != static_cast<ssize_t>(sizeof(event)) ||
        !HasValidHeader(event, ZygoteMessageType::kExitEvent) || event.pid <= 0 ||
        event.start_seq == 0 || event.generation == 0 || event.wait_status < 0 ||
        event.reserved != 0) {
        SetError(error, error_capacity, "Native Zygote returned a malformed exit frame");
        return EPROTO;
    }
    *out_pid = event.pid;
    *out_uid = event.uid;
    *out_start_seq = event.start_seq;
    *out_generation = event.generation;
    *out_wait_status = event.wait_status;
    return 0;
}
