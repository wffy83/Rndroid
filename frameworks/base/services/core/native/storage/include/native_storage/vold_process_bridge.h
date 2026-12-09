// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

enum { NATIVE_STORAGE_APP_DATA_ERROR_CAPACITY = 512 };
enum { NATIVE_STORAGE_STAGE_PATH_CAPACITY = 4096 };
// IVold uses UTF-8 strings.  The bridge never truncates one into an authority-bearing event:
// an overlong callback is reported as a protocol error and Storage invalidates the connection.
enum { NATIVE_STORAGE_VOLD_ID_CAPACITY = 256 };
enum { NATIVE_STORAGE_VOLD_PATH_CAPACITY = 4096 };

struct NativeStorageCreateAppDataArgs {
    const char* volume_uuid;
    const char* package_name;
    int32_t user_id;
    int32_t flags;
    int32_t app_id;
    const char* se_info;
    int32_t target_sdk_version;
};

struct NativeStorageCreateAppDataResult {
    int64_t ce_data_inode;
    int32_t exception_code;
    char exception_message[NATIVE_STORAGE_APP_DATA_ERROR_CAPACITY];
};

// These calls resolve the existing `vold` Binder authority. They create no service, cache, daemon,
// or thread. A zero result is success; failures return a negative status and populate `error`.
int32_t native_storage_ensure_app_dirs_created(uint32_t user_id, const char* package_name,
                                               uint32_t app_uid, char* error, size_t error_size);

int32_t native_storage_remount_app_storage_dirs(uint32_t uid, int32_t pid,
                                                const char* const* package_names,
                                                size_t package_count, char* error,
                                                size_t error_size);

// Opens an already-created PackageInstaller stage without joining an untrusted filename onto an
// absolute path. `expected_device` and `expected_inode` are captured when Storage registers the
// stage and prevent a replaced directory from becoming the write target. The returned fd belongs
// to the caller.
int32_t native_storage_open_stage_file(const char* stage_directory, uint64_t expected_device,
                                       uint64_t expected_inode, const char* name, uint32_t mode,
                                       int32_t* file_fd, char* error, size_t error_size);

int32_t native_storage_probe_stage_directory(const char* stage_directory, uint64_t* device,
                                             uint64_t* inode, char* error, size_t error_size);

// Synchronously copies from the borrowed DataLoader fd into an owner-opened stage fd.
int32_t native_storage_copy_stage_file(int32_t stage_fd, int32_t incoming_fd, int64_t offset_bytes,
                                       int64_t length_bytes, char* error, size_t error_size);

// PackageInstaller directory-stage capability.  The Rust Storage authority supplies a
// pre-validated root/leaf pair rather than an arbitrary stage path; every mutating call below
// reopens the root with O_NOFOLLOW and rechecks the exact directory device/inode.
struct NativeStorageStageDirectoryIdentity {
    uint64_t device;
    uint64_t inode;
    char canonical_path[NATIVE_STORAGE_STAGE_PATH_CAPACITY];
};

int32_t native_storage_verify_package_installer_stage_root(const char* stage_root, uint64_t* device,
                                                           char* error, size_t error_size);
int32_t native_storage_prepare_package_installer_stage_directory(
        const char* stage_root, const char* leaf_name,
        struct NativeStorageStageDirectoryIdentity* identity, int32_t* created, char* error,
        size_t error_size);
int32_t native_storage_verify_package_installer_stage_directory(
        const char* stage_root, const char* leaf_name,
        struct NativeStorageStageDirectoryIdentity* identity, char* error, size_t error_size);
// Opens one exact directory-stage capability beneath a canonical Storage root.  Storage retains
// the returned fd and may lend it only for a synchronous owner operation such as SELinux
// restorecon; the recipient must not close it.  `expected_device` and `expected_inode` are
// mandatory so a replacement is reported as -ESTALE rather than becoming a new authority.
int32_t native_storage_open_verified_package_installer_stage_directory(
        const char* stage_root, const char* leaf_name, uint64_t expected_device,
        uint64_t expected_inode, struct NativeStorageStageDirectoryIdentity* identity,
        int32_t* directory_fd, char* error, size_t error_size);
int32_t native_storage_rollback_package_installer_stage_directory(const char* stage_root,
                                                                  const char* leaf_name,
                                                                  uint64_t expected_device,
                                                                  uint64_t expected_inode,
                                                                  char* error, size_t error_size);
