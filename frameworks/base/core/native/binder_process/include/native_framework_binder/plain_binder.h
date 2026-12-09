// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
#pragma once
#include <android-base/logging.h>
#include <binder/Binder.h>
#include <binder/Parcel.h>

// Same original Framework Binder() superclass for untagged tokens and the
// BaseParceledListSlice anonymous subclass. No AIDL descriptor or header is added.
namespace native_framework {
class PlainFrameworkBinder : public android::BBinder {
public:
    bool checkSubclass(const void* subclassID) const override;
    const android::String16& getInterfaceDescriptor() const override {
        static const android::String16 empty;
        return empty;
    }
protected:
    android::status_t onTransact(uint32_t code, const android::Parcel& data,
                               android::Parcel* reply, uint32_t flags) override {
        switch (code) {
            case INTERFACE_TRANSACTION:
                if (reply == nullptr) return android::BAD_VALUE;
                return reply->writeString16(static_cast<const char16_t*>(nullptr), 0);
            case SYSPROPS_TRANSACTION:
                android::BBinder::onTransact(code, data, reply, flags);
                return android::UNKNOWN_TRANSACTION;
            case DUMP_TRANSACTION:
            case SHELL_COMMAND_TRANSACTION:
                LOG(ERROR) << "Framework Binder default dump/shell transaction is unimplemented";
                return android::INVALID_OPERATION;
            default:
                return android::UNKNOWN_TRANSACTION;
        }
    }
};
// Original javaObjectForIBinder class check, independent of attachInterface or
// any mutable holder fields. The class tag belongs to its one C++ owner.
bool isPlainFrameworkBinder(const android::IBinder* binder);
} // namespace native_framework
