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

#include "BinderIncrementalService.h"

#include <android-base/logging.h>
#include <android-base/no_destructor.h>
#include <android/content/pm/IDataLoaderManager.h>
#include <android/os/IVold.h>
#include <binder/IResultReceiver.h>
#include <binder/PermissionCache.h>
#include <incfs.h>
#include <sys/stat.h>
#include <uuid/uuid.h>

#include <cerrno>
#include <filesystem>
#include <limits>
#include <memory>
#include <mutex>
#include <system_error>
#include <unordered_map>

#include "ServiceWrappers.h"
#include "path.h"

using namespace std::literals;
using namespace android::incremental;

namespace android::os::incremental {

static constexpr auto kAndroidDataEnv = "ANDROID_DATA"sv;
static constexpr auto kDataDir = "/data"sv;
static constexpr auto kIncrementalSubDir = "incremental"sv;
static constexpr auto kDataLoaderManagerServiceName = "dataloader_manager"sv;

static std::string getIncrementalDir() {
    const char* dataDir = getenv(kAndroidDataEnv.data());
    if (!dataDir || !*dataDir) {
        dataDir = kDataDir.data();
    }
    return path::normalize(path::join(dataDir, kIncrementalSubDir));
}

static bool incFsEnabled() {
    // TODO(b/136132412): use vold to check /sys/fs/incfs/version (per selinux compliance)
    return incfs::enabled();
}

static bool incFsValid(const sp<IVold>& vold) {
    bool enabled = false;
    auto status = vold->incFsEnabled(&enabled);
    if (!status.isOk() || !enabled) {
        return false;
    }
    return true;
}

BinderIncrementalService::BinderIncrementalService(const sp<IServiceManager>& sm)
      : mImpl(RealServiceManager(sm), getIncrementalDir()) {}

int32_t BinderIncrementalService::start(sp<BinderIncrementalService>* service) {
    if (!service) {
        return INCREMENTAL_SERVICE_INVALID_ARGUMENT;
    }
    service->clear();

    if (!incFsEnabled()) {
        return INCREMENTAL_SERVICE_DISABLED;
    }

    IPCThreadState::self()->disableBackgroundScheduling(true);
    sp<IServiceManager> sm(defaultServiceManager());
    if (!sm) {
        return INCREMENTAL_SERVICE_DEPENDENCY_UNAVAILABLE;
    }
    if (sm->checkService(String16{getServiceName()})) {
        return INCREMENTAL_SERVICE_ALREADY_STARTED;
    }

    sp<IBinder> voldBinder(sm->getService(String16("vold")));
    if (voldBinder == nullptr) {
        return INCREMENTAL_SERVICE_DEPENDENCY_UNAVAILABLE;
    }
    sp<IVold> vold = checked_interface_cast<IVold>(voldBinder);
    if (!vold || !incFsValid(vold)) {
        return INCREMENTAL_SERVICE_DEPENDENCY_UNAVAILABLE;
    }

    const String16 dataLoaderManagerName{kDataLoaderManagerServiceName.data(),
                                         kDataLoaderManagerServiceName.size()};
    sp<IBinder> dataLoaderManagerBinder(sm->getService(dataLoaderManagerName));
    if (!dataLoaderManagerBinder ||
        !checked_interface_cast<content::pm::IDataLoaderManager>(dataLoaderManagerBinder)) {
        LOG(ERROR) << "DataLoaderManagerService is unavailable or has an incompatible Binder "
                      "descriptor";
        return INCREMENTAL_SERVICE_DEPENDENCY_UNAVAILABLE;
    }

    sp<BinderIncrementalService> self(new BinderIncrementalService(sm));
    status_t ret = sm->addService(String16{getServiceName()}, self);
    if (ret != android::OK) {
        return ret == android::ALREADY_EXISTS ? INCREMENTAL_SERVICE_ALREADY_STARTED
                                              : INCREMENTAL_SERVICE_REGISTRATION_FAILED;
    }
    sp<ProcessState> ps(ProcessState::self());
    ps->startThreadPool();
    *service = std::move(self);
    return INCREMENTAL_SERVICE_OK;
}

status_t BinderIncrementalService::dump(int fd, const Vector<String16>&) {
    static const android::base::NoDestructor<String16> kDump("android.permission.DUMP");
    if (!PermissionCache::checkCallingPermission(*kDump)) {
        return PERMISSION_DENIED;
    }
    mImpl.onDump(fd);
    return NO_ERROR;
}

bool BinderIncrementalService::onSystemReady() {
    return mImpl.onSystemReady();
}

static binder::Status ok() {
    return binder::Status::ok();
}

binder::Status BinderIncrementalService::openStorage(const std::string& path,
                                                     int32_t* _aidl_return) {
    *_aidl_return = mImpl.openStorage(path);
    return ok();
}

binder::Status BinderIncrementalService::createStorage(
        const ::std::string& path, const ::android::content::pm::DataLoaderParamsParcel& params,
        int32_t createMode, int32_t* _aidl_return) {
    *_aidl_return =
            mImpl.createStorage(path, const_cast<content::pm::DataLoaderParamsParcel&&>(params),
                                android::incremental::IncrementalService::CreateOptions(
                                        createMode));
    return ok();
}

binder::Status BinderIncrementalService::createLinkedStorage(const std::string& path,
                                                             int32_t otherStorageId,
                                                             int32_t createMode,
                                                             int32_t* _aidl_return) {
    *_aidl_return =
            mImpl.createLinkedStorage(path, otherStorageId,
                                      android::incremental::IncrementalService::CreateOptions(
                                              createMode));
    return ok();
}

binder::Status BinderIncrementalService::startLoading(
        int32_t storageId, const ::android::content::pm::DataLoaderParamsParcel& params,
        const ::android::sp<::android::content::pm::IDataLoaderStatusListener>& statusListener,
        const ::android::os::incremental::StorageHealthCheckParams& healthCheckParams,
        const ::android::sp<IStorageHealthListener>& healthListener,
        const ::std::vector<::android::os::incremental::PerUidReadTimeouts>& perUidReadTimeouts,
        bool* _aidl_return) {
    *_aidl_return =
            mImpl.startLoading(storageId, const_cast<content::pm::DataLoaderParamsParcel&&>(params),
                               statusListener, healthCheckParams, healthListener,
                               perUidReadTimeouts);
    return ok();
}

binder::Status BinderIncrementalService::onInstallationComplete(int32_t storageId) {
    mImpl.onInstallationComplete(storageId);
    return ok();
}

binder::Status BinderIncrementalService::makeBindMount(int32_t storageId,
                                                       const std::string& sourcePath,
                                                       const std::string& targetFullPath,
                                                       int32_t bindType, int32_t* _aidl_return) {
    *_aidl_return = mImpl.bind(storageId, sourcePath, targetFullPath,
                               android::incremental::IncrementalService::BindKind(bindType));
    return ok();
}

binder::Status BinderIncrementalService::deleteBindMount(int32_t storageId,
                                                         const std::string& targetFullPath,
                                                         int32_t* _aidl_return) {
    *_aidl_return = mImpl.unbind(storageId, targetFullPath);
    return ok();
}

binder::Status BinderIncrementalService::deleteStorage(int32_t storageId) {
    mImpl.deleteStorage(storageId);
    return ok();
}

binder::Status BinderIncrementalService::disallowReadLogs(int32_t storageId) {
    mImpl.disallowReadLogs(storageId);
    return ok();
}

binder::Status BinderIncrementalService::makeDirectory(int32_t storageId, const std::string& path,
                                                       int32_t* _aidl_return) {
    *_aidl_return = mImpl.makeDir(storageId, path);
    return ok();
}

static std::tuple<int, incfs::FileId, incfs::NewFileParams> toMakeFileParams(
        const android::os::incremental::IncrementalNewFileParams& params) {
    incfs::FileId id;
    if (params.fileId.empty()) {
        if (params.metadata.empty()) {
            return {EINVAL, {}, {}};
        }
        id = IncrementalService::idFromMetadata(params.metadata);
    } else if (params.fileId.size() != sizeof(id)) {
        return {EINVAL, {}, {}};
    } else {
        memcpy(&id, params.fileId.data(), sizeof(id));
    }
    incfs::NewFileParams nfp;
    nfp.size = params.size;
    nfp.metadata = {(const char*)params.metadata.data(), (IncFsSize)params.metadata.size()};
    if (!params.signature) {
        nfp.signature = {};
    } else {
        nfp.signature = {(const char*)params.signature->data(),
                         (IncFsSize)params.signature->size()};
    }
    return {0, id, nfp};
}

static std::span<const uint8_t> toSpan(const ::std::optional<::std::vector<uint8_t>>& content) {
    if (!content) {
        return {};
    }
    // TODO(b/175635923): Replace with {content->data(), content->size()} after libc++ is upgraded.
    // The type of the second std::span ctor param changed from ptrdiff_t to size_t between the old
    // libc++ and the finalized C++20.
    return std::span<const uint8_t>(content->data(), content->size());
}

binder::Status BinderIncrementalService::makeFile(
        int32_t storageId, const std::string& path, int32_t mode,
        const ::android::os::incremental::IncrementalNewFileParams& params,
        const ::std::optional<::std::vector<uint8_t>>& content, int32_t* _aidl_return) {
    auto [err, fileId, nfp] = toMakeFileParams(params);
    if (err) {
        *_aidl_return = err;
        return ok();
    }

    *_aidl_return = mImpl.makeFile(storageId, path, mode, fileId, nfp, toSpan(content));
    return ok();
}
binder::Status BinderIncrementalService::makeFileFromRange(int32_t storageId,
                                                           const std::string& targetPath,
                                                           const std::string& sourcePath,
                                                           int64_t start, int64_t end,
                                                           int32_t* _aidl_return) {
    // TODO(b/136132412): implement this
    *_aidl_return = ENOSYS; // not implemented
    return ok();
}

binder::Status BinderIncrementalService::makeLink(int32_t sourceStorageId,
                                                  const std::string& sourcePath,
                                                  int32_t destStorageId,
                                                  const std::string& destPath,
                                                  int32_t* _aidl_return) {
    *_aidl_return = mImpl.link(sourceStorageId, sourcePath, destStorageId, destPath);
    return ok();
}

binder::Status BinderIncrementalService::unlink(int32_t storageId, const std::string& path,
                                                int32_t* _aidl_return) {
    *_aidl_return = mImpl.unlink(storageId, path);
    return ok();
}

binder::Status BinderIncrementalService::isFileFullyLoaded(int32_t storageId,
                                                           const std::string& path,
                                                           int32_t* _aidl_return) {
    *_aidl_return = (int)mImpl.isFileFullyLoaded(storageId, path);
    return ok();
}

binder::Status BinderIncrementalService::isFullyLoaded(int32_t storageId, int32_t* _aidl_return) {
    *_aidl_return = (int)mImpl.isMountFullyLoaded(storageId);
    return ok();
}

binder::Status BinderIncrementalService::getLoadingProgress(int32_t storageId,
                                                            float* _aidl_return) {
    *_aidl_return = mImpl.getLoadingProgress(storageId).getProgress();
    return ok();
}

binder::Status BinderIncrementalService::getMetadataByPath(int32_t storageId,
                                                           const std::string& path,
                                                           std::vector<uint8_t>* _aidl_return) {
    auto metadata = mImpl.getMetadata(storageId, path);
    _aidl_return->assign(metadata.begin(), metadata.end());
    return ok();
}

static FileId toFileId(const std::vector<uint8_t>& id) {
    FileId fid = {};
    memcpy(&fid, id.data(), std::min(sizeof(fid), id.size()));
    return fid;
}

binder::Status BinderIncrementalService::getMetadataById(int32_t storageId,
                                                         const std::vector<uint8_t>& id,
                                                         std::vector<uint8_t>* _aidl_return) {
    if (id.size() != sizeof(incfs::FileId)) {
        return ok();
    }
    auto fid = toFileId(id);
    auto metadata = mImpl.getMetadata(storageId, fid);
    _aidl_return->assign(metadata.begin(), metadata.end());
    return ok();
}

binder::Status BinderIncrementalService::makeDirectories(int32_t storageId, const std::string& path,
                                                         int32_t* _aidl_return) {
    *_aidl_return = mImpl.makeDirs(storageId, path);
    return ok();
}

binder::Status BinderIncrementalService::configureNativeBinaries(
        int32_t storageId, const std::string& apkFullPath, const std::string& libDirRelativePath,
        const std::string& abi, bool extractNativeLibs, bool* _aidl_return) {
    *_aidl_return = mImpl.configureNativeBinaries(storageId, apkFullPath, libDirRelativePath, abi,
                                                  extractNativeLibs);
    return ok();
}

binder::Status BinderIncrementalService::waitForNativeBinariesExtraction(int storageId,
                                                                         bool* _aidl_return) {
    *_aidl_return = mImpl.waitForNativeBinariesExtraction(storageId);
    return ok();
}

binder::Status BinderIncrementalService::registerLoadingProgressListener(
        int32_t storageId,
        const ::android::sp<::android::os::incremental::IStorageLoadingProgressListener>&
                progressListener,
        bool* _aidl_return) {
    *_aidl_return = mImpl.registerLoadingProgressListener(storageId, progressListener);
    return ok();
}
binder::Status BinderIncrementalService::unregisterLoadingProgressListener(int32_t storageId,
                                                                           bool* _aidl_return) {
    *_aidl_return = mImpl.unregisterLoadingProgressListener(storageId);
    return ok();
}

binder::Status BinderIncrementalService::getMetrics(int32_t storageId,
                                                    android::os::PersistableBundle* _aidl_return) {
    mImpl.getMetrics(storageId, _aidl_return);
    return ok();
}

namespace {

static_assert(INCREMENTAL_DATA_LOADER_TYPE_INCREMENTAL ==
              static_cast<int32_t>(content::pm::DataLoaderType::INCREMENTAL));
static_assert(INCREMENTAL_DATA_LOADER_DESTROYED ==
              content::pm::IDataLoaderStatusListener::DATA_LOADER_DESTROYED);
static_assert(INCREMENTAL_DATA_LOADER_IMAGE_READY ==
              content::pm::IDataLoaderStatusListener::DATA_LOADER_IMAGE_READY);
static_assert(INCREMENTAL_DATA_LOADER_UNRECOVERABLE ==
              content::pm::IDataLoaderStatusListener::DATA_LOADER_UNRECOVERABLE);
static_assert(INCREMENTAL_STORAGE_HEALTH_OK == IStorageHealthListener::HEALTH_STATUS_OK);
static_assert(INCREMENTAL_STORAGE_HEALTH_UNHEALTHY ==
              IStorageHealthListener::HEALTH_STATUS_UNHEALTHY);

content::pm::DataLoaderParamsParcel toDataLoaderParams(const IncrementalDataLoaderParams& params) {
    content::pm::DataLoaderParamsParcel result;
    result.type = static_cast<content::pm::DataLoaderType>(params.type);
    result.packageName = params.package_name ? params.package_name : "";
    result.className = params.class_name ? params.class_name : "";
    result.arguments = params.arguments ? params.arguments : "";
    return result;
}

int normalizeErrno(int error) {
    return error > 0 ? -error : error;
}

bool validSpan(const IncrementalByteSpan& span) {
    return span.size == 0 ||
            (span.data != nullptr && span.size <= std::numeric_limits<size_t>::max());
}

struct CallbackTarget {
    CallbackTarget(IncrementalFileSessionHandle session, uint64_t generation, StorageId storage,
                   const IncrementalFileSessionCallbacks& callbacks)
          : session(session), generation(generation), storage(storage), callbacks(callbacks) {
        if (callbacks.context) {
            callbacks.retain_context(callbacks.context);
        }
    }

