// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
#pragma once

#include <memtrack/memtrack.h>

namespace android {

struct MemtrackAccess {
    decltype(&memtrack_proc_new) create;
    decltype(&memtrack_proc_destroy) destroy;
    decltype(&memtrack_proc_get) get;
    decltype(&memtrack_proc_graphics_pss) graphicsPss;
    decltype(&memtrack_proc_gl_pss) glPss;
    decltype(&memtrack_proc_other_pss) otherPss;
};

// The original libmemtrack process state is needed only for a memory query.
const MemtrackAccess& memtrackAccess();

} // namespace android
