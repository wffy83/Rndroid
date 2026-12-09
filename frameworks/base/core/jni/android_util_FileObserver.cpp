/* //device/libs/android_runtime/android_util_FileObserver.cpp
**
** Copyright 2006, The Android Open Source Project
**
** Licensed under the Apache License, Version 2.0 (the "License"); 
** you may not use this file except in compliance with the License. 
** You may obtain a copy of the License at 
**
**     http://www.apache.org/licenses/LICENSE-2.0 
**
** Unless required by applicable law or agreed to in writing, software 
** distributed under the License is distributed on an "AS IS" BASIS, 
** WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied. 
** See the License for the specific language governing permissions and 
** limitations under the License.
*/
// Modified for the Native Android port.

#if defined(NATIVE_ANDROID_RUNTIME)
#include <log/log.h>
#include <cerrno>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <unistd.h>
#if defined(__linux__)
#include <sys/inotify.h>
#endif

// These are the same four original JNI operations. FileObserver/Thread/weak-map state
// stays in its original Framework Rust owner; inotify parsing stays in this original file.
using ObserverEvent = void (*)(void*, int32_t, int32_t, const char*, size_t);
using ObserverPath = bool (*)(void*, size_t, const char**);
using ReleaseObserverPath = void (*)(void*);
// ABI-INTEROP: android_os_fileobserver_init
extern "C" int native_file_observer_init() {
#if defined(__linux__)
    return inotify_init1(IN_CLOEXEC);
#else
    return -1;
#endif
}
// ABI-INTEROP: android_os_fileobserver_observe
extern "C" void native_file_observer_observe(int fd, void* context, ObserverEvent receive) {
#if defined(__linux__)
    alignas(inotify_event) char event_buf[512];
    while (true) {
        int event_pos = 0;
        int num_bytes = read(fd, event_buf, sizeof(event_buf));
        if (num_bytes < static_cast<int>(sizeof(inotify_event))) {
            if (errno == EINTR) continue;
            ALOGE("***** ERROR! android_os_fileobserver_observe() got a short event!");
            return;
        }
        while (num_bytes >= static_cast<int>(sizeof(inotify_event))) {
            inotify_event event;
            memcpy(&event, event_buf + event_pos, sizeof(event));
            // A kernel event is complete/NUL-terminated. Bound the Native borrowed span rather
            // than exposing the original JNI parser's out-of-buffer UB for a malformed record.
            const size_t remaining = static_cast<size_t>(num_bytes);
            if (event.len > remaining - sizeof(event)) {
                ALOGE("***** ERROR! android_os_fileobserver_observe() got a short event!");
                return;
            }
            const size_t event_size = sizeof(event) + event.len;
            const char* path = event.len ? event_buf + event_pos + sizeof(event) : nullptr;
            const size_t length = path ? strnlen(path, event.len) : 0;
            if (path && length == event.len) {
                ALOGE("***** ERROR! android_os_fileobserver_observe() got a short event!");
                return;
            }
            receive(context, event.wd, event.mask, path, length);
            num_bytes -= event_size;
            event_pos += event_size;
        }
    }
#else
    (void)fd; (void)context; (void)receive;
#endif
}
// ABI-INTEROP: android_os_fileobserver_startWatching
extern "C" bool native_file_observer_start(int fd, void* context, size_t count, int mask,
        int32_t* wfds, ObserverPath get_path, ReleaseObserverPath release_path) {
#if defined(__linux__)
    if (fd >= 0) {
        for (size_t i = 0; i < count; ++i) {
            const char* path;
            if (!get_path(context, i, &path)) return false;
            wfds[i] = inotify_add_watch(fd, path, mask);
            release_path(context);
        }
    }
#else
    (void)fd; (void)context; (void)count; (void)mask; (void)wfds;
    (void)get_path; (void)release_path;
#endif
    return true;
}
// ABI-INTEROP: android_os_fileobserver_stopWatching
extern "C" void native_file_observer_stop(int fd, const int32_t* wfds, size_t count) {
#if defined(__linux__)
    for (size_t i = 0; i < count; ++i) inotify_rm_watch(fd, static_cast<uint32_t>(wfds[i]));
#else
    (void)fd; (void)wfds; (void)count;
#endif
}
#else
#include <nativehelper/JNIHelp.h>
#include <nativehelper/ScopedPrimitiveArray.h>
#include <nativehelper/ScopedUtfChars.h>
#include "jni.h"
#include "utils/Log.h"
#include "utils/misc.h"
#include "core_jni_helpers.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>
#include <fcntl.h>
#include <sys/ioctl.h>
#include <errno.h>

