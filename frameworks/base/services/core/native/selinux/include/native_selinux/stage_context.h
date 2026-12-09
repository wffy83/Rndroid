/*
 * Copyright (C) 2026 The Android Open Source Project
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

#pragma once

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

struct NativeSelinuxStageContext;

// The operation return value and every status below are zero on success or a negative errno.
// `retry_status` is meaningful only when `retry_attempted` is one. `identity_status` reports an
// input or post-operation identity failure; in particular, a replaced object is -ESTALE.
struct NativeSelinuxStageContextResult {
    int32_t final_status;
    int32_t initial_restorecon_status;
    int32_t initial_restorecon_errno;
    int32_t retry_attempted;
    int32_t retry_status;
    int32_t retry_errno;
    int32_t identity_status;
};

// Owns the lazily opened real Android file-context handle used only by prepareStageDir's retry.
// libselinux remains the policy configuration/reload authority; no PackageInstaller session or
// Storage lease state is retained by this object. Destroy it only after all calls using the object
// have returned.
int32_t native_selinux_stage_context_create(struct NativeSelinuxStageContext** context);
void native_selinux_stage_context_destroy(struct NativeSelinuxStageContext* context);

// `object_fd` is borrowed for the call. It must be a real non-O_PATH descriptor for the canonical
// stage directory and must remain open until the call returns. Storage supplies the device/inode
// captured by its stage capability. The initial operation is the real non-recursive
// selinux_android_restorecon(path, 0); only its failure triggers API-34's S_IFREG lookup/setfilecon
// retry.
int32_t native_selinux_restorecon_stage_directory(struct NativeSelinuxStageContext* context,
                                                  const char* canonical_path, int32_t object_fd,
                                                  uint64_t expected_device, uint64_t expected_inode,
                                                  struct NativeSelinuxStageContextResult* result);

// Relabels the hard-linked destination with exactly one real non-recursive restorecon. There is no
// lookup/setfilecon retry. Storage remains responsible for link, chmod, failure unlink, and its
// PackageInstaller logging order.
int32_t native_selinux_restorecon_hardlinked_stage_file(
        struct NativeSelinuxStageContext* context, const char* canonical_path, int32_t object_fd,
        uint64_t expected_device, uint64_t expected_inode,
        struct NativeSelinuxStageContextResult* result);

#ifdef __cplusplus
}
#endif
