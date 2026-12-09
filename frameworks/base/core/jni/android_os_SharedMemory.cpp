/*
 * Copyright (C) 2017 The Android Open Source Project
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

#define LOG_TAG "SharedMemory"

#if !defined(NATIVE_ANDROID_RUNTIME)
#include "core_jni_helpers.h"
#endif

#include <cutils/ashmem.h>
#if !defined(NATIVE_ANDROID_RUNTIME)
#include <utils/Log.h>
#endif

#if !defined(NATIVE_ANDROID_RUNTIME)
#include <nativehelper/jni_macros.h>
#include <nativehelper/JNIPlatformHelp.h>
#include <nativehelper/ScopedLocalRef.h>
#endif

#include <algorithm>
#include <errno.h>
#include <limits>
#include <unistd.h>

namespace {
// The original ashmem operations have one body; only the language carrier differs.
int createRegion(const char* name, int size, int* error) {
    int fd = ashmem_create_region(name, size);
    *error = fd < 0 ? errno : 0;
    return fd;
}
int regionSize(int fd) {
    if (!ashmem_valid(fd)) return -1;
    size_t size = ashmem_get_size_region(fd);
    return static_cast<int>(std::min(size, static_cast<size_t>(std::numeric_limits<int>::max())));
}
int setRegionProtection(int fd, int prot) {
    int error = 0;
    if (ashmem_set_prot_region(fd, prot)) error = errno;
    return error;
}
} // namespace

#if defined(NATIVE_ANDROID_RUNTIME)
// ABI-INTEROP: SharedMemory_nCreate
extern "C" int native_shared_memory_create_region(const char* name, int size, int* error) {
    return createRegion(name, size, error);
}
// ABI-INTEROP: SharedMemory_nGetSize
extern "C" int native_shared_memory_region_size(int fd) { return regionSize(fd); }
// ABI-INTEROP: SharedMemory_nSetProt
extern "C" int native_shared_memory_set_protection(int fd, int prot) {
    return setRegionProtection(fd, prot);
}
#else
namespace {

jclass errnoExceptionClass;
jmethodID errnoExceptionCtor;  // MethodID for ErrnoException.<init>(String,I)

jobject SharedMemory_nCreate(JNIEnv* env, jobject, jstring jname, jint size) {

    // Name is optional so we can't use ScopedUtfChars for this as it throws NPE on null
    const char* name = jname ? env->GetStringUTFChars(jname, nullptr) : nullptr;

    // Capture the error before ReleaseStringUTFChars, as in the original JNI.
    int err;
    int fd = createRegion(name, size, &err);

    if (name) {
        env->ReleaseStringUTFChars(jname, name);
    }

    if (fd < 0) {
        jniThrowErrnoException(env, "SharedMemory_create", err);
        return nullptr;
    }

    jobject jifd = jniCreateFileDescriptor(env, fd);
    if (jifd == nullptr) {
        close(fd);
    }
    return jifd;
}

jint SharedMemory_nGetSize(JNIEnv* env, jobject, jobject fileDescriptor) {
    int fd = jniGetFDFromFileDescriptor(env, fileDescriptor);
    return regionSize(fd);
}

jint SharedMemory_nSetProt(JNIEnv* env, jobject, jobject fileDescriptor, jint prot) {
    int fd = jniGetFDFromFileDescriptor(env, fileDescriptor);
    return setRegionProtection(fd, prot);
}

const JNINativeMethod methods[] = {
  NATIVE_METHOD(SharedMemory, nCreate, "(Ljava/lang/String;I)Ljava/io/FileDescriptor;"),
  NATIVE_METHOD(SharedMemory, nGetSize, "(Ljava/io/FileDescriptor;)I"),
  NATIVE_METHOD(SharedMemory, nSetProt, "(Ljava/io/FileDescriptor;I)I")
};

} // anonymous namespace

namespace android {

int register_android_os_SharedMemory(JNIEnv* env) {
    errnoExceptionClass =
        MakeGlobalRefOrDie(env, FindClassOrDie(env, "android/system/ErrnoException"));
    errnoExceptionCtor =
        GetMethodIDOrDie(env, errnoExceptionClass, "<init>", "(Ljava/lang/String;I)V");
    return RegisterMethodsOrDie(env, "android/os/SharedMemory", methods, NELEM(methods));
}

} // namespace android

#endif // NATIVE_ANDROID_RUNTIME
