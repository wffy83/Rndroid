// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#define LOG_TAG "NativeDropBoxManagerService"

#include <android-base/unique_fd.h>
#include <binder/IServiceManager.h>
#include <binder/Parcel.h>
#include <binder/ParcelFileDescriptor.h>
#include <binder/Status.h>
#include <com/android/internal/os/BnDropBoxManagerService.h>
#include <errno.h>
#include <fcntl.h>
#include <log/log.h>
#include <native_dropbox/dropbox_ffi.h>
#include <native_dropbox/native_dropbox_entry.h>
#include <statslog.h>
#include <unistd.h>
#include <utils/String16.h>
#include <utils/String8.h>

#include <optional>
#include <string>
#include <vector>

namespace {

using ::android::OK;
using ::android::Parcel;
using ::android::String16;
using ::android::String8;
using ::android::binder::Status;
using ::android::os::ParcelFileDescriptor;
using ::com::android::internal::os::BnDropBoxManagerService;
using ::com::android::server::dropbox::NativeDropBoxEntry;

std::string utf8(const String16& value) {
    const String8 converted(value);
    return std::string(converted.c_str(), converted.size());
}

Status statusFromResult(int32_t result, const char* operation) {
    if (result == 0) return Status::ok();
    if (result == -EINVAL) {
        return Status::fromExceptionCode(Status::EX_ILLEGAL_ARGUMENT, operation);
    }
    if (result == -EACCES) {
        return Status::fromExceptionCode(Status::EX_SECURITY, operation);
    }
    return Status::fromServiceSpecificError(-result, operation);
}

class ScopedRustBytes final {
public:
    explicit ScopedRustBytes(NativeDropBoxByteSlice bytes) : mBytes(bytes) {}
    ~ScopedRustBytes() { native_dropbox_free_bytes(mBytes.data, mBytes.len); }
    ScopedRustBytes(const ScopedRustBytes&) = delete;
    ScopedRustBytes& operator=(const ScopedRustBytes&) = delete;
    const NativeDropBoxByteSlice& get() const { return mBytes; }

private:
    NativeDropBoxByteSlice mBytes;
};

android::status_t populateEntry(const NativeDropBoxEntryResult& source,
                                NativeDropBoxEntry* destination) {
    const String16 tag(reinterpret_cast<const char*>(source.tag.data), source.tag.len);
    if (source.fd < 0) {
        *destination = NativeDropBoxEntry(tag, source.timestamp_millis, source.flags);
    } else {
        *destination = NativeDropBoxEntry(tag, source.timestamp_millis, source.flags,
                                          android::base::unique_fd(source.fd));
    }
    return OK;
}

class NativeDropBoxBinder final : public BnDropBoxManagerService {
public:
    explicit NativeDropBoxBinder(const void* service) : mService(service) {}
    ~NativeDropBoxBinder() override { native_dropbox_release_service(mService); }

    Status addData(const String16& tag, const std::vector<uint8_t>& data, int32_t flags) override {
        const std::string nativeTag = utf8(tag);
        return statusFromResult(native_dropbox_add_data(mService,
                                                        reinterpret_cast<const uint8_t*>(
                                                                nativeTag.data()),
                                                        nativeTag.size(), data.data(), data.size(),
                                                        flags),
                                "DropBoxManagerService.addData");
    }

    Status addFile(const String16& tag, const ParcelFileDescriptor& fd, int32_t flags) override {
        const std::string nativeTag = utf8(tag);
        return statusFromResult(native_dropbox_add_file(mService,
                                                        reinterpret_cast<const uint8_t*>(
                                                                nativeTag.data()),
                                                        nativeTag.size(), fd.get(), flags),
                                "DropBoxManagerService.addFile");
    }

    Status isTagEnabled(const String16& tag, bool* result) override {
        const std::string nativeTag = utf8(tag);
        return statusFromResult(native_dropbox_is_tag_enabled(mService,
                                                              reinterpret_cast<const uint8_t*>(
                                                                      nativeTag.data()),
                                                              nativeTag.size(), result),
                                "DropBoxManagerService.isTagEnabled");
    }