int32_t native_storage_remove_package_installer_stage_directory(const char* stage_root,
                                                                const char* leaf_name,
                                                                uint64_t expected_device,
                                                                uint64_t expected_inode,
                                                                char* error, size_t error_size);

typedef int32_t (*NativeStorageStageNameCallback)(void* callback_context, const char* name,
                                                  char* error, size_t error_size);

// Ordinary PackageInstallerSession file operations. Every call reopens the exact root/leaf
// capability, rejects symlink traversal, and keeps path construction in this Storage-owned C++
// boundary. Returned descriptors belong to the caller.
int32_t native_storage_list_package_installer_stage(
        const char* stage_root, const char* leaf_name, uint64_t expected_stage_device,
        uint64_t expected_stage_inode, NativeStorageStageNameCallback callback,
        void* callback_context, char* error, size_t error_size);
int32_t native_storage_open_package_installer_stage_read(
        const char* stage_root, const char* leaf_name, uint64_t expected_stage_device,
        uint64_t expected_stage_inode, const char* name, int32_t* fd, uint64_t* device,
        uint64_t* inode, char* error, size_t error_size);
int32_t native_storage_create_package_installer_remove_marker(
        const char* stage_root, const char* leaf_name, uint64_t expected_stage_device,
        uint64_t expected_stage_inode, const char* marker_name, char* error, size_t error_size);
int32_t native_storage_remove_package_installer_stage_path(
        const char* stage_root, const char* leaf_name, uint64_t expected_stage_device,
        uint64_t expected_stage_inode, const char* name, char* error, size_t error_size);
int32_t native_storage_link_package_installer_stage_file(
        const char* stage_root, const char* leaf_name, uint64_t expected_stage_device,
        uint64_t expected_stage_inode, const char* source_path, char* destination_path,
        size_t destination_path_size, int32_t* destination_fd, uint64_t* device, uint64_t* inode,
        char* error, size_t error_size);

// Checksum access is deliberately narrower than general stage I/O. The caller supplies one
// live stage capability and an APK leaf; this bridge never returns or accepts a canonical file
// path. Every file is opened beneath the same verified directory fd with O_NOFOLLOW.
struct NativeStorageChecksumFileIdentity {
    uint64_t device;
    uint64_t inode;
    uint64_t size;
};

struct NativeStorageChecksumFileBundle {
    int32_t apk_fd;
    int32_t digests_fd;
    int32_t signature_fd;
    struct NativeStorageChecksumFileIdentity apk_identity;
    struct NativeStorageChecksumFileIdentity digests_identity;
    struct NativeStorageChecksumFileIdentity signature_identity;
};

enum NativeStorageChecksumLoadState {
    NATIVE_STORAGE_CHECKSUM_NOT_INCREMENTAL = 0,
    NATIVE_STORAGE_CHECKSUM_INCREMENTAL_FULL = 1,
    NATIVE_STORAGE_CHECKSUM_INCREMENTAL_MISSING_BLOCKS = 2,
};

enum NativeStorageChecksumMerkleKind {
    NATIVE_STORAGE_CHECKSUM_MERKLE_NONE = 0,
    NATIVE_STORAGE_CHECKSUM_MERKLE_FSVERITY_SHA256 = 1,
    NATIVE_STORAGE_CHECKSUM_MERKLE_INCFS_V4_SHA256_4K = 2,
};

enum {
    NATIVE_STORAGE_CHECKSUM_SHA256_SIZE = 32,
    NATIVE_STORAGE_CHECKSUM_SALT_CAPACITY = 32,
    NATIVE_STORAGE_CHECKSUM_INCFS_SIGNATURE_CAPACITY = 8096,
};

struct NativeStorageChecksumMerkleFact {
    int32_t kind;
    uint64_t file_size;
    uint32_t salt_size;
    uint32_t incfs_signature_size;
    uint8_t digest[NATIVE_STORAGE_CHECKSUM_SHA256_SIZE];
    uint8_t salt[NATIVE_STORAGE_CHECKSUM_SALT_CAPACITY];
    uint8_t incfs_signature[NATIVE_STORAGE_CHECKSUM_INCFS_SIGNATURE_CAPACITY];
};

