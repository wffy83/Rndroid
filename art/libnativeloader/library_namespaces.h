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

#ifndef ART_LIBNATIVELOADER_LIBRARY_NAMESPACES_H_
#define ART_LIBNATIVELOADER_LIBRARY_NAMESPACES_H_

#if !defined(ART_TARGET_ANDROID)
#error "Not available for host or linux target"
#endif

#define LOG_TAG "nativeloader"

#include "native_loader_namespace.h"

#include <functional>
#include <list>
#include <string>
#include <vector>

#include <android-base/result.h>
#if !defined(NATIVE_ANDROID_NO_VM)
#include <jni.h>
#endif

namespace android::nativeloader {

using android::base::Result;

// LibraryNamespaces is a singleton object that manages NativeLoaderNamespace
// objects for an app process. Native package namespaces have only real library
// visibility/ABI state. The original JNI reference implementation is excluded
// from the Native product; the same mature policy body serves both builds.
class LibraryNamespaces {
 public:
  LibraryNamespaces() : initialized_(false)
#if !defined(NATIVE_ANDROID_NO_VM)
      , app_main_namespace_(nullptr)
#endif
      {}

  LibraryNamespaces(LibraryNamespaces&&) = default;
  LibraryNamespaces(const LibraryNamespaces&) = delete;
  LibraryNamespaces& operator=(const LibraryNamespaces&) = delete;

  void Initialize();
  void Reset() {
    namespaces_.clear();
    initialized_ = false;
#if !defined(NATIVE_ANDROID_NO_VM)
    app_main_namespace_ = nullptr;
#endif
  }
#if !defined(NATIVE_ANDROID_NO_VM)
  Result<NativeLoaderNamespace*> Create(JNIEnv* env, uint32_t target_sdk_version,
                                        jobject class_loader, bool is_shared, jstring dex_path,
                                        jstring java_library_path, jstring java_permitted_path,
                                        jstring uses_library_list);
  NativeLoaderNamespace* FindNamespaceByClassLoader(JNIEnv* env, jobject class_loader);
#endif
  // Real package/ABI facts only; no class path, Java object or Java parent relation.
  Result<NativeLoaderNamespace*> CreateForNativePackage(uint32_t target_sdk_version,
                                        uint32_t package_flags, const char* artifact_path,
                                        const char* library_path, const char* permitted_path,
                                        const char* uses_library_list, int partition_origin);

 private:
  Result<void> InitPublicNamespace(const char* library_path);
#if !defined(NATIVE_ANDROID_NO_VM)
  NativeLoaderNamespace* FindParentNamespaceByClassLoader(JNIEnv* env, jobject class_loader);
#endif

  Result<NativeLoaderNamespace*> CreateInternal(
      uint32_t target_sdk_version, bool is_shared, std::string location,
      std::string library_path, std::string permitted_path,
      std::vector<std::string> uses_libraries, int apk_origin,
      const std::function<NativeLoaderNamespace*()>& parent_namespace
#if !defined(NATIVE_ANDROID_NO_VM)
      , const std::function<jweak()>& weak_class_loader, bool has_java_class_loader,
      bool native_artifact
#endif
      );
  struct NamespaceEntry {
#if !defined(NATIVE_ANDROID_NO_VM)
    bool has_java_class_loader;
    jweak class_loader;
#endif
    NativeLoaderNamespace value;
  };
  bool initialized_;
#if !defined(NATIVE_ANDROID_NO_VM)
  NativeLoaderNamespace* app_main_namespace_;
#endif
  std::list<NamespaceEntry> namespaces_;
};

Result<std::string> FindApexNamespaceName(const std::string& location);

}  // namespace android::nativeloader

#endif  // ART_LIBNATIVELOADER_LIBRARY_NAMESPACES_H_