    ~CallbackTarget() {
        if (callbacks.context) {
            callbacks.release_context(callbacks.context);
        }
    }

    const IncrementalFileSessionHandle session;
    const uint64_t generation;
    const StorageId storage;
    const IncrementalFileSessionCallbacks callbacks;
};

class CallbackState {
public:
    int set(IncrementalFileSessionHandle session, uint64_t generation, StorageId storage,
            const IncrementalFileSessionCallbacks* callbacks) {
        if (generation == 0 || storage == IncrementalService::kInvalidStorageId) {
            return -EINVAL;
        }

        IncrementalFileSessionCallbacks copy = {};
        if (callbacks) {
            copy = *callbacks;
            if (copy.context && (!copy.retain_context || !copy.release_context)) {
                return -EINVAL;
            }
            if (!copy.context && (copy.retain_context || copy.release_context)) {
                return -EINVAL;
            }
        }

        auto target = std::make_shared<CallbackTarget>(session, generation, storage, copy);
        std::shared_ptr<const CallbackTarget> previous;
        {
            std::lock_guard lock(mMutex);
            previous = std::exchange(mTarget, std::move(target));
        }
        previous.reset();
        return 0;
    }

    void deactivate() {
        std::shared_ptr<const CallbackTarget> previous;
        {
            std::lock_guard lock(mMutex);
            previous = std::exchange(mTarget, {});
        }
        previous.reset();
    }

