// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <androidfw/ResourceTypes.h>
#include <utils/String8.h>
#include <ziparchive/zip_archive.h>

#include <cstdio>
#include <string>
#include <vector>

namespace {

constexpr uint64_t kMaxManifestBytes = 16U * 1024U * 1024U;

void SetError(char* buffer, size_t size, const std::string& message) {
    if (buffer != nullptr && size != 0) {
        std::snprintf(buffer, size, "%s", message.c_str());
    }
}

std::string Utf8(const char16_t* value, size_t length) {
    if (value == nullptr) {
        return {};
    }
    const android::String8 converted(value, length);
    return std::string(converted.c_str(), converted.size());
}

class ArchiveCloser {
public:
    explicit ArchiveCloser(ZipArchiveHandle archive) : archive_(archive) {}
    ~ArchiveCloser() { CloseArchive(archive_); }

private:
    ZipArchiveHandle archive_;
};

} // namespace

extern "C" int32_t native_package_installer_apk_lite_package_name(int fd, char* package_buffer,
                                                                  size_t package_buffer_size,
                                                                  char* error_buffer,
                                                                  size_t error_buffer_size) {
    if (fd < 0 || package_buffer == nullptr || package_buffer_size == 0) {
        SetError(error_buffer, error_buffer_size, "invalid APK-lite parser arguments");
        return -1;
    }

    ZipArchiveHandle archive = nullptr;
    const int32_t open_error = OpenArchiveFd(fd, "PackageInstaller staged APK", &archive, false);
    if (open_error != 0) {
        SetError(error_buffer, error_buffer_size,
                 std::string("could not open staged APK: ") + ErrorCodeString(open_error));
        return -1;
    }
    ArchiveCloser closer(archive);

    ZipEntry64 manifest_entry;
    const int32_t find_error = FindEntry(archive, "AndroidManifest.xml", &manifest_entry);
    if (find_error != 0) {
        SetError(error_buffer, error_buffer_size,
                 std::string("staged APK has no AndroidManifest.xml: ") +
                         ErrorCodeString(find_error));
        return -1;
    }
    if (manifest_entry.uncompressed_length == 0 ||
        manifest_entry.uncompressed_length > kMaxManifestBytes) {
        SetError(error_buffer, error_buffer_size, "staged APK manifest has invalid size");
        return -1;
    }
    std::vector<uint8_t> manifest(static_cast<size_t>(manifest_entry.uncompressed_length));
    const int32_t extract_error =
            ExtractToMemory(archive, &manifest_entry, manifest.data(), manifest.size());
    if (extract_error != 0) {
        SetError(error_buffer, error_buffer_size,
                 std::string("could not read staged APK manifest: ") +
                         ErrorCodeString(extract_error));
        return -1;
    }

    android::ResXMLTree tree;
    if (tree.setTo(manifest.data(), manifest.size(), false) != android::NO_ERROR) {
        SetError(error_buffer, error_buffer_size, "staged APK manifest is not valid binary XML");
        return -1;
    }
    for (;;) {
        const android::ResXMLParser::event_code_t event = tree.next();
        if (event == android::ResXMLParser::BAD_DOCUMENT ||
            event == android::ResXMLParser::END_DOCUMENT) {
            SetError(error_buffer, error_buffer_size, "staged APK manifest has no manifest root");
            return -1;
        }
        if (event != android::ResXMLParser::START_TAG) {
            continue;
        }
        size_t element_length = 0;
        const std::string element = Utf8(tree.getElementName(&element_length), element_length);
        if (element != "manifest") {
            SetError(error_buffer, error_buffer_size, "staged APK first element is not manifest");
            return -1;
        }
        const size_t count = tree.getAttributeCount();
        for (size_t index = 0; index < count; ++index) {
            size_t namespace_length = 0;
            const std::string namespace_uri =
                    Utf8(tree.getAttributeNamespace(index, &namespace_length), namespace_length);
            size_t name_length = 0;
            const std::string name = Utf8(tree.getAttributeName(index, &name_length), name_length);
            if (!namespace_uri.empty() || name != "package") {
                continue;
            }
            android::Res_value value{};
            if (tree.getAttributeValue(index, &value) < 0 ||
                value.dataType != android::Res_value::TYPE_STRING) {
                SetError(error_buffer, error_buffer_size,
                         "staged APK manifest package is not a string");
                return -1;
            }
            size_t value_length = 0;
            const std::string package_name =
                    Utf8(tree.getAttributeStringValue(index, &value_length), value_length);
            if (package_name.empty() || package_name.size() >= package_buffer_size) {
                SetError(error_buffer, error_buffer_size,
                         "staged APK manifest package is empty or too long");
                return -1;
            }
            std::snprintf(package_buffer, package_buffer_size, "%s", package_name.c_str());
            return 0;
        }
        SetError(error_buffer, error_buffer_size, "staged APK manifest has no package attribute");
        return -1;
    }
}
