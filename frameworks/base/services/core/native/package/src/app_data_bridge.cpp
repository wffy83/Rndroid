// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include "native_package/app_data_bridge.h"

#include <android/os/CreateAppDataArgs.h>
#include <android/os/CreateAppDataResult.h>
#include <android/os/IInstalld.h>
#include <binder/IServiceManager.h>
#include <binder/Status.h>
#include <utils/Errors.h>
#include <utils/String16.h>

#include <algorithm>
#include <cerrno>
#include <cstring>
#include <optional>
#include <string>
#include <utility>
#include <vector>

namespace {

void SetError(char* output, size_t output_size, const std::string& message) {
    if (output == nullptr || output_size == 0) {
        return;
    }
    const size_t copied = std::min(output_size - 1, message.size());
    std::memcpy(output, message.data(), copied);
    output[copied] = '\0';
}

std::optional<std::string> OptionalString(const char* value) {
    if (value == nullptr) {
        return std::nullopt;
    }
    return std::string(value);
}

android::sp<android::os::IInstalld> GetInstalld(char* error_message, size_t error_message_size) {
    android::sp<android::IServiceManager> service_manager = android::defaultServiceManager();
    if (service_manager == nullptr) {
        SetError(error_message, error_message_size, "servicemanager is unavailable");
        return nullptr;
    }
    android::sp<android::IBinder> binder =
            service_manager->checkService(android::String16("installd"));
    android::sp<android::os::IInstalld> service =
            android::interface_cast<android::os::IInstalld>(binder);
    if (service == nullptr) {
        SetError(error_message, error_message_size, "installd is unavailable");
    }
    return service;
}

int32_t BinderResult(const android::binder::Status& status, char* error_message,
                     size_t error_message_size) {
    if (status.isOk()) {
        return 0;
    }
    SetError(error_message, error_message_size, status.toString8().c_str());
    return -EPIPE;
}

int32_t InstallerResult(const android::binder::Status& status, int32_t* binder_exception,
                        char* error_message, size_t error_message_size) {
    // Match signalExceptionForError: only transport NO_MEMORY is Error; a remote
    // service-specific ENOMEM is still Exception. Lookup/argument failures never call here.
    *binder_exception = status.isOk() ? 0 :
            (status.transactionError() == android::NO_MEMORY ? 2 : 1);
    return BinderResult(status, error_message, error_message_size);
}

bool RequiredString(const char* value) {
    return value != nullptr && value[0] != '\0';
}

} // namespace

extern "C" int32_t native_package_installd_ping(char* error_message, size_t error_message_size) {
    android::sp<android::os::IInstalld> service = GetInstalld(error_message, error_message_size);
    if (service == nullptr) {
        return -ENODEV;
    }
    android::sp<android::IBinder> binder = android::IInterface::asBinder(service);
    const android::status_t status = binder->pingBinder();
    if (status != android::OK) {
        SetError(error_message, error_message_size,
                 std::string("installd ping failed: ") + std::to_string(status));
        return -EPIPE;
    }
    return 0;
}

extern "C" int32_t native_package_installd_set_first_boot(char* error_message,
                                                          size_t error_message_size) {
    android::sp<android::os::IInstalld> service = GetInstalld(error_message, error_message_size);
    if (service == nullptr) {
        return -ENODEV;
    }
    return BinderResult(service->setFirstBoot(), error_message, error_message_size);
}

extern "C" int32_t native_package_installd_migrate_legacy_obb_data(char* error_message,
                                                                   size_t error_message_size) {
    android::sp<android::os::IInstalld> service = GetInstalld(error_message, error_message_size);
    if (service == nullptr) {
        return -ENODEV;
    }
    return BinderResult(service->migrateLegacyObbData(), error_message, error_message_size);
}

extern "C" int32_t native_package_installd_fixup_app_data(int32_t flags, char* error_message,
                                                          size_t error_message_size) {
    android::sp<android::os::IInstalld> service = GetInstalld(error_message, error_message_size);
    if (service == nullptr) {
        return -ENODEV;
    }
    return BinderResult(service->fixupAppData(std::nullopt, flags), error_message,
                        error_message_size);
}

// ABI-INTEROP: InstalldNativeService::tryMountDataMirror
extern "C" int32_t native_package_installd_try_mount_data_mirror(const char* volume_uuid,
                                                                  int32_t* binder_exception,
                                                                 char* error_message,
                                                                 size_t error_message_size) {
    *binder_exception = 0;
    const android::sp<android::os::IInstalld> service =
            GetInstalld(error_message, error_message_size);
    if (service == nullptr) {
        return -ENODEV;
    }
    const auto status = service->tryMountDataMirror(OptionalString(volume_uuid));
    // Original Binder signalExceptionForError maps transport NO_MEMORY to OutOfMemoryError,
    // not Exception. A remote service-specific ENOMEM still remains an Exception.
    *binder_exception = status.isOk() ? 0 :
            (status.transactionError() == android::NO_MEMORY ? 2 : 1);
    return BinderResult(status, error_message, error_message_size);
}