    void status(int32_t dataLoaderId, int32_t status) const {
        auto target = get();
        if (target) {
            std::lock_guard lock(mSignalMutex);
            if (mSignalGeneration != target->generation) {
                mSignalGeneration = target->generation;
                mImageReady = false;
            }
            if (status == INCREMENTAL_DATA_LOADER_IMAGE_READY) {
                mImageReady = true;
            }
        }
        if (target && target->callbacks.on_status) {
            target->callbacks.on_status(target->callbacks.context, target->session,
                                        target->generation, dataLoaderId, status);
        }
    }

    void health(int32_t /*storageId*/, int32_t status) const {
        auto target = get();
        if (target && target->callbacks.on_health) {
            target->callbacks.on_health(target->callbacks.context, target->session,
                                        target->generation, target->storage, status);
        }
    }

    void progress(int32_t /*storageId*/, float progress) const {
        auto target = get();
        if (target && target->callbacks.on_progress) {
            target->callbacks.on_progress(target->callbacks.context, target->session,
                                          target->generation, target->storage, progress);
        }
    }

    bool imageReady(uint64_t generation) const {
        std::lock_guard lock(mSignalMutex);
        return mSignalGeneration == generation && mImageReady;
    }

    bool hasHealthCallback() const {
        auto target = get();
        return target && target->callbacks.on_health;
    }

    bool hasProgressCallback() const {
        auto target = get();
        return target && target->callbacks.on_progress;
    }

private:
    std::shared_ptr<const CallbackTarget> get() const {
        std::lock_guard lock(mMutex);
        return mTarget;
    }

    mutable std::mutex mMutex;
    std::shared_ptr<const CallbackTarget> mTarget;
    mutable std::mutex mSignalMutex;
    mutable uint64_t mSignalGeneration = 0;
    mutable bool mImageReady = false;
};

class NativeStatusListener final : public content::pm::BnDataLoaderStatusListener {
public:
    explicit NativeStatusListener(std::shared_ptr<CallbackState> callbacks)
          : mCallbacks(std::move(callbacks)) {}

    binder::Status onStatusChanged(int32_t dataLoaderId, int32_t status) final {
        mCallbacks->status(dataLoaderId, status);
        return binder::Status::ok();
    }

private:
    const std::shared_ptr<CallbackState> mCallbacks;
};

class NativeHealthListener final : public BnStorageHealthListener {
public:
    explicit NativeHealthListener(std::shared_ptr<CallbackState> callbacks)
          : mCallbacks(std::move(callbacks)) {}

    binder::Status onHealthStatus(int32_t storageId, int32_t status) final {
        mCallbacks->health(storageId, status);
        return binder::Status::ok();
    }

private:
    const std::shared_ptr<CallbackState> mCallbacks;
};

class NativeProgressListener final : public BnStorageLoadingProgressListener {
public:
    explicit NativeProgressListener(std::shared_ptr<CallbackState> callbacks)
          : mCallbacks(std::move(callbacks)) {}

