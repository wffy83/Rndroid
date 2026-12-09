/* Copyright (C) 2026 The Android Open Source Project
 * SPDX-License-Identifier: Apache-2.0
 */
#pragma once
#include "aidl_language.h"
#include "code_writer.h"
#include "options.h"

namespace android::aidl::rust {
// Function-selected native wire generation from the same original declaration.
// The ordinary Rust/NDK and existing complete signal profiles are unchanged.
void GeneratePlatformFunctions(CodeWriter& out, const AidlInterface& interface,
                               const Options& options);
}  // namespace android::aidl::rust