int32_t native_storage_probe_package_installer_checksum_target(
        const char* stage_root, const char* leaf_name, uint64_t expected_stage_device,
        uint64_t expected_stage_inode, const char* apk_name,
        struct NativeStorageChecksumFileIdentity* apk_identity, char* error, size_t error_size);
int32_t native_storage_open_package_installer_checksum_bundle(
        const char* stage_root, const char* leaf_name, uint64_t expected_stage_device,
        uint64_t expected_stage_inode, const char* apk_name, uint64_t expected_apk_device,
        uint64_t expected_apk_inode, struct NativeStorageChecksumFileBundle* bundle, char* error,
        size_t error_size);
int32_t native_storage_recheck_package_installer_checksum_fully_loaded(
        int32_t apk_fd, uint64_t expected_device, uint64_t expected_inode, int32_t* load_state,
        char* error, size_t error_size);
int32_t native_storage_get_package_installer_checksum_merkle_fact(
        int32_t apk_fd, uint64_t expected_device, uint64_t expected_inode,
        struct NativeStorageChecksumMerkleFact* fact, char* error, size_t error_size);

// Returns 0 when the exact file was removed, 1 when it was already absent, and 2 when the name
// now denotes a different identity (which is deliberately preserved). Negative values are errno.
int32_t native_storage_remove_exact_package_installer_checksum_companion(
        const char* stage_root, const char* leaf_name, uint64_t expected_stage_device,
        uint64_t expected_stage_inode, const char* companion_name, uint64_t expected_device,
        uint64_t expected_inode, char* error, size_t error_size);

// Validation file access remains bound to the same live directory-stage identity. Enumeration
// opens every regular top-level entry read-only and transfers each fd to the callback. A symlink,
// directory, or replacement fails the complete snapshot instead of becoming a path capability.
struct NativeStorageValidationFileIdentity {
    uint64_t device;
    uint64_t inode;
    uint64_t size;
};

typedef int32_t (*NativeStorageValidationFileCallback)(void* callback_context, const char* name,
                                                       int32_t fd,
                                                       const struct NativeStorageValidationFileIdentity* identity,
                                                       char* error, size_t error_size);

int32_t native_storage_enumerate_package_installer_validation_files(
        const char* stage_root, const char* leaf_name, uint64_t expected_stage_device,
        uint64_t expected_stage_inode, NativeStorageValidationFileCallback callback,
        void* callback_context, char* error, size_t error_size);
int32_t native_storage_revalidate_package_installer_validation_file(
        const char* stage_root, const char* leaf_name, uint64_t expected_stage_device,
        uint64_t expected_stage_inode, const char* name, uint64_t expected_device,
        uint64_t expected_inode, uint64_t expected_size,
        struct NativeStorageValidationFileIdentity* identity, int32_t* fd, char* error,
        size_t error_size);
// Returns 1 when the verified stage is IncFS and its existing IncrementalFileStorages owner must
// perform makeFile. Regular stages return 0 after an atomic mode-0644 publication.
int32_t native_storage_write_package_installer_validation_sidecar(
        const char* stage_root, const char* leaf_name, uint64_t expected_stage_device,
        uint64_t expected_stage_inode, const char* name, const uint8_t* bytes, size_t byte_count,
        struct NativeStorageValidationFileIdentity* identity, char* error, size_t error_size);
int32_t native_storage_rename_package_installer_validation_file(
        const char* stage_root, const char* leaf_name, uint64_t expected_stage_device,
        uint64_t expected_stage_inode, const char* source_name, uint64_t expected_device,
        uint64_t expected_inode, uint64_t expected_size, const char* target_name,
        struct NativeStorageValidationFileIdentity* identity, char* error, size_t error_size);
int32_t native_storage_open_package_installer_inherited_source(
        const char* canonical_path, struct NativeStorageValidationFileIdentity* identity,
        int32_t* fd, char* error, size_t error_size);
// `materialization` is 1 for an exact hard link and 2 for an atomic mode-0644 copy. Returns 1
// when the target is IncFS and its existing owner must perform the operation.
int32_t native_storage_materialize_package_installer_inherited_file(
        const char* stage_root, const char* leaf_name, uint64_t expected_stage_device,
        uint64_t expected_stage_inode, int32_t source_fd, uint64_t expected_source_device,
        uint64_t expected_source_inode, uint64_t expected_source_size, const char* target_relative,
        int32_t materialization, struct NativeStorageValidationFileIdentity* identity,
        int32_t* target_fd, char* error, size_t error_size);

