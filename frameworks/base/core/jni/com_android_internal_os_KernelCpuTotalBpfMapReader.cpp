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
#include <cstddef>
#include <cstdint>
#include <optional>
#include <vector>
#include <cputimeinstate.h>

// The sole registered operation, readInternal, keeps the original libtimeinstate
// read and cluster/frequency order. JNI registration, NewLongArray and
// SetLongArrayRegion retire in the Native product; Rust owns the result array.
// Holding table:
// - times / owned snapshot / original libtimeinstate result / this call returns.
// - result / owned flattened milliseconds / synchronous receive / this call returns.
// - context + receive / synchronous borrow / caller's result and allocation error / return.
// The callback copies before either vector dies and is never retained. No new
// lock, thread, Binder identity change, tracking state, FD or cache is introduced.
// libtimeinstate continues to own its existing BPF maps and synchronization.
// ABI-INTEROP: getTotalCpuFreqTimes
extern "C" bool native_kernel_cpu_total_bpf_read(void* context,
        bool (*receive)(void*, const int64_t*, size_t)) {
    const auto times = android::bpf::getTotalCpuFreqTimes();
    if (!times) return false;
    std::vector<int64_t> result;
    for (const auto& cluster : *times) {
        // Divide as uint64_t first, as in JNI. Even UINT64_MAX / 1000000 fits int64_t.
        for (const auto ns : cluster) result.push_back(static_cast<int64_t>(ns / 1000000));
    }
    return receive(context, result.data(), result.size());
}
#else
#include "core_jni_helpers.h"

#include <cputimeinstate.h>

namespace android {

static jlongArray KernelCpuTotalBpfMapReader_readInternal(JNIEnv *env, jobject) {
    auto freqTimes = android::bpf::getTotalCpuFreqTimes();
    if (!freqTimes) return nullptr;

    std::vector<uint64_t> allTimes;
    for (const auto &vec : *freqTimes) {
        for (const auto &timeNs : vec) {
            allTimes.push_back(timeNs / 1000000);
        }
    }

    auto ar = env->NewLongArray(allTimes.size());
    if (ar != nullptr) {
        env->SetLongArrayRegion(ar, 0, allTimes.size(),
                                reinterpret_cast<const jlong *>(allTimes.data()));
    }
    return ar;
}

static const JNINativeMethod methods[] = {
        {"readInternal", "()[J", (void *)KernelCpuTotalBpfMapReader_readInternal},
};

int register_com_android_internal_os_KernelCpuTotalBpfMapReader(JNIEnv *env) {
    return RegisterMethodsOrDie(env, "com/android/internal/os/KernelCpuTotalBpfMapReader", methods,
                                NELEM(methods));
}

} // namespace android

#endif
