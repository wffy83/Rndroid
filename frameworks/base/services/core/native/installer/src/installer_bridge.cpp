// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include "native_installer/installer_bridge.h"

#include <android-base/logging.h>
#include <android-base/stringprintf.h>
#include <android/os/IInstalld.h>
#include <binder/IBinder.h>
#include <binder/IServiceManager.h>
#include <binder/Status.h>
#include <utils/RefBase.h>
#include <utils/String16.h>

#include <algorithm>
#include <cerrno>
#include <cstdio>
#include <mutex>
#include <new>
#include <optional>
#include <string>
#include <vector>

namespace {

using android::defaultServiceManager;
using android::IBinder;
using android::interface_cast;
using android::sp;
using android::String16;
using android::wp;
using android::base::StringPrintf;
using android::binder::Status;
using android::os::IInstalld;

void SetError(char* error, size_t error_size, const std::string& message) {
    if (error == nullptr || error_size == 0) return;
    std::snprintf(error, error_size, "%s", message.c_str());
}

int32_t TranslateStatus(const Status& status, char* error, size_t error_size) {
    if (status.isOk()) return 0;
    SetError(error, error_size, status.toString8().c_str());
    const int32_t transaction = status.transactionError();
    if (transaction != 0) return transaction;
    const int32_t service_specific = status.serviceSpecificErrorCode();
    return service_specific != 0 ? -service_specific : -EIO;
}

std::optional<std::string> OptionalString(const char* value) {
    return value == nullptr ? std::nullopt : std::make_optional<std::string>(value);
}

class NativeInstallerState;

class NativeInstallerDeathRecipient final : public IBinder::DeathRecipient {
public:
    NativeInstallerDeathRecipient(const wp<NativeInstallerState>& state, uint64_t generation)
          : state_(state), generation_(generation) {}

    void binderDied(const wp<IBinder>&) override;

private:
    const wp<NativeInstallerState> state_;
    const uint64_t generation_;
};

class NativeInstallerState final : public android::RefBase {
public:
    NativeInstallerState(NativeInstallerLifecycleCallback callback, void* callback_context)
          : callback_(callback), callback_context_(callback_context) {}

    int32_t Connect(char* error, size_t error_size) {
        {
            std::lock_guard<std::mutex> guard(mutex_);
            if (stopped_) {
                SetError(error, error_size, "Installer lifecycle is stopped");
                return -ESHUTDOWN;
            }
            if (installd_ != nullptr) return 0;
            if (connecting_) return 0;
            connecting_ = true;
        }

        const auto service_manager = defaultServiceManager();
        if (service_manager == nullptr) {
            return ConnectFailed(-ENODEV, "default Binder service manager is unavailable", error,
                                 error_size);
        }
        const sp<IBinder> binder = service_manager->getService(String16("installd"));
        if (binder == nullptr) {
            return ConnectFailed(-ENODEV, "installd Binder service is unavailable", error,
                                 error_size);
        }
        const sp<IInstalld> installd = interface_cast<IInstalld>(binder);
        if (installd == nullptr) {
            return ConnectFailed(-EPROTO, "installd Binder has the wrong interface", error,
                                 error_size);
        }

        uint64_t generation = 0;
        sp<NativeInstallerDeathRecipient> death_recipient;
        {
            std::lock_guard<std::mutex> guard(mutex_);
            if (stopped_) {
                connecting_ = false;
                SetError(error, error_size, "Installer lifecycle stopped while connecting");
                return -ESHUTDOWN;
            }
            generation = ++next_generation_;
            if (generation == 0) {
                connecting_ = false;
                NotifyLocked(NATIVE_INSTALLER_RETRY_REQUIRED);
                SetError(error, error_size, "installd connection generation is exhausted");
                return -EOVERFLOW;
            }
            death_recipient = new (std::nothrow)
                    NativeInstallerDeathRecipient(wp<NativeInstallerState>(this), generation);
            if (death_recipient == nullptr) {
                connecting_ = false;
                NotifyLocked(NATIVE_INSTALLER_RETRY_REQUIRED);
                SetError(error, error_size, "cannot allocate installd death recipient");
                return -ENOMEM;
            }
            binder_ = binder;
            installd_ = installd;
            death_recipient_ = death_recipient;
            active_generation_ = generation;
        }

        const android::status_t death_status = binder->linkToDeath(death_recipient);
        if (death_status != android::OK) {
            ClearFailedConnection(generation);
            return ConnectFailed(death_status < 0 ? death_status : -EIO,
                                 StringPrintf("cannot link installd death recipient: %d",
                                              death_status),
                                 error, error_size);
        }

        bool connected = false;
        {
            std::lock_guard<std::mutex> guard(mutex_);
            if (!stopped_ && active_generation_ == generation && binder_ == binder &&
                installd_ == installd) {
                connecting_ = false;
                connected = true;
                NotifyLocked(NATIVE_INSTALLER_CONNECTED);
            }
        }
        if (!connected) {
            (void)binder->unlinkToDeath(death_recipient);
            SetError(error, error_size, "installd died while its connection was being published");
            return -EPIPE;
        }

        // Installer.connect() always refreshes installd's mount table before exposing later
        // StorageStats calls. Its failure is deliberately ignored while the connection stays live.
        (void)installd->invalidateMounts();
        return 0;
    }