struct NativeStorageStageFileBridge;

// The callbacks are invoked only by the FileBridge setup/worker.  `callback_context` remains
// owned by the caller when open fails and transfers to the bridge only on success.  The worker
// calls `closed` exactly once after it will make no more authorization or allocation callbacks.
typedef int32_t (*NativeStorageStageWriterAuthorizeCallback)(void* callback_context, char* error,
                                                             size_t error_size);
typedef int32_t (*NativeStorageStageWriterAllocateCallback)(void* callback_context, int32_t fd,
                                                            int64_t length_bytes, char* error,
                                                            size_t error_size, void** original_failure);
typedef void (*NativeStorageStageWriterClosedCallback)(void* callback_context, int32_t status,
                                                       const char* error);

// Recreates API-34's active FileBridge branch: one SOCK_STREAM pair and one temporary worker
// thread per writer.  The client fd is a real owned descriptor suitable for ParcelFileDescriptor.
int32_t native_storage_open_package_installer_file_bridge(
        const char* stage_root, const char* leaf_name, uint64_t expected_device,
        uint64_t expected_inode, const char* name, uint32_t mode, int64_t offset_bytes,
        int64_t length_bytes, NativeStorageStageWriterAuthorizeCallback authorize,
        NativeStorageStageWriterAllocateCallback allocate,
        NativeStorageStageWriterClosedCallback closed, void* callback_context,
        struct NativeStorageStageFileBridge** bridge, int32_t* client_fd, void** original_failure, char* error,
        size_t error_size);
int32_t native_storage_activate_package_installer_file_bridge(
        struct NativeStorageStageFileBridge* bridge, char* error, size_t error_size);
int32_t native_storage_fsync_package_installer_file_bridge(
        struct NativeStorageStageFileBridge* bridge, char* error, size_t error_size);
int32_t native_storage_close_package_installer_file_bridge(
        struct NativeStorageStageFileBridge* bridge, char* error, size_t error_size);
int32_t native_storage_revoke_package_installer_file_bridge(
        struct NativeStorageStageFileBridge* bridge, char* error, size_t error_size);
void native_storage_destroy_package_installer_file_bridge(
        struct NativeStorageStageFileBridge* bridge);

// Direct, non-caching adapters to vold's filesystem-checkpoint authority. These must be invoked
// outside Storage/PackageInstaller locks; `needsCheckpoint` intentionally retains vold's first
// query semantics.
int32_t native_storage_supports_checkpoint(int32_t* supported, char* error, size_t error_size);
int32_t native_storage_vold_ping(char* error, size_t error_size);
int32_t native_storage_needs_checkpoint(int32_t* needed, char* error, size_t error_size);
int32_t native_storage_start_checkpoint(int32_t retries, char* error, size_t error_size);
int32_t native_storage_commit_checkpoint(char* error, size_t error_size);
int32_t native_storage_abort_checkpoint(const char* message, int32_t retry, char* error,
                                        size_t error_size);

// StorageManager's direct IVold observation bridge.  It owns only the IVold Binder listener,
// service-registration/death callbacks, and a per-active-connection IStoraged Binder lease; it
// owns no VolumeInfo/User/Package state and starts no thread.  Every callback below runs on a
// Binder callback thread. Rust performs the original locked DiskInfo/VolumeInfo mutation there;
// asynchronous effects are posted to StorageManager's existing Handler.
enum NativeStorageVoldEventKind {
    NATIVE_STORAGE_VOLD_EVENT_DIED = 2,
    NATIVE_STORAGE_VOLD_EVENT_PROTOCOL_ERROR = 3,
    NATIVE_STORAGE_VOLD_EVENT_VOLUME_CREATED = 4,
    NATIVE_STORAGE_VOLD_EVENT_VOLUME_STATE_CHANGED = 5,
    NATIVE_STORAGE_VOLD_EVENT_VOLUME_METADATA_CHANGED = 6,
    NATIVE_STORAGE_VOLD_EVENT_VOLUME_PATH_CHANGED = 7,
    NATIVE_STORAGE_VOLD_EVENT_VOLUME_DESTROYED = 8,
    // IStoraged is leased only for the active IVold connection.  Its Binder death must be
    // reduced on StorageManager's existing Handler so the paired reset replay fails closed.
    NATIVE_STORAGE_VOLD_EVENT_STORAGED_DIED = 9,
    NATIVE_STORAGE_VOLD_EVENT_VOLUME_INTERNAL_PATH_CHANGED = 10,
    NATIVE_STORAGE_VOLD_EVENT_DISK_CREATED = 11,
    NATIVE_STORAGE_VOLD_EVENT_DISK_METADATA_CHANGED = 12,
    NATIVE_STORAGE_VOLD_EVENT_DISK_SCANNED = 13,
    NATIVE_STORAGE_VOLD_EVENT_DISK_DESTROYED = 14,
    // Transport lease handoff, synchronously emitted after death-linking and before setListener.
    // This is not daemon readiness, unlocked-user replay, or volume replay completion.
    NATIVE_STORAGE_VOLD_EVENT_CONNECTION_ACQUIRED = 15,
};