#if defined(__linux__)
#include <sys/inotify.h>
#endif

namespace android {

static jmethodID method_onEvent;

static jint android_os_fileobserver_init(JNIEnv* env, jobject object)
{
#if defined(__linux__)
    return (jint)inotify_init1(IN_CLOEXEC);
#else
    return -1;
#endif
}

static void android_os_fileobserver_observe(JNIEnv* env, jobject object, jint fd)
{
#if defined(__linux__)

    char event_buf[512];
    struct inotify_event* event;

    while (1)
    {
        int event_pos = 0;
        int num_bytes = read(fd, event_buf, sizeof(event_buf));

        if (num_bytes < (int)sizeof(*event))
        {
            if (errno == EINTR)
                continue;

            ALOGE("***** ERROR! android_os_fileobserver_observe() got a short event!");
            return;
        }

        while (num_bytes >= (int)sizeof(*event))
        {
            int event_size;
            event = (struct inotify_event *)(event_buf + event_pos);

            jstring path = NULL;

            if (event->len > 0)
            {
                path = env->NewStringUTF(event->name);
            }

            env->CallVoidMethod(object, method_onEvent, event->wd, event->mask, path);
            if (env->ExceptionCheck()) {
                env->ExceptionDescribe();
                env->ExceptionClear();
            }
            if (path != NULL)
            {
                env->DeleteLocalRef(path);
            }

            event_size = sizeof(*event) + event->len;
            num_bytes -= event_size;
            event_pos += event_size;
        }
    }

#endif
}

static void android_os_fileobserver_startWatching(JNIEnv* env, jobject object, jint fd,
                                                       jobjectArray pathStrings, jint mask,
                                                       jintArray wfdArray)
{
    ScopedIntArrayRW wfds(env, wfdArray);
    if (wfds.get() == nullptr) {
        jniThrowException(env, "java/lang/IllegalStateException", "Failed to get ScopedIntArrayRW");
    }

#if defined(__linux__)

    if (fd >= 0)
    {
        size_t count = wfds.size();
        for (jsize i = 0; i < count; ++i) {
            jstring pathString = (jstring) env->GetObjectArrayElement(pathStrings, i);

            ScopedUtfChars path(env, pathString);

            wfds[i] = inotify_add_watch(fd, path.c_str(), mask);
        }
    }

#endif
}

static void android_os_fileobserver_stopWatching(JNIEnv* env, jobject object,
                                                 jint fd, jintArray wfdArray)
{
#if defined(__linux__)

    ScopedIntArrayRO wfds(env, wfdArray);
    if (wfds.get() == nullptr) {
        jniThrowException(env, "java/lang/IllegalStateException", "Failed to get ScopedIntArrayRO");
    }
    size_t count = wfds.size();
    for (size_t i = 0; i < count; ++i) {
        inotify_rm_watch((int)fd, (uint32_t)wfds[i]);
    }

#endif
}

static const JNINativeMethod sMethods[] = {
     /* name, signature, funcPtr */
    { "init", "()I", (void*)android_os_fileobserver_init },
    { "observe", "(I)V", (void*)android_os_fileobserver_observe },
    { "startWatching", "(I[Ljava/lang/String;I[I)V", (void*)android_os_fileobserver_startWatching },
    { "stopWatching", "(I[I)V", (void*)android_os_fileobserver_stopWatching }

};

int register_android_os_FileObserver(JNIEnv* env)
{
    jclass clazz = FindClassOrDie(env, "android/os/FileObserver$ObserverThread");

    method_onEvent = GetMethodIDOrDie(env, clazz, "onEvent", "(IILjava/lang/String;)V");

    return RegisterMethodsOrDie(env, "android/os/FileObserver$ObserverThread", sMethods,
                                NELEM(sMethods));
}

} /* namespace android */
#endif // NATIVE_ANDROID_RUNTIME
