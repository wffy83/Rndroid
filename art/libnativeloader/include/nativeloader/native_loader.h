/*
 * Copyright (C) 2015 The Android Open Source Project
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

#ifndef ART_LIBNATIVELOADER_INCLUDE_NATIVELOADER_NATIVE_LOADER_H_
#define ART_LIBNATIVELOADER_INCLUDE_NATIVELOADER_NATIVE_LOADER_H_

#include <stdbool.h>
#include <stdint.h>
#if !defined(NATIVE_ANDROID_NO_VM)
#include "jni.h"
#endif
#if defined(__ANDROID__)
#include <android/dlext.h>
#endif

#ifdef __cplusplus
namespace android {
extern "C" {
#endif  // __cplusplus

// README: the char** error message parameter being passed
// to the methods below need to be freed through calling NativeLoaderFreeErrorMessage.
// It's the caller's responsibility to call that method.

__attribute__((visibility("default")))
void InitializeNativeLoader();

#if !defined(NATIVE_ANDROID_NO_VM)
__attribute__((visibility("default"))) jstring CreateClassLoaderNamespace(
    JNIEnv* env, int32_t target_sdk_version, jobject class_loader, bool is_shared, jstring dex_path,
    jstring library_path, jstring permitted_path, jstring uses_library_list);

__attribute__((visibility("default"))) void* OpenNativeLibrary(
    JNIEnv* env, int32_t target_sdk_version, const char* path, jobject class_loader,
    const char* caller_location, jstring library_path, bool* needs_native_bridge, char** error_msg);

#endif

__attribute__((visibility("default"))) bool CloseNativeLibrary(void* handle,
                                                               const bool needs_native_bridge,
                                                               char** error_msg);

__attribute__((visibility("default"))) void NativeLoaderFreeErrorMessage(char* msg);

#if defined(__ANDROID__)
struct NativeLoaderNamespace;
// Real package namespace policy, owned by the original process namespace list.
// package_flags: system=1, updated-system=2.
// partition_origin: 0 platform/data, 1 vendor, 2 product (PM authority fact).
// uses_library_list must be an explicit resolved native-soname list, never ALL.
// Returned storage is borrowed until ResetNativeLoader/process exit.
__attribute__((visibility("default"))) struct NativeLoaderNamespace* CreateNativePackageNamespace(
    int32_t target_sdk_version, uint32_t package_flags, const char* artifact_path, const char* library_path,
    const char* permitted_path, const char* uses_library_list, int32_t partition_origin,
    char** error_msg);

// Fixed trusted platform ELF: use the existing system/APEX linker domain, without
// creating a package namespace. Only the SS main entry requests NOW|GLOBAL.
__attribute__((visibility("default"))) void* OpenNativeLibraryForPlatformArtifact(
    const char* path, int load_flags, char** error_msg);

#if !defined(NATIVE_ANDROID_NO_VM)
__attribute__((visibility("default"))) struct android_namespace_t* FindNamespaceByClassLoader(
    JNIEnv* env, jobject class_loader);
__attribute__((visibility("default"))) struct NativeLoaderNamespace*
FindNativeLoaderNamespaceByClassLoader(JNIEnv* env, jobject class_loader);
#endif
// Load library.  Unlinke OpenNativeLibrary above couldn't create namespace on demand, but does
// not require access to JNIEnv either.
__attribute__((visibility("default"))) void* OpenNativeLibraryInNamespace(
    struct NativeLoaderNamespace* ns, const char* path, bool* needs_native_bridge,
    char** error_msg);
// Same original namespace load for the APP host's already verified native-ISA
// file descriptor. No path is reopened and no descriptor ownership is transferred.
// The caller keeps its validation/FD lease across load and the loaded-image owner.
__attribute__((visibility("default"))) void* OpenNativeLibraryInNamespaceFromFd(
    struct NativeLoaderNamespace* ns, const char* path, int verified_fd,
    bool* needs_native_bridge, char** error_msg);
#endif

__attribute__((visibility("default")))
void ResetNativeLoader();

#ifdef __cplusplus
}  // extern "C"
}  // namespace android
#endif  // __cplusplus

#endif  // ART_LIBNATIVELOADER_INCLUDE_NATIVELOADER_NATIVE_LOADER_H_