    binder::Status onStorageLoadingProgressChanged(int32_t storageId, float progress) final {
        mCallbacks->progress(storageId, progress);
        return binder::Status::ok();
    }

private:
    const std::shared_ptr<CallbackState> mCallbacks;
};

} // namespace

class NativeIncrementalFileSession {
public:
    static std::shared_ptr<NativeIncrementalFileSession> initialize(
            const sp<BinderIncrementalService>& service, std::string stageDir,
            const char* inheritedDir, const IncrementalDataLoaderParams& dataLoaderParams,
            int* error) {
        if (dataLoaderParams.type !=
            static_cast<int32_t>(content::pm::DataLoaderType::INCREMENTAL)) {
            *error = -EINVAL;
            return nullptr;
        }
        auto& impl = service->mImpl;
        const auto params = toDataLoaderParams(dataLoaderParams);
        const auto normalizedStage = path::normalize(stageDir);
        StorageId inheritedStorage = IncrementalService::kInvalidStorageId;
        StorageId defaultStorage = impl.openStorage(normalizedStage);

        if (inheritedDir && *inheritedDir) {
            inheritedStorage = impl.openStorage(path::normalize(inheritedDir));
        }

        if (inheritedStorage != IncrementalService::kInvalidStorageId &&
            params.packageName == "android" &&
            impl.isMountFullyLoaded(inheritedStorage) != incfs::LoadingState::Full) {
            *error = -ENODATA;
            return nullptr;
        }

        if (defaultStorage == IncrementalService::kInvalidStorageId) {
            if (inheritedStorage != IncrementalService::kInvalidStorageId) {
                struct stat stageStat = {};
                if (stat(normalizedStage.c_str(), &stageStat) != 0) {
                    *error = -errno;
                    return nullptr;
                }
                defaultStorage =
                        impl.createLinkedStorage(normalizedStage, inheritedStorage,
                                                 static_cast<IncrementalService::CreateOptions>(
                                                         IncrementalService::CreateNew |
                                                         IncrementalService::TemporaryBind));
                if (defaultStorage == IncrementalService::kInvalidStorageId) {
                    *error = -EIO;
                    return nullptr;
                }
                if (chmod(normalizedStage.c_str(), stageStat.st_mode & 07777) != 0) {
                    *error = -errno;
                    impl.deleteStorage(defaultStorage);
                    return nullptr;
                }
            } else {
                defaultStorage = impl.createStorage(normalizedStage, params,
                                                    static_cast<IncrementalService::CreateOptions>(
                                                            IncrementalService::CreateNew |
                                                            IncrementalService::TemporaryBind));
                if (defaultStorage == IncrementalService::kInvalidStorageId) {
                    *error = -EIO;
                    return nullptr;
                }
            }
        }

        *error = 0;
        return std::shared_ptr<NativeIncrementalFileSession>(
                new NativeIncrementalFileSession(service, std::move(stageDir), inheritedStorage,
                                                 defaultStorage));
    }

    void setHandle(IncrementalFileSessionHandle handle) { mHandle = handle; }
    const std::string& stageDir() const { return mStageDir; }

    int makeFile(const char* filePath, const ::IncrementalNewFileParams& params) {
        if (!filePath || !*filePath || params.size < 0 || !validSpan(params.file_id) ||
            !validSpan(params.metadata) || !validSpan(params.signature) ||
            !validSpan(params.content)) {
            return -EINVAL;
        }
        if (params.metadata.size > std::numeric_limits<IncFsSize>::max() ||
            params.signature.size > std::numeric_limits<IncFsSize>::max()) {
            return -E2BIG;
        }
        if (params.file_id.size != 0 && params.file_id.size != sizeof(FileId)) {
            return -EINVAL;
        }

        std::lock_guard lock(mMutex);
        if (mComplete) {
            return -EALREADY;
        }
        if (params.skip_if_exists) {
            struct stat fileStat = {};
            if (stat(path::join(mStageDir, filePath).c_str(), &fileStat) == 0) {
                return 0;
            }
            if (errno != ENOENT) {
                return -errno;
            }
        }

        FileId id = {};
        if (params.file_id.size) {
            memcpy(&id, params.file_id.data, sizeof(id));
        } else if (params.metadata.size) {
            id = IncrementalService::idFromMetadata(
                    std::span(params.metadata.data, static_cast<size_t>(params.metadata.size)));
        } else if (params.content.data) {
            uuid_t uuid;
            uuid_generate(uuid);
            static_assert(sizeof(uuid) == sizeof(id));
            memcpy(&id, uuid, sizeof(id));
        } else {
            return -EINVAL;
        }

        incfs::NewFileParams nativeParams;
        nativeParams.size = params.size;
        nativeParams.metadata = {reinterpret_cast<const char*>(params.metadata.data),
                                 static_cast<IncFsSize>(params.metadata.size)};
        nativeParams.signature = {reinterpret_cast<const char*>(params.signature.data),
                                  static_cast<IncFsSize>(params.signature.size)};
        return normalizeErrno(
                mService->mImpl.makeFile(mDefaultStorage, filePath, params.mode, id, nativeParams,
                                         std::span(params.content.data,
                                                   static_cast<size_t>(params.content.size))));
    }

    int makeLink(const char* relativePath, const char* fromBase, const char* toBase,
                 int32_t* linked) {
        if (!relativePath || !fromBase || !toBase || !linked) {
            return -EINVAL;
        }
        *linked = 0;
        std::lock_guard lock(mMutex);
        if (mComplete) {
            return -EALREADY;
        }
        if (mInheritedStorage == IncrementalService::kInvalidStorageId) {
            return 0;
        }
        const auto source = path::join(fromBase, relativePath);
        const auto destination = path::join(toBase, relativePath);
        const int result = normalizeErrno(
                mService->mImpl.link(mInheritedStorage, source, mDefaultStorage, destination));
        if (result == 0) {
            *linked = 1;
        }
        return result;
    }

