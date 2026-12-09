/* Copyright (C) 2006 The Android Open Source Project
 * SPDX-License-Identifier: Apache-2.0
 */
#pragma once
#include <stddef.h>
#include <stdint.h>
#include <utils/Vector.h>

namespace android {
// Borrowed original String[] projection. All bytes and callbacks remain live for the call.
struct ProcessProcStrings {
    const void* context;
    size_t size;
    const char* (*at)(const void*, size_t);
};
// false is the original nullable result when /proc cannot be opened.
bool processGetPidsForCommands(const ProcessProcStrings& commands, Vector<int32_t>& pids);
// Open failure preserves outputs; an open file clears exactly fields.size entries first.
void processReadProcLines(const char* file, const ProcessProcStrings& fields, int64_t* outputs);
// Pure original parseProcLineArray outputs; only synchronous JNI/Rust language projections.
// Holding table: context / borrowed / output storage + callbacks / return.
// Every count is nonnegative; a setter is required only if its count is nonzero.
// Callback string bytes borrow the parser scratch span only until that setter returns.
// Rust and C++ agree on pointer / three int32_t / three function-pointer layout on both ABIs.
struct ProcessProcOutputs {
    void* context;
    int32_t stringsCount;
    int32_t longsCount;
    int32_t floatsCount;
    void (*setString)(void*, int32_t, const char*);
    void (*setLong)(void*, int32_t, int64_t);
    void (*setFloat)(void*, int32_t, float);
};
bool processParseProcLine(char* buffer, int32_t startIndex, int32_t endIndex,
        const int32_t* formatData, int32_t NF, const ProcessProcOutputs& outputs);
// Borrows the already-open original fd. Returns true/false, or -ENOMEM for buffer allocation.
int processReadProcFileFd(int fd, void* context,
        bool (*parse)(void*, char*, int32_t));
} // namespace android
