/*
 * Copyright (C) 2019 The Android Open Source Project
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *      http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */
// Modified for the Native Android port.

#ifndef ANDROID_INCREMENTAL_SERVICE_H
#define ANDROID_INCREMENTAL_SERVICE_H

#include <stdint.h>
#include <sys/cdefs.h>

__BEGIN_DECLS

#define INCREMENTAL_LIBRARY_NAME "service.incremental.so"

/*
 * Process-local lifecycle token for the one IncrementalService authority.  This is deliberately
 * not a C++ object address: callers cannot retain or dereference owner state across the C ABI.
 */
typedef uint64_t IncrementalServiceHandle;
typedef uint64_t IncrementalFileSessionHandle;

enum IncrementalServiceStatus {
    INCREMENTAL_SERVICE_OK = 0,
    /* IncFS is not supported by this kernel/vold configuration. */
    INCREMENTAL_SERVICE_DISABLED = 1,
    INCREMENTAL_SERVICE_PERMISSION_DENIED = -1,
    INCREMENTAL_SERVICE_INVALID_ARGUMENT = -22,
    INCREMENTAL_SERVICE_INVALID_HANDLE = -9,
    INCREMENTAL_SERVICE_ALREADY_STARTED = -17,
    INCREMENTAL_SERVICE_DEPENDENCY_UNAVAILABLE = -19,
    INCREMENTAL_SERVICE_ALREADY_SYSTEM_READY = -114,
    INCREMENTAL_SERVICE_REGISTRATION_FAILED = -5,
    INCREMENTAL_SERVICE_RESOURCE_BUSY = -16,
};

/* Borrowed byte range. The memory only has to remain valid for the duration of the call. */
typedef struct IncrementalByteSpan {
    const uint8_t* data;
    uint64_t size;
} IncrementalByteSpan;

/* Native spelling of API-34 DataLoaderParamsParcel. Null string pointers mean an empty string. */
typedef struct IncrementalDataLoaderParams {
    int32_t type;
    const char* package_name;
    const char* class_name;
    const char* arguments;
} IncrementalDataLoaderParams;

enum IncrementalDataLoaderType {
    INCREMENTAL_DATA_LOADER_TYPE_NONE = 0,
    INCREMENTAL_DATA_LOADER_TYPE_STREAMING = 1,
    INCREMENTAL_DATA_LOADER_TYPE_INCREMENTAL = 2,
};

typedef struct IncrementalStorageHealthCheckParams {
    int32_t blocked_timeout_ms;
    int32_t unhealthy_timeout_ms;
    int32_t unhealthy_monitoring_ms;
} IncrementalStorageHealthCheckParams;

typedef struct IncrementalPerUidReadTimeouts {
    int32_t uid;
    int64_t min_time_us;
    int64_t min_pending_time_us;
    int64_t max_pending_time_us;
} IncrementalPerUidReadTimeouts;

typedef struct IncrementalNewFileParams {
    int64_t size;
    int32_t mode;
    /* API-34 addApkFile skips files already present after a recovered/retried initialize. */
    int32_t skip_if_exists;
    IncrementalByteSpan file_id;
    IncrementalByteSpan metadata;
    IncrementalByteSpan signature;
    IncrementalByteSpan content;
} IncrementalNewFileParams;

enum IncrementalDataLoaderStatus {
    INCREMENTAL_DATA_LOADER_DESTROYED = 0,
    INCREMENTAL_DATA_LOADER_BINDING = 1,
    INCREMENTAL_DATA_LOADER_BOUND = 2,
    INCREMENTAL_DATA_LOADER_CREATED = 3,
    INCREMENTAL_DATA_LOADER_STARTED = 4,
    INCREMENTAL_DATA_LOADER_STOPPED = 5,
    INCREMENTAL_DATA_LOADER_IMAGE_READY = 6,
    INCREMENTAL_DATA_LOADER_IMAGE_NOT_READY = 7,
    INCREMENTAL_DATA_LOADER_UNAVAILABLE = 8,
    INCREMENTAL_DATA_LOADER_UNRECOVERABLE = 9,
};