struct NativeStorageVoldEvent {
    uint64_t connection_generation;
    int32_t kind;
    int32_t volume_type;
    int32_t volume_state;
    int32_t mount_user_id;
    char volume_id[NATIVE_STORAGE_VOLD_ID_CAPACITY];
    char fs_uuid[NATIVE_STORAGE_VOLD_ID_CAPACITY];
    char path[NATIVE_STORAGE_VOLD_PATH_CAPACITY];
    char disk_id[NATIVE_STORAGE_VOLD_ID_CAPACITY];
    char part_guid[NATIVE_STORAGE_VOLD_ID_CAPACITY];
    char fs_type[NATIVE_STORAGE_VOLD_ID_CAPACITY];
    char fs_label[NATIVE_STORAGE_VOLD_ID_CAPACITY];
    int64_t disk_size;
    int32_t disk_flags;
    char disk_label[NATIVE_STORAGE_VOLD_ID_CAPACITY];
};

typedef void (*NativeStorageVoldEventCallback)(void* callback_context,
                                               const struct NativeStorageVoldEvent* event);
typedef void (*NativeStorageVoldContextRef)(void* callback_context);
struct NativeStorageVoldObserver;
struct AIBinder;

// Borrows the original declaring owner's IVoldMountCallback peer through mount. The peer's
// existing Binder root retains that complete callback for any late remote invocation.
int32_t native_storage_vold_observer_mount(struct NativeStorageVoldObserver* observer,
        uint64_t connection_generation, const char* volume_id, int32_t mount_flags,
        int32_t mount_user_id, struct AIBinder* callback, char* error, size_t error_size);

// Reads Build.VERSION.DEVICE_INITIAL_SDK_INT's backing product property exactly once at
// StorageManager construction.  A missing or malformed `ro.product.first_api_level` maps to
// zero, matching Android's SystemProperties.getInt default; this is a product fact, not a
// synthesized legacy-OBB completion.
int32_t native_storage_vold_read_device_initial_sdk(int32_t* device_initial_sdk, char* error,
                                                    size_t error_size);

// `unlocked_users` is a bridge-owned allocation on successful getUnlockedUsers. The caller must release
// it with `native_storage_vold_observer_release_replay`, including after rejecting malformed
// values.  The result is one complete IVold.getUnlockedUsers() reply for `connection_generation`.
struct NativeStorageVoldReplay {
    uint64_t connection_generation;
    int32_t* unlocked_users;
    size_t unlocked_user_count;
};

// A successful IStoraged.onUserStarted transaction is retained only while both this exact
// storaged Binder lease and its paired IVold connection remain live.  The lease generation is
// bridge-owned transport state, never a Storage readiness or user-lifecycle fact.
struct NativeStorageStoragedUserStartedReceipt {
    uint64_t connection_generation;
    uint64_t storaged_lease_generation;
};

// Creation is non-blocking and does not contact vold. `connect` links death and installs
// IVoldListener; Storage separately invokes restoreLocalUnlockedUsers. Storage connects inline during
// startup and schedules absent-service retries on the existing shared BackgroundThread Handler.
// It does not subscribe to service-registration notifications. Each callback retains its context
// under the bridge lock, invokes outside that lock, then releases it. Destroy prevents new
// callbacks; in-flight callbacks retain their own references and may finish afterwards.
int32_t native_storage_vold_observer_create(NativeStorageVoldEventCallback callback,
                                            void* callback_context,
                                            NativeStorageVoldContextRef retain_context,
                                            NativeStorageVoldContextRef release_context,
                                            struct NativeStorageVoldObserver** observer,
                                            char* error, size_t error_size);