    int startLoading(uint64_t generation, const IncrementalDataLoaderParams& params,
                     const IncrementalFileSessionCallbacks* callbacks,
                     const IncrementalStorageHealthCheckParams* healthCheck,
                     const IncrementalPerUidReadTimeouts* perUidTimeouts,
                     uint64_t perUidTimeoutCount) {
        if (params.type != static_cast<int32_t>(content::pm::DataLoaderType::INCREMENTAL)) {
            return -EINVAL;
        }
        if (perUidTimeoutCount > 65536 || (perUidTimeoutCount && !perUidTimeouts)) {
            return -EINVAL;
        }
        std::lock_guard lock(mMutex);
        if (mComplete) {
            return -EALREADY;
        }
        if (mHandoffStorage != IncrementalService::kInvalidStorageId) {
            return -EALREADY;
        }
        if (generation == 0 || generation <= mGeneration) {
            return -ESTALE;
        }

        auto dataLoaderCallbacks = std::make_shared<CallbackState>();
        int callbackResult =
                dataLoaderCallbacks->set(mHandle, generation, mDefaultStorage, callbacks);
        if (callbackResult != 0) {
            return callbackResult;
        }
        callbackResult = mProgressCallbacks->set(mHandle, generation, mDefaultStorage, callbacks);
        if (callbackResult != 0) {
            dataLoaderCallbacks->deactivate();
            return callbackResult;
        }
        const sp<NativeStatusListener> statusListener =
                sp<NativeStatusListener>::make(dataLoaderCallbacks);
        const sp<NativeHealthListener> healthListener =
                sp<NativeHealthListener>::make(dataLoaderCallbacks);

        std::vector<PerUidReadTimeouts> nativeTimeouts;
        nativeTimeouts.reserve(static_cast<size_t>(perUidTimeoutCount));
        for (uint64_t i = 0; i < perUidTimeoutCount; ++i) {
            PerUidReadTimeouts timeout;
            timeout.uid = perUidTimeouts[i].uid;
            timeout.minTimeUs = perUidTimeouts[i].min_time_us;
            timeout.minPendingTimeUs = perUidTimeouts[i].min_pending_time_us;
            timeout.maxPendingTimeUs = perUidTimeouts[i].max_pending_time_us;
            nativeTimeouts.push_back(timeout);
        }

        StorageHealthCheckParams nativeHealth = {};
        if (healthCheck) {
            nativeHealth.blockedTimeoutMs = healthCheck->blocked_timeout_ms;
            nativeHealth.unhealthyTimeoutMs = healthCheck->unhealthy_timeout_ms;
            nativeHealth.unhealthyMonitoringMs = healthCheck->unhealthy_monitoring_ms;
        } else {
            nativeHealth.blockedTimeoutMs = -1;
        }

        if (!mProgressRegistered && mProgressCallbacks->hasProgressCallback()) {
            if (!mService->mImpl.registerLoadingProgressListener(mDefaultStorage,
                                                                 mProgressListener)) {
                dataLoaderCallbacks->deactivate();
                mProgressCallbacks->deactivate();
                return -EIO;
            }
            mProgressRegistered = true;
        }

        const sp<IStorageHealthListener> optionalHealthListener =
                dataLoaderCallbacks->hasHealthCallback() ? healthListener : nullptr;
        const bool started =
                mService->mImpl.startLoading(mDefaultStorage, toDataLoaderParams(params),
                                             statusListener, nativeHealth, optionalHealthListener,
                                             std::move(nativeTimeouts));

        // startLoading synchronously removes the previous DataLoaderStub. Only now can previous
        // bridges be deactivated without relabeling their final callbacks as this generation.
        for (const auto& previous : mDataLoaderCallbacks) {
            previous->deactivate();
        }
        mDataLoaderCallbacks.clear();
        mDataLoaderCallbacks.push_back(std::move(dataLoaderCallbacks));
        mGeneration = generation;
        if (!started) {
            return -EIO;
        }
        return 0;
    }

    int disallowReadLogs() {
        std::lock_guard lock(mMutex);
        if (mComplete) {
            return -EALREADY;
        }
        mService->mImpl.disallowReadLogs(mDefaultStorage);
        return 0;
    }

    int isFullyLoaded(int32_t* fullyLoaded) {
        if (!fullyLoaded) {
            return -EINVAL;
        }
        std::lock_guard lock(mMutex);
        if (mComplete) {
            return -EALREADY;
        }
        const auto state = mService->mImpl.isMountFullyLoaded(mDefaultStorage);
        const int result = static_cast<int>(state);
        if (result < 0) {
            return result;
        }
        *fullyLoaded = state == incfs::LoadingState::Full;
        return 0;
    }

    int getLoadingProgress(float* progress) {
        if (!progress) {
            return -EINVAL;
        }
        std::lock_guard lock(mMutex);
        if (mComplete) {
            return -EALREADY;
        }
        const auto loading = mService->mImpl.getLoadingProgress(mDefaultStorage);
        if (loading.isError()) {
            return loading.totalBlocks;
        }
        *progress = loading.getProgress();
        return 0;
    }

    int finalize(uint64_t generation, IncrementalInstallFinalizeAction action,
                 const char* finalCodePath) {
        std::lock_guard lock(mMutex);
        if (mComplete) {
            return -EALREADY;
        }
        if (generation == 0 || generation != mGeneration) {
            return -ESTALE;
        }

        switch (action) {
            case INCREMENTAL_INSTALL_HANDOFF:
                return handoffCodePathLocked(generation, finalCodePath);
            case INCREMENTAL_INSTALL_COMPLETE:
                if (finalCodePath) {
                    return -EINVAL;
                }
                return completeLocked(generation);
            case INCREMENTAL_INSTALL_CANCEL:
                if (finalCodePath) {
                    return -EINVAL;
                }
                return cancelLocked();
        }
        return -EINVAL;
    }

    int cleanupAndMarkComplete() {
        std::lock_guard lock(mMutex);
        if (mComplete) {
            return -EALREADY;
        }
        if (mGeneration == 0 || mHandoffStorage == IncrementalService::kInvalidStorageId) {
            return -ENODATA;
        }
        return completeLocked(mGeneration);
    }