    void OnDied(uint64_t generation) {
        {
            std::lock_guard<std::mutex> guard(mutex_);
            if (stopped_ || active_generation_ != generation) return;
            binder_.clear();
            installd_.clear();
            death_recipient_.clear();
            active_generation_ = 0;
            connecting_ = false;
            NotifyLocked(NATIVE_INSTALLER_DISCONNECTED);
        }
        LOG(WARNING) << "installd died; reconnecting";
        // This is the direct call made by Installer's DeathRecipient. Only a failed lookup is
        // posted back to BackgroundThread with the one-second delay.
        char error[256] = {};
        (void)Connect(error, sizeof(error));
    }

    void Stop() {
        sp<IBinder> binder;
        sp<IBinder::DeathRecipient> death_recipient;
        {
            std::lock_guard<std::mutex> guard(mutex_);
            if (stopped_) return;
            stopped_ = true;
            connecting_ = false;
            binder = binder_;
            death_recipient = death_recipient_;
            binder_.clear();
            installd_.clear();
            death_recipient_.clear();
            active_generation_ = 0;
            callback_ = nullptr;
            callback_context_ = nullptr;
        }
        if (binder != nullptr && death_recipient != nullptr) {
            (void)binder->unlinkToDeath(death_recipient);
        }
    }

    sp<IInstalld> Active(char* error, size_t error_size) const {
        std::lock_guard<std::mutex> guard(mutex_);
        if (stopped_) {
            SetError(error, error_size, "Installer lifecycle is stopped");
            return nullptr;
        }
        if (installd_ == nullptr) {
            SetError(error, error_size, "installd is not connected");
            return nullptr;
        }
        return installd_;
    }

private:
    int32_t ConnectFailed(int32_t result, const std::string& message, char* error,
                          size_t error_size) {
        {
            std::lock_guard<std::mutex> guard(mutex_);
            connecting_ = false;
            if (!stopped_ && installd_ == nullptr) {
                NotifyLocked(NATIVE_INSTALLER_RETRY_REQUIRED);
            }
        }
        LOG(WARNING) << message << "; trying again";
        SetError(error, error_size, message);
        return result;
    }

    void ClearFailedConnection(uint64_t generation) {
        std::lock_guard<std::mutex> guard(mutex_);
        if (active_generation_ != generation) return;
        binder_.clear();
        installd_.clear();
        death_recipient_.clear();
        active_generation_ = 0;
    }

    void NotifyLocked(int32_t event) {
        if (callback_ != nullptr) callback_(callback_context_, event);
    }

    mutable std::mutex mutex_;
    bool stopped_ = false;
    bool connecting_ = false;
    uint64_t next_generation_ = 0;
    uint64_t active_generation_ = 0;
    sp<IBinder> binder_;
    sp<IInstalld> installd_;
    sp<IBinder::DeathRecipient> death_recipient_;
    NativeInstallerLifecycleCallback callback_;
    void* callback_context_;
};

void NativeInstallerDeathRecipient::binderDied(const wp<IBinder>&) {
    const sp<NativeInstallerState> state = state_.promote();
    if (state != nullptr) state->OnDied(generation_);
}

} // namespace

struct NativeInstallerBridge {
    sp<NativeInstallerState> state;
};

extern "C" int32_t native_installer_create(NativeInstallerLifecycleCallback callback,
                                           void* callback_context, NativeInstallerBridge** bridge,
                                           char* error, size_t error_size) {
    if (callback == nullptr || callback_context == nullptr || bridge == nullptr) {
        SetError(error, error_size, "invalid Native Installer construction arguments");
        return -EINVAL;
    }
    *bridge = nullptr;
    NativeInstallerBridge* created = new (std::nothrow) NativeInstallerBridge;
    if (created == nullptr) {
        SetError(error, error_size, "cannot allocate Native Installer bridge");
        return -ENOMEM;
    }
    created->state = new (std::nothrow) NativeInstallerState(callback, callback_context);
    if (created->state == nullptr) {
        delete created;
        SetError(error, error_size, "cannot allocate Native Installer state");
        return -ENOMEM;
    }
    *bridge = created;
    return 0;
}