// One owned AIBinder for the same nullable mVold field; the caller adopts/releases exactly
// once. No ServiceManager lookup, type association, IPC or generation gate is performed here.
void* native_storage_vold_observer_monitor_binder(struct NativeStorageVoldObserver* observer);

int32_t native_storage_vold_observer_connect(struct NativeStorageVoldObserver* observer,
                                             uint64_t* connected_generation, char* error,
                                             size_t error_size);
// Independent mStoraged transport: invoked before connectVold, on its own death callback,
// or by its own BackgroundThread delayed retry. No vold lease is acquired or replaced here.
int32_t native_storage_storaged_connect(struct NativeStorageVoldObserver* observer,
                                        uint64_t* lease_generation, char* error, size_t error_size);
int32_t native_storage_vold_secure_keyguard_state_changed(struct NativeStorageVoldObserver* observer,
    uint64_t generation, int32_t showing, char* error, size_t error_size);
// Reads StorageManager.isFileEncrypted()'s two read-only backing properties without caching.
// Missing or unknown values retain CryptoProperties' UNSUPPORTED/NONE defaults and therefore
// return false.
int32_t native_storage_read_file_encrypted(int32_t* file_encrypted, char* error, size_t error_size);
// These calls are made only by StorageManager's existing Handler after it has checked the
// connection generation and User snapshot currentness.  The bridge rechecks the generation both
// before and after the synchronous Binder transaction; Binder callbacks themselves never issue
// these operations.
// `get_unlocked_users` uses the already death-linked active Binder. It never resolves or caches a
// second IVold. The returned allocation follows the same release contract as `connect` replay.
int32_t native_storage_vold_observer_get_unlocked_users(struct NativeStorageVoldObserver* observer,
                                                        uint64_t connection_generation,
                                                        struct NativeStorageVoldReplay* replay,
                                                        char* error, size_t error_size);
int32_t native_storage_vold_observer_reset(struct NativeStorageVoldObserver* observer,
                                           uint64_t connection_generation, char* error,
                                           size_t error_size);
int32_t native_storage_vold_observer_on_user_added(struct NativeStorageVoldObserver* observer,
                                                   uint64_t connection_generation, int32_t user_id,
                                                   int32_t user_serial,
                                                   int32_t shares_storage_with_user_id, char* error,
                                                   size_t error_size);
// connection_generation==0 is Lifecycle's direct original nullable mVold field read.
// binder_exception: 0 Native boundary, 1 actual Exception, 2 transport NO_MEMORY/Error.
int32_t native_storage_vold_observer_on_user_started(struct NativeStorageVoldObserver* observer,
                                                     uint64_t connection_generation,
                                                     int32_t user_id, int32_t* binder_exception, char* error,
                                                     size_t error_size);
// StorageManager's API-34 user-key and user-storage calls use this same death-linked IVold
// generation. `volume_uuid == nullptr` is the internal private volume; an empty non-null string
// remains distinct and is validated by vold. `key_unavailable` is set only for vold's historical
// `translateBool(false)` service-specific exception with code zero. Binder/permission/other IVold
// failures are never folded into that partially-created-user classification.
int32_t native_storage_vold_observer_create_user_key(struct NativeStorageVoldObserver* observer,
                                                     uint64_t connection_generation,
                                                     int32_t user_id, int32_t user_serial,
                                                     int32_t ephemeral, char* error,
                                                     size_t error_size);
int32_t native_storage_vold_observer_destroy_user_key(struct NativeStorageVoldObserver* observer,
                                                      uint64_t connection_generation,
                                                      int32_t user_id, int32_t* key_unavailable,
                                                      char* error, size_t error_size);
// Required binder_exception output: 1 after an actual IVold Binder Exception, 2 for the
// original transport NO_MEMORY/OutOfMemoryError. Native observer/generation failures leave 0.
// Only 1 may enter catch(Exception); this is not inferred from the diagnostic/numeric result.
int32_t native_storage_vold_observer_prepare_user_storage(
        struct NativeStorageVoldObserver* observer, uint64_t connection_generation,
        const char* volume_uuid, int32_t user_id, int32_t user_serial, int32_t storage_flags,
        int32_t* binder_exception, char* error, size_t error_size);