extern "C" int32_t native_package_installd_cleanup_invalid_package_dirs(const char* volume_uuid,
                                                                        int32_t user_id,
                                                                        int32_t flags,
                                                                        int32_t* binder_exception,
                                                                        char* error_message,
                                                                        size_t error_message_size) {
    *binder_exception = 0;
    if (user_id < 0 || flags == 0 || (flags & ~0x3) != 0) {
        SetError(error_message, error_message_size, "invalid cleanupInvalidPackageDirs arguments");
        return -EINVAL;
    }
    android::sp<android::os::IInstalld> service = GetInstalld(error_message, error_message_size);
    if (service == nullptr) {
        return -ENODEV;
    }
    return InstallerResult(service->cleanupInvalidPackageDirs(OptionalString(volume_uuid), user_id,
                                                           flags),
                        binder_exception, error_message, error_message_size);
}

extern "C" int32_t native_package_installd_migrate_app_data(const char* volume_uuid,
                                                            const char* package_name,
                                                            int32_t user_id, int32_t storage_flag,
                                                            int32_t* binder_exception,
                                                            char* error_message,
                                                            size_t error_message_size) {
    *binder_exception = 0;
    if (!RequiredString(package_name) || user_id < 0 ||
        (storage_flag != 0x1 && storage_flag != 0x2)) {
        SetError(error_message, error_message_size, "invalid migrateAppData arguments");
        return -EINVAL;
    }
    android::sp<android::os::IInstalld> service = GetInstalld(error_message, error_message_size);
    if (service == nullptr) {
        return -ENODEV;
    }
    return InstallerResult(service->migrateAppData(OptionalString(volume_uuid), package_name, user_id,
                                                storage_flag),
                        binder_exception, error_message, error_message_size);
}

extern "C" int32_t native_package_installd_create_user_data(const char* volume_uuid,
                                                            int32_t user_id, int32_t user_serial,
                                                            int32_t flags, int32_t* binder_exception,
                                                            char* error_message,
                                                            size_t error_message_size) {
    *binder_exception = 0;
    android::sp<android::os::IInstalld> service = GetInstalld(error_message, error_message_size);
    if (service == nullptr) {
        return -ENODEV;
    }
    const auto status = service->createUserData(OptionalString(volume_uuid), user_id, user_serial,
                                                flags);
    *binder_exception = status.isOk() ? 0 :
            (status.transactionError() == android::NO_MEMORY ? 2 : 1);
    return BinderResult(status, error_message, error_message_size);
}

extern "C" int32_t native_package_installd_destroy_user_data(const char* volume_uuid,
                                                             int32_t user_id, int32_t flags,
                                                             int32_t* binder_exception,
                                                             char* error_message,
                                                             size_t error_message_size) {
    *binder_exception = 0;
    android::sp<android::os::IInstalld> service = GetInstalld(error_message, error_message_size);
    if (service == nullptr) {
        return -ENODEV;
    }
    const auto status = service->destroyUserData(OptionalString(volume_uuid), user_id, flags);
    *binder_exception = status.isOk() ? 0 :
            (status.transactionError() == android::NO_MEMORY ? 2 : 1);
    return BinderResult(status, error_message, error_message_size);
}

extern "C" int32_t native_package_create_app_data(const char* volume_uuid, const char* package_name,
                                                  int32_t user_id, int32_t flags, int32_t app_id,
                                                  int32_t /*previous_app_id*/, const char* seinfo,
                                                  int32_t target_sdk_version,
                                                  int64_t* ce_data_inode, int32_t* binder_exception,
                                                  char* error_message,
                                                  size_t error_message_size) {
    *binder_exception = 0;
    if (!RequiredString(package_name) || !RequiredString(seinfo) || ce_data_inode == nullptr ||
        user_id < 0 || app_id < 0) {
        SetError(error_message, error_message_size, "invalid createAppData bridge arguments");
        return -EINVAL;
    }
    android::sp<android::os::IInstalld> service = GetInstalld(error_message, error_message_size);
    if (service == nullptr) {
        return -ENODEV;
    }

    android::os::CreateAppDataArgs args;
    args.uuid = OptionalString(volume_uuid);
    args.packageName = package_name;
    args.userId = user_id;
    args.flags = flags;
    args.appId = app_id;
    // Installer.createAppData overrides the caller's previousAppId before installd IPC.
    args.previousAppId = 0;
    args.seInfo = seinfo;
    args.targetSdkVersion = target_sdk_version;

    android::os::CreateAppDataResult result;
    const android::binder::Status status = service->createAppData(args, &result);
    const int32_t binder_result = InstallerResult(status, binder_exception,
                                                 error_message, error_message_size);
    if (binder_result != 0) {
        return binder_result;
    }
    // Installer.createAppData returns the whole result, and its recovery caller reads only
    // ceDataInode. Per-entry exceptionCode is interpreted only by Installer.Batch.execute.
    *ce_data_inode = result.ceDataInode;
    return 0;
}

