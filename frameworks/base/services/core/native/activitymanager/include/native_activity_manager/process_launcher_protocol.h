// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <limits.h>
#include <stdint.h>
#include <sys/types.h>

namespace android::native_activity_manager {

// Native mechanical replacement for the API-34 Zygote command and unsolicited-SIGCHLD
// transports. Every command connection carries exactly one fixed-size frame. The exit
// subscription remains open and carries only ZygoteExitEvent frames.
inline constexpr uint32_t kNativeZygoteMagic = 0x4e5a5934; // "NZY4"
inline constexpr uint16_t kNativeZygoteProtocolVersion = 2;
inline constexpr char kPrimaryNativeZygoteSocket[] = "native_zygote";
inline constexpr char kSecondaryNativeZygoteSocket[] = "native_zygote_secondary";
inline constexpr int kZygoteHandshakeTimeoutMillis = 10'000;
inline constexpr size_t kMaximumSupplementaryGids = 256;
inline constexpr size_t kMaximumRuntimePath = 256;
inline constexpr size_t kMaximumProcessName = 192;
inline constexpr size_t kMaximumPackageName = 256;
inline constexpr size_t kMaximumSeInfo = 256;
inline constexpr size_t kMaximumInstructionSet = 16;
inline constexpr size_t kMaximumErrorDetail = 192;

// Process-local Rust/C++ completion, not part of the Zygote command wire. The
// actual failed operation chooses its original catch boundary; errno does not.
enum class SpawnFailureStage : int32_t {
    kNativeInvariant = 0,
    kConnectIo = 1,
    kWriteIo = 2,
    kReadIo = 3,
    kForkFailure = 4,
    kReadEof = 5,
    kSocketCreateIo = 6,
};

// Only an actual negative fork result has the original ZygoteStartFailedEx
// boundary. Native configuration, specialization and host-handshake failures
// retain their Native classification independently of errno and error text.
enum class ZygoteSpawnFailureStage : uint32_t {
    kNativeInvariant = 0,
    kForkFailure = 1,
};

enum class ZygoteMessageType : uint16_t {
    kSpawnRequest = 1,
    kSpawnResponse = 2,
    kValidateRequest = 3,
    kKillRequest = 4,
    kOperationResponse = 5,
    kSubscribeExits = 6,
    kSubscribeResponse = 7,
    kExitEvent = 8,
    kAbiListQuery = 9,
    kAbiListResponse = 10,
};

struct ZygoteFrameHeader {
    uint32_t magic;
    uint16_t version;
    ZygoteMessageType type;
    uint32_t size;
    uint32_t reserved;
};

struct ZygoteSpawnRequest {
    ZygoteFrameHeader header;
    uint64_t start_seq;
    uint32_t uid;
    uint32_t gid;
    uint32_t gids_count;
    uint32_t target_sdk_version;
    int32_t mount_external;
    uint32_t top_app;
    uint32_t process_flags;
    uint32_t native_memory_safety_flags;
    uint32_t expected_elf_class;
    uint32_t rlimit_count;
    uint32_t reserved;
    uint32_t gids[kMaximumSupplementaryGids];
    char runtime[kMaximumRuntimePath];
    char nice_name[kMaximumProcessName];
    char package_name[kMaximumPackageName];
    char se_info[kMaximumSeInfo];
    char instruction_set[kMaximumInstructionSet];
};

struct ZygoteAbiListResponse {
    ZygoteFrameHeader header;
    char abi_list[256];
};

struct ZygoteSpawnResponse {
    ZygoteFrameHeader header;
    int32_t status;
    int32_t pid;
    uint32_t uid;
    ZygoteSpawnFailureStage failure_stage;
    uint64_t start_seq;
    uint64_t generation;
    char detail[kMaximumErrorDetail];
};

struct ZygoteProcessRequest {
    ZygoteFrameHeader header;
    int32_t pid;
    uint32_t uid;
    uint64_t start_seq;
    uint64_t generation;
};

struct ZygoteOperationResponse {
    ZygoteFrameHeader header;
    int32_t status;
    int32_t reserved;
    uint64_t generation;
    char detail[kMaximumErrorDetail];
};

struct ZygoteSubscribeRequest {
    ZygoteFrameHeader header;
    uint32_t subscriber_pid;
    uint32_t reserved;
};

struct ZygoteExitEvent {
    ZygoteFrameHeader header;
    int32_t pid;
    uint32_t uid;
    uint64_t start_seq;
    uint64_t generation;
    int32_t wait_status;
    uint32_t reserved;
};

inline constexpr ZygoteFrameHeader MakeHeader(ZygoteMessageType type, uint32_t size) {
    return {
            .magic = kNativeZygoteMagic,
            .version = kNativeZygoteProtocolVersion,
            .type = type,
            .size = size,
            .reserved = 0,
    };
}

template <typename Frame>
inline bool HasValidHeader(const Frame& frame, ZygoteMessageType expected) {
    return frame.header.magic == kNativeZygoteMagic &&
            frame.header.version == kNativeZygoteProtocolVersion &&
            frame.header.type == expected && frame.header.size == sizeof(Frame) &&
            frame.header.reserved == 0;
}

static_assert(sizeof(ZygoteSpawnRequest) < 4096);
static_assert(sizeof(ZygoteExitEvent) < PIPE_BUF);
static_assert(sizeof(ZygoteFrameHeader) == 16);
static_assert(sizeof(ZygoteAbiListResponse) == 272);

} // namespace android::native_activity_manager