int32_t native_storage_vold_observer_destroy_user_storage(
        struct NativeStorageVoldObserver* observer, uint64_t connection_generation,
        const char* volume_uuid, int32_t user_id, int32_t storage_flags,
        int32_t* binder_exception, char* error,
        size_t error_size);
// API-34 StorageSessionController.onReset unmounts each captured external-storage session before
// it asks the matching ExternalStorageService connection to end that session.  This bridge call
// is made only on StorageManager's existing Handler and checks the exact IVold generation before
// and after the synchronous Binder transaction.
int32_t native_storage_vold_observer_unmount(struct NativeStorageVoldObserver* observer,
                                             uint64_t connection_generation, const char* session_id,
                                             char* error, size_t error_size);
// Resolves IStoraged only for the active IVold generation, links its Binder death, and invokes
// the real IStoraged.onUserStarted transaction. Reset calls it on Storage's Handler;
// Lifecycle uses generation zero for the original nullable field on its synchronous caller.
int32_t native_storage_vold_observer_storaged_on_user_started(
        struct NativeStorageVoldObserver* observer, uint64_t connection_generation, int32_t user_id,
        struct NativeStorageStoragedUserStartedReceipt* receipt, int32_t* binder_exception,
        char* error, size_t error_size);
// These are non-mutating currentness checks for the exact paired IVold / IStoraged lease.  A
// stale or dead Binder returns `current == 0`; callers invalidate their Handler-owned replay.
int32_t native_storage_vold_observer_is_current_generation(
        struct NativeStorageVoldObserver* observer, uint64_t connection_generation,
        int32_t* current, char* error, size_t error_size);
int32_t native_storage_vold_observer_storaged_receipt_is_current(
        struct NativeStorageVoldObserver* observer, uint64_t connection_generation,
        uint64_t storaged_lease_generation, int32_t* current, char* error, size_t error_size);
// Clears the currently linked Binder/listener after Storage rejects a malformed callback. It
// does not publish any product state; Storage invalidates first and schedules the next Handler
// reconnect itself.
void native_storage_vold_observer_disconnect(struct NativeStorageVoldObserver* observer,
                                              uint64_t connection_generation);
void native_storage_vold_observer_release_replay(struct NativeStorageVoldReplay* replay);
void native_storage_vold_observer_destroy(struct NativeStorageVoldObserver* observer);

// AppDataHelper's narrow client of the existing installd authority. The bridge deliberately
// resolves the service for every operation, so a dead Binder is never retained across an install
// generation and a restarted installd is used without a sidecar reconnect thread.
int32_t native_storage_installd_ping(char* error, size_t error_size);
int32_t native_storage_create_app_data_batch(const struct NativeStorageCreateAppDataArgs* args,
                                             size_t args_count,
                                             struct NativeStorageCreateAppDataResult* results,
                                             char* error, size_t error_size);
int32_t native_storage_destroy_app_data(const char* volume_uuid, const char* package_name,
                                        int32_t user_id, int32_t flags, int64_t ce_data_inode,
                                        char* error, size_t error_size);
int32_t native_storage_link_native_library_directory(const char* volume_uuid,
                                                     const char* package_name, const char* path,
                                                     int32_t user_id, char* error,
                                                     size_t error_size);
int32_t native_storage_restorecon_app_data(const char* volume_uuid, const char* package_name,
                                           int32_t user_id, int32_t flags, int32_t app_id,
                                           const char* se_info, char* error, size_t error_size);
int32_t native_storage_migrate_app_data(const char* volume_uuid, const char* package_name,
                                        int32_t user_id, int32_t target_storage_flag, char* error,
                                        size_t error_size);
int32_t native_storage_clear_app_data(const char* volume_uuid, const char* package_name,
                                      int32_t user_id, int32_t flags, int64_t ce_data_inode,
                                      char* error, size_t error_size);
int32_t native_storage_restore_app_data_snapshot(const char* volume_uuid, const char* package_name,
                                                 int32_t app_id, const char* se_info,
                                                 int32_t user_id, int32_t snapshot_id,
                                                 int32_t flags, char* error, size_t error_size);
int32_t native_storage_destroy_app_profiles(const char* package_name, char* error,
                                            size_t error_size);

#ifdef __cplusplus
}
#endif