extern "C" int32_t native_package_create_app_data_batched(
        const NativePackageCreateAppDataBatchArg* args, size_t count, void* context,
        NativePackageCreateAppDataBatchResult result_sink,
        NativePackageCreateAppDataBatchFailure failure_sink) {
    if (args == nullptr || count == 0 || count > 256 || result_sink == nullptr ||
        failure_sink == nullptr) {
        return -EINVAL;
    }
    std::vector<android::os::CreateAppDataArgs> requests;
    requests.reserve(count);
    for (size_t index = 0; index < count; ++index) {
        const auto& item = args[index];
        if (!RequiredString(item.package_name) || !RequiredString(item.seinfo) ||
            item.user_id < 0 || item.app_id < 0) {
            return -EINVAL;
        }
        android::os::CreateAppDataArgs request;
        request.uuid = OptionalString(item.volume_uuid);
        request.packageName = item.package_name;
        request.userId = item.user_id;
        request.flags = item.flags;
        request.appId = item.app_id;
        // Installer.createAppDataBatched overrides INVALID_UID before the actual Binder call.
        request.previousAppId = 0;
        request.seInfo = item.seinfo;
        request.targetSdkVersion = item.target_sdk_version;
        requests.push_back(std::move(request));
    }
    android::sp<android::os::IInstalld> service = GetInstalld(nullptr, 0);
    if (service == nullptr) {
        constexpr char kUnavailable[] = "installd is unavailable";
        failure_sink(context, 0, 0, -ENODEV, kUnavailable, sizeof(kUnavailable) - 1);
        return -ENODEV;
    }
    std::vector<android::os::CreateAppDataResult> results;
    const android::binder::Status status = service->createAppDataBatched(requests, &results);
    if (!status.isOk()) {
        const std::string message(status.toString8().c_str());
        failure_sink(context, status.exceptionCode(), status.serviceSpecificErrorCode(),
                     status.transactionError(), message.data(), message.size());
        return -EPIPE;
    }
    if (results.size() != count) {
        const std::string message = "installd createAppDataBatched returned " +
                std::to_string(results.size()) + " results for " + std::to_string(count) + " args";
        failure_sink(context, 0, 0, -EPROTO, message.data(), message.size());
        return -EPROTO;
    }
    for (size_t index = 0; index < count; ++index) {
        const auto& item = results[index];
        result_sink(context, index, item.ceDataInode, item.exceptionCode,
                    item.exceptionMessage.data(), item.exceptionMessage.size());
    }
    return 0;
}

extern "C" int32_t native_package_destroy_app_data(const char* volume_uuid,
                                                   const char* package_name, int32_t user_id,
                                                   int32_t flags, int64_t ce_data_inode,
                                                   int32_t* binder_exception,
                                                   char* error_message, size_t error_message_size) {
    *binder_exception = 0;
    if (!RequiredString(package_name) || user_id < 0) {
        SetError(error_message, error_message_size, "invalid destroyAppData bridge arguments");
        return -EINVAL;
    }
    android::sp<android::os::IInstalld> service = GetInstalld(error_message, error_message_size);
    if (service == nullptr) {
        return -ENODEV;
    }
    return InstallerResult(service->destroyAppData(OptionalString(volume_uuid), package_name, user_id,
                                                flags, ce_data_inode),
                        binder_exception, error_message, error_message_size);
}

extern "C" int32_t native_package_destroy_app_profiles(const char* package_name,
                                                       char* error_message,
                                                       size_t error_message_size) {
    if (!RequiredString(package_name)) {
        SetError(error_message, error_message_size, "invalid destroyAppProfiles bridge arguments");
        return -EINVAL;
    }
    android::sp<android::os::IInstalld> service = GetInstalld(error_message, error_message_size);
    if (service == nullptr) {
        return -ENODEV;
    }
    return BinderResult(service->destroyAppProfiles(package_name), error_message,
                        error_message_size);
}

extern "C" int32_t native_package_remove_package_dir(const char* package_name,
                                                     const char* package_dir, char* error_message,
                                                     size_t error_message_size) {
    if (!RequiredString(package_name) || !RequiredString(package_dir)) {
        SetError(error_message, error_message_size, "invalid rmPackageDir bridge arguments");
        return -EINVAL;
    }
    android::sp<android::os::IInstalld> service = GetInstalld(error_message, error_message_size);
    if (service == nullptr) {
        return -ENODEV;
    }
    return BinderResult(service->rmPackageDir(package_name, package_dir), error_message,
                        error_message_size);
}

extern "C" int32_t native_package_link_native_library_directory(
        const char* volume_uuid, const char* package_name, const char* native_library_path_32,
        int32_t user_id, int32_t* binder_exception, char* error_message, size_t error_message_size) {
    *binder_exception = 0;
    if (!RequiredString(package_name) || !RequiredString(native_library_path_32) || user_id < 0) {
        SetError(error_message, error_message_size,
                 "invalid linkNativeLibraryDirectory bridge arguments");
        return -EINVAL;
    }
    android::sp<android::os::IInstalld> service = GetInstalld(error_message, error_message_size);
    if (service == nullptr) {
        return -ENODEV;
    }
    return InstallerResult(service->linkNativeLibraryDirectory(OptionalString(volume_uuid),
                                                            package_name, native_library_path_32,
                                                            user_id),
                        binder_exception, error_message, error_message_size);
}