    Status getNextEntry(const std::optional<String16>& tag, int64_t millis,
                        const String16& packageName,
                        std::optional<NativeDropBoxEntry>* result) override {
        return getNext(tag, millis, packageName, std::nullopt, result);
    }

    Status getNextEntryWithAttribution(const std::optional<String16>& tag, int64_t millis,
                                       const String16& packageName,
                                       const std::optional<String16>& attributionTag,
                                       std::optional<NativeDropBoxEntry>* result) override {
        return getNext(tag, millis, packageName, attributionTag, result);
    }

    android::status_t dump(int fd, const android::Vector<String16>& args) override {
        std::string encoded;
        for (const String16& arg : args) {
            const std::string value = utf8(arg);
            encoded.append(value);
            encoded.push_back('\0');
        }
        int32_t status = 0;
        const NativeDropBoxByteSlice bytes =
                native_dropbox_dump(mService, reinterpret_cast<const uint8_t*>(encoded.data()),
                                    encoded.size(), &status);
        ScopedRustBytes scoped(bytes);
        size_t offset = 0;
        while (offset < bytes.len) {
            const ssize_t written =
                    TEMP_FAILURE_RETRY(write(fd, bytes.data + offset, bytes.len - offset));
            if (written < 0) return -errno;
            offset += static_cast<size_t>(written);
        }
        (void)status; // DumpUtils-style denials are printed and do not fail the Binder transaction.
        return OK;
    }

private:
    Status getNext(const std::optional<String16>& tag, int64_t millis, const String16& packageName,
                   const std::optional<String16>& attributionTag,
                   std::optional<NativeDropBoxEntry>* result) {
        const std::string nativeTag = tag.has_value() ? utf8(*tag) : std::string();
        const std::string nativePackage = utf8(packageName);
        const std::string nativeAttribution =
                attributionTag.has_value() ? utf8(*attributionTag) : std::string();
        NativeDropBoxEntryResult entry =
                native_dropbox_get_next_entry(mService,
                                              reinterpret_cast<const uint8_t*>(nativeTag.data()),
                                              nativeTag.size(), tag.has_value(), millis,
                                              reinterpret_cast<const uint8_t*>(
                                                      nativePackage.data()),
                                              nativePackage.size(),
                                              reinterpret_cast<const uint8_t*>(
                                                      nativeAttribution.data()),
                                              nativeAttribution.size(), attributionTag.has_value());
        ScopedRustBytes tagBytes(entry.tag);
        if (entry.status == 1) {
            result->reset();
            return Status::ok();
        }
        if (entry.status != 0) {
            return statusFromResult(entry.status, "DropBoxManagerService.getNextEntry");
        }
        result->emplace();
        const android::status_t parcelStatus = populateEntry(entry, &result->value());
        if (parcelStatus != OK) {
            result->reset();
            // A file can disappear between the synchronized index lookup and open. Java logs WTF
            // and continues; return an I/O exception only after the owner found no readable entry.
            return Status::fromServiceSpecificError(-parcelStatus,
                                                    "DropBoxManagerService entry unavailable");
        }
        return Status::ok();
    }

    const void* const mService;
};

} // namespace

extern "C" int32_t native_dropbox_publish_service(const void* service) {
    android::sp<NativeDropBoxBinder> binder = new NativeDropBoxBinder(service);
    return android::defaultServiceManager()
            ->addService(String16("dropbox"), binder, false,
                         android::IServiceManager::DUMP_FLAG_PRIORITY_DEFAULT);
}

extern "C" void native_dropbox_write_dropped_atom(int32_t reason, const uint8_t* tag, size_t tagLen,
                                                  int64_t entryAgeMillis) {
    const std::string tagString(reinterpret_cast<const char*>(tag), tagLen);
    (void)::android::util::stats_write(::android::util::DROPBOX_ENTRY_DROPPED, reason,
                                       tagString.c_str(), entryAgeMillis);
}
