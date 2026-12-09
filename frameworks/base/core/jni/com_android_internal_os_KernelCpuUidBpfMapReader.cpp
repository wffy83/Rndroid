/*
 * Copyright (C) 2020 The Android Open Source Project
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

#if defined(NATIVE_ANDROID_RUNTIME)
#include <optional>
#include <sys/types.h>
#include <sys/sysinfo.h>
#include <cputimeinstate.h>
#include <cstdint>
#include <mutex>
#include <vector>
namespace {
constexpr uint64_t NSEC_PER_MSEC = 1000000;
using Receive = bool (*)(void*, int32_t, size_t, size_t, const int64_t*, size_t, bool);
// Original three JNI function statics, still one cursor per native reader kind in Frame.
// The private mutex removes the original C++ race between separately constructed instances;
// no backend state/engine or cursor is copied into BatteryStats or another artifact.
std::mutex cursorMutex[3];
uint64_t lastUpdate[3] = {};
bool emit(void* context, Receive receive, uint32_t uid, size_t size,
          std::vector<std::vector<uint64_t>>& times) {
    if (times.empty()) return receive(context, static_cast<int32_t>(uid), size, 0, nullptr, 0, true);
    size_t offset = 0;
    bool first = true;
    for (auto& values : times) {
        for (auto& value : values) value /= NSEC_PER_MSEC;
        if (!receive(context, static_cast<int32_t>(uid), size, offset,
                     reinterpret_cast<const int64_t*>(values.data()), values.size(), first)) return false;
        first = false;
        offset += values.size();
    }
    return true;
}
}
// ABI-INTEROP: getUidsUpdatedCpuFreqTimes, getUidsUpdatedConcurrentTimes
extern "C" bool native_kernel_cpu_uid_bpf_read(uint32_t kind, void* context, Receive receive) {
    if (kind > 2) return false;
    std::lock_guard<std::mutex> lock(cursorMutex[kind]);
    uint64_t next = lastUpdate[kind];
    size_t size = 0;
    if (kind == 0) {
        auto data = android::bpf::getUidsUpdatedCpuFreqTimes(&next);
        if (!data) return false;
        for (auto& [uid, times] : *data) {
            if (size == 0) for (const auto& values : times) size += values.size();
            if (!emit(context, receive, uid, size, times)) return false;
        }
    } else {
        auto data = android::bpf::getUidsUpdatedConcurrentTimes(&next);
        if (!data) return false;
        for (auto& [uid, times] : *data) {
            if (kind == 1) {
                for (auto& value : times.active) value /= NSEC_PER_MSEC;
                if (!receive(context, static_cast<int32_t>(uid), times.active.size(), 0,
                    reinterpret_cast<const int64_t*>(times.active.data()), times.active.size(), true)) return false;
            } else {
                if (size == 0) for (const auto& values : times.policy) size += values.size();
                if (!emit(context, receive, uid, size, times.policy)) return false;
            }
        }
    }
    lastUpdate[kind] = next;
    return true;
}
// ABI-INTEROP: clearUidTimes
extern "C" bool native_kernel_cpu_uid_bpf_remove(int32_t start, int32_t end) {
    // Preserve the original mixed uint32/int comparison, including its negative-input behavior.
    for (uint32_t uid = static_cast<uint32_t>(start); uid <= static_cast<uint32_t>(end); ++uid) {
        if (!android::bpf::clearUidTimes(uid)) return false;
    }
    return true;
}
// ABI-INTEROP: get_nprocs_conf, getUidConcurrentTimes
extern "C" bool native_kernel_cpu_uid_bpf_dimensions(uint32_t kind, void* context,
        bool (*receive)(void*, const int64_t*, size_t)) {
    if (kind == 1) { const int64_t count = get_nprocs_conf(); return receive(context, &count, 1); }
    auto times = android::bpf::getUidConcurrentTimes(0);
    if (!times) return false;
    std::vector<int64_t> sizes;
    for (const auto& values : times->policy) sizes.push_back(values.size());
    return receive(context, sizes.data(), sizes.size());
}
#else
#include "core_jni_helpers.h"

#include <sys/sysinfo.h>

#include <android-base/stringprintf.h>
#include <cputimeinstate.h>

namespace android {

static constexpr uint64_t NSEC_PER_MSEC = 1000000;

static struct {
    jclass clazz;
    jmethodID put;
    jmethodID get;
} gSparseArrayClassInfo;

static jfieldID gmData;

static jlongArray getUidArray(JNIEnv *env, jobject sparseAr, uint32_t uid, jsize sz) {
    jlongArray ar = (jlongArray)env->CallObjectMethod(sparseAr, gSparseArrayClassInfo.get, uid);
    if (!ar) {
        ar = env->NewLongArray(sz);
        if (ar == nullptr) return ar;
        env->CallVoidMethod(sparseAr, gSparseArrayClassInfo.put, uid, ar);
    }
    return ar;
}

static void copy2DVecToArray(JNIEnv *env, jlongArray ar, std::vector<std::vector<uint64_t>> &vec) {
    jsize start = 0;
    for (auto &subVec : vec) {
        for (uint32_t i = 0; i < subVec.size(); ++i) subVec[i] /= NSEC_PER_MSEC;
        env->SetLongArrayRegion(ar, start, subVec.size(),
                                reinterpret_cast<const jlong *>(subVec.data()));
        start += subVec.size();
    }
}

static jboolean KernelCpuUidFreqTimeBpfMapReader_removeUidRange(JNIEnv *env, jclass, jint startUid,
                                                                jint endUid) {
    for (uint32_t uid = startUid; uid <= endUid; ++uid) {
        if (!android::bpf::clearUidTimes(uid)) return false;
    }
    return true;
}

static jboolean KernelCpuUidFreqTimeBpfMapReader_readBpfData(JNIEnv *env, jobject thiz) {
    static uint64_t lastUpdate = 0;
    uint64_t newLastUpdate = lastUpdate;
    auto sparseAr = env->GetObjectField(thiz, gmData);
    if (sparseAr == nullptr) return false;
    auto data = android::bpf::getUidsUpdatedCpuFreqTimes(&newLastUpdate);
    if (!data.has_value()) return false;

    jsize s = 0;
    for (auto &[uid, times] : *data) {
        if (s == 0) {
            for (const auto &subVec : times) s += subVec.size();
        }
        jlongArray ar = getUidArray(env, sparseAr, uid, s);
        if (ar == nullptr) return false;
        copy2DVecToArray(env, ar, times);
    }
    lastUpdate = newLastUpdate;
    return true;
}

static const JNINativeMethod gFreqTimeMethods[] = {
        {"removeUidRange", "(II)Z", (void *)KernelCpuUidFreqTimeBpfMapReader_removeUidRange},
        {"readBpfData", "()Z", (void *)KernelCpuUidFreqTimeBpfMapReader_readBpfData},
};

static jboolean KernelCpuUidActiveTimeBpfMapReader_readBpfData(JNIEnv *env, jobject thiz) {
    static uint64_t lastUpdate = 0;
    uint64_t newLastUpdate = lastUpdate;
    auto sparseAr = env->GetObjectField(thiz, gmData);
    if (sparseAr == nullptr) return false;
    auto data = android::bpf::getUidsUpdatedConcurrentTimes(&newLastUpdate);
    if (!data.has_value()) return false;

    for (auto &[uid, times] : *data) {
        // TODO: revise calling code so we can divide by NSEC_PER_MSEC here instead
        for (auto &time : times.active) time /= NSEC_PER_MSEC;
        jlongArray ar = getUidArray(env, sparseAr, uid, times.active.size());
        if (ar == nullptr) return false;
        env->SetLongArrayRegion(ar, 0, times.active.size(),
                                reinterpret_cast<const jlong *>(times.active.data()));
    }
    lastUpdate = newLastUpdate;
    return true;
}

static jlongArray KernelCpuUidActiveTimeBpfMapReader_getDataDimensions(JNIEnv *env, jobject) {
    jlong nCpus = get_nprocs_conf();

    auto ar = env->NewLongArray(1);
    if (ar != nullptr) env->SetLongArrayRegion(ar, 0, 1, &nCpus);
    return ar;
}

static const JNINativeMethod gActiveTimeMethods[] = {
        {"readBpfData", "()Z", (void *)KernelCpuUidActiveTimeBpfMapReader_readBpfData},
        {"getDataDimensions", "()[J", (void *)KernelCpuUidActiveTimeBpfMapReader_getDataDimensions},
};

static jboolean KernelCpuUidClusterTimeBpfMapReader_readBpfData(JNIEnv *env, jobject thiz) {
    static uint64_t lastUpdate = 0;
    uint64_t newLastUpdate = lastUpdate;
    auto sparseAr = env->GetObjectField(thiz, gmData);
    if (sparseAr == nullptr) return false;
    auto data = android::bpf::getUidsUpdatedConcurrentTimes(&newLastUpdate);
    if (!data.has_value()) return false;

    jsize s = 0;
    for (auto &[uid, times] : *data) {
        if (s == 0) {
            for (const auto &subVec : times.policy) s += subVec.size();
        }
        jlongArray ar = getUidArray(env, sparseAr, uid, s);
        if (ar == nullptr) return false;
        copy2DVecToArray(env, ar, times.policy);
    }
    lastUpdate = newLastUpdate;
    return true;
}

static jlongArray KernelCpuUidClusterTimeBpfMapReader_getDataDimensions(JNIEnv *env, jobject) {
    auto times = android::bpf::getUidConcurrentTimes(0);
    if (!times.has_value()) return nullptr;

    std::vector<jlong> clusterCores;
    for (const auto &vec : times->policy) clusterCores.push_back(vec.size());
    auto ar = env->NewLongArray(clusterCores.size());
    if (ar != nullptr) env->SetLongArrayRegion(ar, 0, clusterCores.size(), clusterCores.data());
    return ar;
}

static const JNINativeMethod gClusterTimeMethods[] = {
        {"readBpfData", "()Z", (void *)KernelCpuUidClusterTimeBpfMapReader_readBpfData},
        {"getDataDimensions", "()[J",
         (void *)KernelCpuUidClusterTimeBpfMapReader_getDataDimensions},
};

struct readerMethods {
    const char *name;
    const JNINativeMethod *methods;
    int numMethods;
};

static const readerMethods gAllMethods[] = {
        {"KernelCpuUidFreqTimeBpfMapReader", gFreqTimeMethods, NELEM(gFreqTimeMethods)},
        {"KernelCpuUidActiveTimeBpfMapReader", gActiveTimeMethods, NELEM(gActiveTimeMethods)},
        {"KernelCpuUidClusterTimeBpfMapReader", gClusterTimeMethods, NELEM(gClusterTimeMethods)},
};

int register_com_android_internal_os_KernelCpuUidBpfMapReader(JNIEnv *env) {
    gSparseArrayClassInfo.clazz = FindClassOrDie(env, "android/util/SparseArray");
    gSparseArrayClassInfo.clazz = MakeGlobalRefOrDie(env, gSparseArrayClassInfo.clazz);
    gSparseArrayClassInfo.put =
            GetMethodIDOrDie(env, gSparseArrayClassInfo.clazz, "put", "(ILjava/lang/Object;)V");
    gSparseArrayClassInfo.get =
            GetMethodIDOrDie(env, gSparseArrayClassInfo.clazz, "get", "(I)Ljava/lang/Object;");
    constexpr auto readerName = "com/android/internal/os/KernelCpuUidBpfMapReader";
    auto c = FindClassOrDie(env, readerName);
    gmData = GetFieldIDOrDie(env, c, "mData", "Landroid/util/SparseArray;");

    int ret = 0;
    for (const auto &m : gAllMethods) {
        auto fullName = android::base::StringPrintf("%s$%s", readerName, m.name);
        ret = RegisterMethodsOrDie(env, fullName.c_str(), m.methods, m.numMethods);
        if (ret < 0) break;
    }
    return ret;
}

} // namespace android

#endif