    int cancel() {
        std::lock_guard lock(mMutex);
        if (mComplete) {
            return -EALREADY;
        }
        return cancelLocked();
    }

private:
    int handoffCodePathLocked(uint64_t generation, const char* finalCodePath) {
        if (!finalCodePath || !*finalCodePath) {
            return -EINVAL;
        }
        const std::string normalizedFinal = path::normalize(finalCodePath);
        if (!path::isAbsolute(normalizedFinal)) {
            return -EINVAL;
        }
        const std::string targetParent(path::dirname(normalizedFinal));
        const std::string targetName(path::basename(normalizedFinal));
        if (targetParent.empty() || targetName.empty() || targetName == "." || targetName == "..") {
            return -EINVAL;
        }
        if (mHandoffStorage != IncrementalService::kInvalidStorageId) {
            return mHandoffGeneration == generation && mFinalCodePath == normalizedFinal
                    ? 0
                    : -EALREADY;
        }
        if (mDataLoaderCallbacks.empty() || !mDataLoaderCallbacks.back()->imageReady(generation)) {
            return -EAGAIN;
        }

        struct stat parentStat = {};
        if (stat(targetParent.c_str(), &parentStat) != 0) {
            return -errno;
        }
        if (!S_ISDIR(parentStat.st_mode)) {
            return -ENOTDIR;
        }

        const StorageId linkedStorage =
                mService->mImpl.createLinkedStorage(targetParent, mDefaultStorage,
                                                    static_cast<IncrementalService::CreateOptions>(
                                                            IncrementalService::CreateNew |
                                                            IncrementalService::PermanentBind));
        if (linkedStorage == IncrementalService::kInvalidStorageId) {
            return -EIO;
        }
        const auto rollback = [this, linkedStorage, &targetParent]() {
            return normalizeErrno(mService->mImpl.unbind(linkedStorage, targetParent));
        };
        if (chmod(targetParent.c_str(), parentStat.st_mode & 07777) != 0) {
            const int result = -errno;
            (void)rollback();
            return result;
        }
        if (const int result = normalizeErrno(mService->mImpl.makeDir(linkedStorage, targetName));
            result != 0) {
            (void)rollback();
            return result;
        }

        namespace fs = std::filesystem;
        std::error_code error;
        const fs::path stagePath(mStageDir);
        fs::recursive_directory_iterator cursor(stagePath, fs::directory_options::none, error);
        const fs::recursive_directory_iterator end;
        if (error) {
            (void)rollback();
            return -error.value();
        }
        while (cursor != end) {
            const fs::directory_entry entry = *cursor;
            const fs::path relative = entry.path().lexically_relative(stagePath);
            if (relative.empty() || relative.native().starts_with("..")) {
                (void)rollback();
                return -EINVAL;
            }
            const std::string destination = path::join(targetName, relative.generic_string());
            const bool isDirectory = entry.is_directory(error);
            if (error) {
                (void)rollback();
                return -error.value();
            }
            const int result = isDirectory
                    ? normalizeErrno(mService->mImpl.makeDir(linkedStorage, destination))
                    : normalizeErrno(mService->mImpl.link(mDefaultStorage, entry.path().native(),
                                                          linkedStorage, destination));
            if (result != 0) {
                (void)rollback();
                return result;
            }
            cursor.increment(error);
            if (error) {
                (void)rollback();
                return -error.value();
            }
        }

        mHandoffStorage = linkedStorage;
        mHandoffGeneration = generation;
        mHandoffTarget = targetParent;
        mFinalCodePath = normalizedFinal;
        return 0;
    }

    int completeLocked(uint64_t generation) {
        if (mHandoffStorage == IncrementalService::kInvalidStorageId ||
            mHandoffGeneration != generation) {
            return -ENODATA;
        }

        if (mProgressRegistered) {
            if (!mService->mImpl.registerLoadingProgressListener(mHandoffStorage,
                                                                 mProgressListener)) {
                return -EIO;
            }
            (void)mService->mImpl.unregisterLoadingProgressListener(mDefaultStorage);
            mProgressRegistered = false;
            mInstalledProgressRegistered = true;
        }

        const int unbindResult = normalizeErrno(mService->mImpl.unbind(mDefaultStorage, mStageDir));
        if (unbindResult != 0) {
            return unbindResult;
        }
        mService->mImpl.onInstallationComplete(mDefaultStorage);
        mComplete = true;
        return 0;
    }

    int cancelLocked() {
        mProgressCallbacks->deactivate();
        for (const auto& callbacks : mDataLoaderCallbacks) {
            callbacks->deactivate();
        }
        mDataLoaderCallbacks.clear();
        if (mProgressRegistered) {
            mService->mImpl.unregisterLoadingProgressListener(mDefaultStorage);
            mProgressRegistered = false;
        }
        if (mInstalledProgressRegistered) {
            (void)mService->mImpl.unregisterLoadingProgressListener(mHandoffStorage);
            mInstalledProgressRegistered = false;
        }

        int firstError = 0;
        if (mHandoffStorage != IncrementalService::kInvalidStorageId) {
            firstError = normalizeErrno(mService->mImpl.unbind(mHandoffStorage, mHandoffTarget));
            if (firstError == 0) {
                mHandoffStorage = IncrementalService::kInvalidStorageId;
                mHandoffTarget.clear();
                mFinalCodePath.clear();
                mHandoffGeneration = 0;
            }
        }
        const int unbindResult = normalizeErrno(mService->mImpl.unbind(mDefaultStorage, mStageDir));
        if (firstError == 0) {
            firstError = unbindResult;
        }
        mService->mImpl.onInstallationComplete(mDefaultStorage);
        if (firstError == 0) {
            mComplete = true;
        }
        return firstError;
    }

    NativeIncrementalFileSession(sp<BinderIncrementalService> service, std::string stageDir,
                                 StorageId inheritedStorage, StorageId defaultStorage)
          : mService(std::move(service)),
            mStageDir(path::normalize(stageDir)),
            mInheritedStorage(inheritedStorage),
            mDefaultStorage(defaultStorage),
            mProgressCallbacks(std::make_shared<CallbackState>()),
            mProgressListener(sp<NativeProgressListener>::make(mProgressCallbacks)) {}

    const sp<BinderIncrementalService> mService;
    const std::string mStageDir;
    const StorageId mInheritedStorage;
    const StorageId mDefaultStorage;
    const std::shared_ptr<CallbackState> mProgressCallbacks;
    const sp<NativeProgressListener> mProgressListener;

    std::mutex mMutex;
    std::vector<std::shared_ptr<CallbackState>> mDataLoaderCallbacks;
    IncrementalFileSessionHandle mHandle = 0;
    uint64_t mGeneration = 0;
    uint64_t mHandoffGeneration = 0;
    StorageId mHandoffStorage = IncrementalService::kInvalidStorageId;
    std::string mHandoffTarget;
    std::string mFinalCodePath;
    bool mProgressRegistered = false;
    bool mInstalledProgressRegistered = false;
    bool mComplete = false;
};

} // namespace android::os::incremental

namespace {

struct IncrementalServiceLifecycle {
    std::mutex mutex;
    android::sp<android::os::incremental::BinderIncrementalService> service;
    bool started = false;
    IncrementalServiceHandle activeHandle = 0;
    IncrementalServiceHandle nextHandle = 1;
    IncrementalFileSessionHandle nextFileSessionHandle = 1;
    std::unordered_map<IncrementalFileSessionHandle,
                       std::shared_ptr<android::os::incremental::NativeIncrementalFileSession>>
            fileSessions;
    std::unordered_map<std::string, IncrementalFileSessionHandle> fileSessionsByStage;
};

IncrementalServiceLifecycle& lifecycle() {
    static android::base::NoDestructor<IncrementalServiceLifecycle> instance;
    return *instance;
}

android::sp<android::os::incremental::BinderIncrementalService> serviceForHandle(
        IncrementalServiceHandle handle) {
    auto& state = lifecycle();
    std::lock_guard lock(state.mutex);
    if (handle == 0 || handle != state.activeHandle || !state.service) {
        return nullptr;
    }
    return state.service;
}

std::shared_ptr<android::os::incremental::NativeIncrementalFileSession> fileSessionForHandle(
        IncrementalFileSessionHandle handle) {
    auto& state = lifecycle();
    std::lock_guard lock(state.mutex);
    if (handle == 0 || !state.service || state.activeHandle == 0) {
        return nullptr;
    }
    const auto it = state.fileSessions.find(handle);
    return it == state.fileSessions.end() ? nullptr : it->second;
}

} // namespace

