// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// PackageManager install status values returned by Android 14 NativeLibraryHelper. The caller
// owns ABI policy; this bridge retains only the mature ZipFileRO validation/extraction mechanism.
enum NativePackageLibraryStatus {
    NATIVE_PACKAGE_LIB_INSTALL_SUCCEEDED = 1,
    NATIVE_PACKAGE_LIB_INSTALL_FAILED_INVALID_APK = -2,
    NATIVE_PACKAGE_LIB_INSTALL_FAILED_INSUFFICIENT_STORAGE = -4,
    NATIVE_PACKAGE_LIB_INSTALL_FAILED_CONTAINER_ERROR = -18,
    NATIVE_PACKAGE_LIB_INSTALL_FAILED_INTERNAL_ERROR = -110,
    NATIVE_PACKAGE_LIB_INSTALL_FAILED_NO_MATCHING_ABIS = -113,
    NATIVE_PACKAGE_LIB_NO_NATIVE_LIBRARIES = -114,
};

// Returns the preferred matching ABI index, NO_NATIVE_LIBRARIES, or a PackageManager failure.
int32_t native_package_find_supported_abi(const char* apk_path, const char* const* supported_abis,
                                          size_t supported_abi_count, bool debuggable,
                                          char* error_buffer, size_t error_buffer_size);

// Applies Android 14 NativeLibraryHelper validation/copy semantics for one APK and ABI. When
// extract_native_libs is false this creates no files and instead requires every selected library
// to be stored and page aligned for direct loading from the APK.
int32_t native_package_copy_native_binaries(const char* apk_path,
                                            const char* native_library_directory, const char* abi,
                                            bool extract_native_libs, bool debuggable,
                                            char* error_buffer, size_t error_buffer_size);

// Mirrors NativeLibraryHelper.createNativeLibrarySubdir: replace a non-directory path, create a
// 0755 directory, or restore its Android SELinux label when it already exists.
int32_t native_package_prepare_native_library_directory(const char* path, char* error_buffer,
                                                        size_t error_buffer_size);

// Returns 1 when a safe RenderScript bitcode entry exists, 0 when absent, and a negative
// PackageManager failure when the APK cannot be scanned.
int32_t native_package_has_renderscript_bitcode(const char* apk_path, char* error_buffer,
                                                size_t error_buffer_size);

#ifdef __cplusplus
}
#endif