extern "C" void native_installer_destroy(NativeInstallerBridge* bridge) {
    if (bridge == nullptr) return;
    bridge->state->Stop();
    delete bridge;
}

extern "C" int32_t native_installer_connect(NativeInstallerBridge* bridge, char* error,
                                            size_t error_size) {
    if (bridge == nullptr) {
        SetError(error, error_size, "Native Installer bridge is null");
        return -EINVAL;
    }
    return bridge->state->Connect(error, error_size);
}

extern "C" void native_installer_stop(NativeInstallerBridge* bridge) {
    if (bridge != nullptr) bridge->state->Stop();
}

extern "C" int32_t native_installer_invalidate_mounts(NativeInstallerBridge* bridge, char* error,
                                                      size_t error_size) {
    if (bridge == nullptr) {
        SetError(error, error_size, "Native Installer bridge is null");
        return -EINVAL;
    }
    const sp<IInstalld> installd = bridge->state->Active(error, error_size);
    return installd == nullptr ? -ENODEV
                               : TranslateStatus(installd->invalidateMounts(), error, error_size);
}

extern "C" int32_t native_installer_is_quota_supported(NativeInstallerBridge* bridge,
                                                       const char* volume_uuid, bool* supported,
                                                       char* error, size_t error_size) {
    if (bridge == nullptr || supported == nullptr) {
        SetError(error, error_size, "invalid isQuotaSupported arguments");
        return -EINVAL;
    }
    const sp<IInstalld> installd = bridge->state->Active(error, error_size);
    if (installd == nullptr) return -ENODEV;
    return TranslateStatus(installd->isQuotaSupported(OptionalString(volume_uuid), supported),
                           error, error_size);
}

extern "C" int32_t native_installer_get_user_size(NativeInstallerBridge* bridge,
                                                  const char* volume_uuid, int32_t user_id,
                                                  int32_t flags, const int32_t* app_ids,
                                                  size_t app_id_count, int64_t* sizes,
                                                  size_t size_count, char* error,
                                                  size_t error_size) {
    if (bridge == nullptr || (app_id_count != 0 && app_ids == nullptr) || sizes == nullptr ||
        size_count != 6) {
        SetError(error, error_size, "invalid getUserSize arguments");
        return -EINVAL;
    }
    const sp<IInstalld> installd = bridge->state->Active(error, error_size);
    if (installd == nullptr) return -ENODEV;
    std::vector<int32_t> ids;
    if (app_id_count != 0) ids.assign(app_ids, app_ids + app_id_count);
    std::vector<int64_t> result;
    const Status status =
            installd->getUserSize(OptionalString(volume_uuid), user_id, flags, ids, &result);
    const int32_t translated = TranslateStatus(status, error, error_size);
    if (translated != 0) return translated;
    if (result.size() != size_count) {
        SetError(error, error_size,
                 StringPrintf("installd getUserSize returned %zu values instead of %zu",
                              result.size(), size_count));
        return -EPROTO;
    }
    std::copy(result.begin(), result.end(), sizes);
    return 0;
}

extern "C" int32_t native_installer_set_app_quota(NativeInstallerBridge* bridge,
                                                  const char* volume_uuid, int32_t user_id,
                                                  int32_t app_id, int64_t cache_quota,
                                                  char* error, size_t error_size) {
    if (bridge == nullptr) {
        SetError(error, error_size, "Native Installer bridge is null");
        return -EINVAL;
    }
    const sp<IInstalld> installd = bridge->state->Active(error, error_size);
    return installd == nullptr
            ? -ENODEV
            : TranslateStatus(installd->setAppQuota(OptionalString(volume_uuid), user_id,
                                                     app_id, cache_quota), error, error_size);
}

extern "C" int32_t native_installer_free_cache(NativeInstallerBridge* bridge,
                                                const char* volume_uuid,
                                                int64_t target_free_bytes, int32_t flags,
                                                char* error, size_t error_size) {
    if (bridge == nullptr) {
        SetError(error, error_size, "Native Installer bridge is null");
        return -EINVAL;
    }
    const sp<IInstalld> installd = bridge->state->Active(error, error_size);
    return installd == nullptr
            ? -ENODEV
            : TranslateStatus(
                      installd->freeCache(OptionalString(volume_uuid), target_free_bytes, flags),
                      error, error_size);
}