int32_t Incremental_IncrementalService_Start(IncrementalServiceHandle* handle) {
    if (!handle) {
        return INCREMENTAL_SERVICE_INVALID_ARGUMENT;
    }
    *handle = 0;

    auto& state = lifecycle();
    std::lock_guard lock(state.mutex);
    if (state.started) {
        return INCREMENTAL_SERVICE_ALREADY_STARTED;
    }

    android::sp<android::os::incremental::BinderIncrementalService> service;
    const int32_t status = android::os::incremental::BinderIncrementalService::start(&service);
    if (status != INCREMENTAL_SERVICE_OK) {
        return status;
    }

    IncrementalServiceHandle newHandle = state.nextHandle++;
    if (newHandle == 0) {
        newHandle = state.nextHandle++;
    }
    state.service = std::move(service);
    state.started = true;
    state.activeHandle = newHandle;
    *handle = newHandle;
    return INCREMENTAL_SERVICE_OK;
}

int32_t Incremental_IncrementalService_OnSystemReady(IncrementalServiceHandle handle) {
    auto service = serviceForHandle(handle);
    if (!service) {
        return INCREMENTAL_SERVICE_INVALID_HANDLE;
    }
    return service->onSystemReady() ? INCREMENTAL_SERVICE_OK
                                    : INCREMENTAL_SERVICE_ALREADY_SYSTEM_READY;
}

int32_t Incremental_IncrementalService_OnDump(IncrementalServiceHandle handle, int32_t fd) {
    if (fd < 0) {
        return INCREMENTAL_SERVICE_INVALID_ARGUMENT;
    }
    auto service = serviceForHandle(handle);
    if (!service) {
        return INCREMENTAL_SERVICE_INVALID_HANDLE;
    }
    return service->dump(fd, {});
}

int32_t Incremental_IncrementalService_RmPackageDir(IncrementalServiceHandle handle,
                                                   const char* codePath) {
    if (!codePath || !*codePath) {
        return INCREMENTAL_SERVICE_INVALID_ARGUMENT;
    }
    auto service = serviceForHandle(handle);
    if (!service) {
        return INCREMENTAL_SERVICE_INVALID_HANDLE;
    }

    const auto normalizedPath = android::incremental::path::normalize(codePath);
    IncrementalFileSessionHandle fileSessionHandle = 0;
    {
        auto& state = lifecycle();
        std::lock_guard lock(state.mutex);
        const auto it = state.fileSessionsByStage.find(normalizedPath);
        if (it != state.fileSessionsByStage.end()) {
            fileSessionHandle = it->second;
        }
    }
    if (fileSessionHandle != 0) {
        const int32_t releaseStatus =
                Incremental_IncrementalFileSession_Release(fileSessionHandle);
        if (releaseStatus != INCREMENTAL_SERVICE_OK) {
            return releaseStatus;
        }
    }

    int32_t storageId = IncrementalService::kInvalidStorageId;
    const auto openStatus = service->openStorage(normalizedPath, &storageId);
    if (!openStatus.isOk()) {
        return -EIO;
    }
    if (storageId == IncrementalService::kInvalidStorageId) {
        return INCREMENTAL_SERVICE_OK;
    }
    int32_t unbindResult = 0;
    const auto unbindStatus = service->deleteBindMount(storageId, normalizedPath, &unbindResult);
    return unbindStatus.isOk() ? unbindResult : -EIO;
}

int32_t Incremental_IncrementalService_ConfigureNativeBinaries(
        IncrementalServiceHandle handle, const char* apkFullPath,
        const char* libDirRelativePath, const char* abi, uint8_t extractNativeLibs) {
    if (!apkFullPath || !*apkFullPath || !libDirRelativePath || !abi || !*abi) {
        return INCREMENTAL_SERVICE_INVALID_ARGUMENT;
    }
    auto service = serviceForHandle(handle);
    if (!service) {
        return INCREMENTAL_SERVICE_INVALID_HANDLE;
    }

    const auto normalizedApkPath = android::incremental::path::normalize(apkFullPath);
    const std::string apkParent(android::incremental::path::dirname(normalizedApkPath));
    int32_t storageId = IncrementalService::kInvalidStorageId;
    const auto openStatus = service->openStorage(apkParent, &storageId);
    if (!openStatus.isOk() || storageId == IncrementalService::kInvalidStorageId) {
        return -ENOENT;
    }
    bool configured = false;
    const auto configureStatus = service->configureNativeBinaries(
            storageId, normalizedApkPath, libDirRelativePath, abi, extractNativeLibs != 0,
            &configured);
    return configureStatus.isOk() && configured ? INCREMENTAL_SERVICE_OK : -EIO;
}

int32_t Incremental_IncrementalService_WaitForNativeBinariesExtraction(
        IncrementalServiceHandle handle, const char* finalCodePath) {
    if (!finalCodePath || !*finalCodePath) {
        return INCREMENTAL_SERVICE_INVALID_ARGUMENT;
    }
    auto service = serviceForHandle(handle);
    if (!service) {
        return INCREMENTAL_SERVICE_INVALID_HANDLE;
    }

    const auto normalizedCodePath = android::incremental::path::normalize(finalCodePath);
    int32_t storageId = IncrementalService::kInvalidStorageId;
    const auto openStatus = service->openStorage(normalizedCodePath, &storageId);
    if (!openStatus.isOk() || storageId == IncrementalService::kInvalidStorageId) {
        return -ENOENT;
    }
    bool completed = false;
    const auto waitStatus = service->waitForNativeBinariesExtraction(storageId, &completed);
    return waitStatus.isOk() && completed ? INCREMENTAL_SERVICE_OK : -EIO;
}

int32_t Incremental_IncrementalService_Release(IncrementalServiceHandle handle) {
    auto& state = lifecycle();
    std::lock_guard lock(state.mutex);
    if (handle == 0 || handle != state.activeHandle || !state.service) {
        return INCREMENTAL_SERVICE_INVALID_HANDLE;
    }
    if (!state.fileSessions.empty()) {
        return INCREMENTAL_SERVICE_RESOURCE_BUSY;
    }
    state.activeHandle = 0;
    state.service.clear();
    return INCREMENTAL_SERVICE_OK;
}