enum IncrementalStorageHealthStatus {
    INCREMENTAL_STORAGE_HEALTH_OK = 0,
    INCREMENTAL_STORAGE_HEALTH_READS_PENDING = 1,
    INCREMENTAL_STORAGE_HEALTH_BLOCKED = 2,
    INCREMENTAL_STORAGE_HEALTH_UNHEALTHY = 3,
};

/*
 * PackageInstaller's three API-34 install-finalization edges. HANDOFF corresponds to
 * IncrementalManager.linkCodePath()/InstallPackageHelper.doRenameLI and is intentionally not
 * terminal. COMPLETE and CANCEL correspond to the later PackageInstallerSession destruction;
 * CANCEL also removes a handoff made by this session, which is required when package commit or
 * rollback fails after doRenameLI.
 */
enum IncrementalInstallFinalizeAction {
    INCREMENTAL_INSTALL_HANDOFF = 1,
    INCREMENTAL_INSTALL_COMPLETE = 2,
    INCREMENTAL_INSTALL_CANCEL = 3,
};

typedef void (*IncrementalDataLoaderStatusCallback)(void* context,
                                                    IncrementalFileSessionHandle session,
                                                    uint64_t generation, int32_t data_loader_id,
                                                    int32_t status);
typedef void (*IncrementalStorageHealthCallback)(void* context,
                                                 IncrementalFileSessionHandle session,
                                                 uint64_t generation, int32_t storage_id,
                                                 int32_t status);
typedef void (*IncrementalStorageProgressCallback)(void* context,
                                                   IncrementalFileSessionHandle session,
                                                   uint64_t generation, int32_t storage_id,
                                                   float progress);

/*
 * A callback context is retained by each installed listener bridge and released after its last
 * possibly in-flight delivery. Non-null contexts therefore require both hooks. Delivery may occur
 * on the existing Binder, Incremental command-looper, or timed-queue threads and must only enqueue
 * work into the PackageInstaller owner; it must not block, release the session, or otherwise
 * re-enter this ABI on those threads.
 *
 * Health is produced by IncrementalService's mount-scoped DataLoader while progress is registered
 * against the session's default storage. The bridge deliberately canonicalizes both callback
 * storage_id values to that stable default storage ID, including after the physical progress
 * listener moves to the installed linked storage, so a consumer can bind one session generation
 * to one storage identity.
 * on_progress(..., 1.0f) is the API-34 loading-complete edge; the mature owner stops its timed
 * progress job after delivering it.
 */
typedef struct IncrementalFileSessionCallbacks {
    void* context;
    void (*retain_context)(void* context);
    void (*release_context)(void* context);
    IncrementalDataLoaderStatusCallback on_status;
    IncrementalStorageHealthCallback on_health;
    IncrementalStorageProgressCallback on_progress;
} IncrementalFileSessionCallbacks;

/*
 * Constructs and publishes the existing "incremental" Binder authority.  On every failure,
 * *handle is zero and no unregistered authority is retained.  A second successful start is
 * rejected; it never constructs another IncrementalService or another set of worker threads.
 */
int32_t Incremental_IncrementalService_Start(IncrementalServiceHandle* handle);

/* Delivers the API-34 SystemServer system-ready edge exactly once. */
int32_t Incremental_IncrementalService_OnSystemReady(IncrementalServiceHandle handle);

/* Runs the existing permission-checked Binder dump path. */
int32_t Incremental_IncrementalService_OnDump(IncrementalServiceHandle handle, int32_t fd);

/*
 * Native IncrementalManager.rmPackageDir for PackageInstaller stage cleanup. A non-IncFS path is
 * a successful no-op. The caller preserves IncrementalManager's void/logging failure boundary.
 */
int32_t Incremental_IncrementalService_RmPackageDir(IncrementalServiceHandle handle,
                                                   const char* code_path);

/*
 * NativeLibraryHelper's API-34 IncrementalStorage path. The APK parent is resolved through the
 * one live IncrementalService storage table before the mature owner configures IncFS mappings or
 * extraction jobs. No second Binder client or Incremental authority is constructed.
 */
int32_t Incremental_IncrementalService_ConfigureNativeBinaries(
        IncrementalServiceHandle handle, const char* apk_full_path,
        const char* lib_dir_relative_path, const char* abi, uint8_t extract_native_libs);

/*
 * Package's API-34 post-commit wait. The final code path is resolved after the stage handoff and
 * the mature IncrementalService waits for all native-library jobs on that mount.
 */