int32_t Incremental_IncrementalFileSession_Initialize(
        IncrementalServiceHandle serviceHandle, const char* stageDir, const char* inheritedDir,
        const IncrementalDataLoaderParams* dataLoaderParams,
        IncrementalFileSessionHandle* sessionHandle) {
    if (!stageDir || !*stageDir || !dataLoaderParams || !sessionHandle) {
        return -EINVAL;
    }
    *sessionHandle = 0;

    auto& state = lifecycle();
    std::lock_guard lock(state.mutex);
    if (serviceHandle == 0 || serviceHandle != state.activeHandle || !state.service) {
        return INCREMENTAL_SERVICE_INVALID_HANDLE;
    }

    const auto normalizedStage = android::incremental::path::normalize(stageDir);
    if (!android::incremental::path::isAbsolute(normalizedStage)) {
        return -EINVAL;
    }
    if (state.fileSessionsByStage.find(normalizedStage) != state.fileSessionsByStage.end()) {
        return -EEXIST;
    }

    int error = 0;
    auto session =
            android::os::incremental::NativeIncrementalFileSession::initialize(state.service,
                                                                               normalizedStage,
                                                                               inheritedDir,
                                                                               *dataLoaderParams,
                                                                               &error);
    if (!session) {
        return error != 0 ? error : -EIO;
    }

    IncrementalFileSessionHandle handle = state.nextFileSessionHandle++;
    while (handle == 0 || state.fileSessions.find(handle) != state.fileSessions.end()) {
        handle = state.nextFileSessionHandle++;
    }
    session->setHandle(handle);
    state.fileSessions.emplace(handle, std::move(session));
    state.fileSessionsByStage.emplace(normalizedStage, handle);
    *sessionHandle = handle;
    return 0;
}

int32_t Incremental_IncrementalFileSession_MakeFile(IncrementalFileSessionHandle sessionHandle,
                                                    const char* path,
                                                    const IncrementalNewFileParams* params) {
    if (!params) {
        return -EINVAL;
    }
    auto session = fileSessionForHandle(sessionHandle);
    return session ? session->makeFile(path, *params) : INCREMENTAL_SERVICE_INVALID_HANDLE;
}

int32_t Incremental_IncrementalFileSession_MakeLink(IncrementalFileSessionHandle sessionHandle,
                                                    const char* relativePath, const char* fromBase,
                                                    const char* toBase, int32_t* linked) {
    if (!linked) {
        return -EINVAL;
    }
    *linked = 0;
    auto session = fileSessionForHandle(sessionHandle);
    return session ? session->makeLink(relativePath, fromBase, toBase, linked)
                   : INCREMENTAL_SERVICE_INVALID_HANDLE;
}

int32_t Incremental_IncrementalFileSession_StartLoading(
        IncrementalFileSessionHandle sessionHandle, uint64_t generation,
        const IncrementalDataLoaderParams* dataLoaderParams,
        const IncrementalFileSessionCallbacks* callbacks,
        const IncrementalStorageHealthCheckParams* healthCheck,
        const IncrementalPerUidReadTimeouts* perUidTimeouts, uint64_t perUidTimeoutCount) {
    if (!dataLoaderParams) {
        return -EINVAL;
    }
    auto session = fileSessionForHandle(sessionHandle);
    return session ? session->startLoading(generation, *dataLoaderParams, callbacks, healthCheck,
                                           perUidTimeouts, perUidTimeoutCount)
                   : INCREMENTAL_SERVICE_INVALID_HANDLE;
}

int32_t Incremental_IncrementalFileSession_DisallowReadLogs(
        IncrementalFileSessionHandle sessionHandle) {
    auto session = fileSessionForHandle(sessionHandle);
    return session ? session->disallowReadLogs() : INCREMENTAL_SERVICE_INVALID_HANDLE;
}

int32_t Incremental_IncrementalFileSession_IsFullyLoaded(IncrementalFileSessionHandle sessionHandle,
                                                         int32_t* fullyLoaded) {
    if (!fullyLoaded) {
        return -EINVAL;
    }
    *fullyLoaded = 0;
    auto session = fileSessionForHandle(sessionHandle);
    return session ? session->isFullyLoaded(fullyLoaded) : INCREMENTAL_SERVICE_INVALID_HANDLE;
}

int32_t Incremental_IncrementalFileSession_GetLoadingProgress(
        IncrementalFileSessionHandle sessionHandle, float* progress) {
    if (!progress) {
        return -EINVAL;
    }
    *progress = -1.0f;
    auto session = fileSessionForHandle(sessionHandle);
    return session ? session->getLoadingProgress(progress) : INCREMENTAL_SERVICE_INVALID_HANDLE;
}

int32_t Incremental_IncrementalFileSession_Finalize(IncrementalFileSessionHandle sessionHandle,
                                                    uint64_t generation,
                                                    IncrementalInstallFinalizeAction action,
                                                    const char* finalCodePath) {
    auto session = fileSessionForHandle(sessionHandle);
    return session ? session->finalize(generation, action, finalCodePath)
                   : INCREMENTAL_SERVICE_INVALID_HANDLE;
}

int32_t Incremental_IncrementalFileSession_CleanupAndMarkComplete(
        IncrementalFileSessionHandle sessionHandle) {
    auto session = fileSessionForHandle(sessionHandle);
    return session ? session->cleanupAndMarkComplete() : INCREMENTAL_SERVICE_INVALID_HANDLE;
}

int32_t Incremental_IncrementalFileSession_Cancel(IncrementalFileSessionHandle sessionHandle) {
    auto session = fileSessionForHandle(sessionHandle);
    return session ? session->cancel() : INCREMENTAL_SERVICE_INVALID_HANDLE;
}

int32_t Incremental_IncrementalFileSession_Release(IncrementalFileSessionHandle sessionHandle) {
    auto session = fileSessionForHandle(sessionHandle);
    if (!session) {
        return INCREMENTAL_SERVICE_INVALID_HANDLE;
    }

    int result = session->cancel();
    if (result == -EALREADY) {
        result = 0;
    }
    if (result != 0) {
        return result;
    }

    auto& state = lifecycle();
    std::lock_guard lock(state.mutex);
    const auto it = state.fileSessions.find(sessionHandle);
    if (it == state.fileSessions.end() || it->second != session) {
        return INCREMENTAL_SERVICE_INVALID_HANDLE;
    }
    state.fileSessionsByStage.erase(session->stageDir());
    state.fileSessions.erase(it);
    return result;
}