int32_t Incremental_IncrementalService_WaitForNativeBinariesExtraction(
        IncrementalServiceHandle handle, const char* final_code_path);

/*
 * Invalidates the host's lifecycle token and releases its strong reference.  ServiceManager
 * continues to own the published, process-lifetime Binder authority, as it does in AOSP; release
 * does not publish or start a replacement authority.
 */
int32_t Incremental_IncrementalService_Release(IncrementalServiceHandle handle);

/*
 * Opens a recovered stage storage or creates the API-34 IncrementalFileStorages layout. When an
 * inherited IncFS directory is supplied, the stage is a temporary linked storage; otherwise it is
 * a new IncFS mount. Only runtime adapter state receives a session token: storage, DataLoader,
 * mount, persistence, recovery, and worker authority remain in the one IncrementalService.
 */
int32_t Incremental_IncrementalFileSession_Initialize(
        IncrementalServiceHandle service, const char* stage_dir, const char* inherited_dir,
        const IncrementalDataLoaderParams* data_loader_params,
        IncrementalFileSessionHandle* session);

/* Adds an APK/metadata file to the session's default storage. */
int32_t Incremental_IncrementalFileSession_MakeFile(IncrementalFileSessionHandle session,
                                                    const char* path,
                                                    const IncrementalNewFileParams* params);

/* Implements IncrementalFileStorages.makeLink; linked is zero when there is no inherited store. */
int32_t Incremental_IncrementalFileSession_MakeLink(IncrementalFileSessionHandle session,
                                                    const char* relative_path,
                                                    const char* from_base, const char* to_base,
                                                    int32_t* linked);

/* Starts or restarts the existing IncrementalService DataLoader FSM for this storage. */
int32_t Incremental_IncrementalFileSession_StartLoading(
        IncrementalFileSessionHandle session, uint64_t generation,
        const IncrementalDataLoaderParams* data_loader_params,
        const IncrementalFileSessionCallbacks* callbacks,
        const IncrementalStorageHealthCheckParams* health_check,
        const IncrementalPerUidReadTimeouts* per_uid_timeouts, uint64_t per_uid_timeout_count);

int32_t Incremental_IncrementalFileSession_DisallowReadLogs(IncrementalFileSessionHandle session);
int32_t Incremental_IncrementalFileSession_IsFullyLoaded(IncrementalFileSessionHandle session,
                                                         int32_t* fully_loaded);
int32_t Incremental_IncrementalFileSession_GetLoadingProgress(IncrementalFileSessionHandle session,
                                                              float* progress);

/*
 * Generation-checked Package install finalization. HANDOFF requires |final_code_path| to name the
 * final package directory (for example /data/app/~~.../package-...) and mechanically performs
 * API-34 IncrementalManager.linkCodePath: create a permanent linked storage at its parent, then
 * mirror the stage hierarchy with IncFS links. COMPLETE requires that handoff and only then
 * removes the temporary stage bind and marks installation complete. CANCEL accepts a null final
 * path and removes both a prior handoff and the temporary stage before marking complete.
 *
 * A repeated HANDOFF to the same path and generation is idempotent. Every other stale generation,
 * path change, or invalid transition fails closed. The caller must keep the session token until a
 * terminal action returns, then release it.
 */
int32_t Incremental_IncrementalFileSession_Finalize(IncrementalFileSessionHandle session,
                                                    uint64_t generation,
                                                    enum IncrementalInstallFinalizeAction action,
                                                    const char* final_code_path);

/*
 * Legacy terminal spellings retained for the existing internal client while it moves to the
 * generation-checked Finalize endpoint. CleanupAndMarkComplete fails closed until HANDOFF has
 * succeeded. Cancel removes a handoff if present. Release also cancels a non-terminal session,
 * then invalidates the token. A late callback already in flight carries its old generation and a
 * retained context.
 */
int32_t Incremental_IncrementalFileSession_CleanupAndMarkComplete(
        IncrementalFileSessionHandle session);
int32_t Incremental_IncrementalFileSession_Cancel(IncrementalFileSessionHandle session);
int32_t Incremental_IncrementalFileSession_Release(IncrementalFileSessionHandle session);

__END_DECLS

#endif // ANDROID_INCREMENTAL_SERVICE_H
