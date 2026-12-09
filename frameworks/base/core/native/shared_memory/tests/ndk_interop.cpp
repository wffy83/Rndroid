/*
 * Copyright (C) 2017 The Android Open Source Project
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at http://www.apache.org/licenses/LICENSE-2.0
 * Unless required by applicable law or agreed to in writing, software distributed under the
 * License is distributed on an "AS IS" BASIS, WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND.
 */
// Original cts/tests/tests/os/jni/android_os_cts_SharedMemory.cpp nWriteByte.
// JNI's class/getFd calls are retired: Rust passes the same real SharedMemory.getFd result.
// Its native duplication/mmap/write/unmap/close steps remain, over the same ashmem FD. The
// real NDK size API verifies that backing; no JNIEnv or surrogate SharedMemory is fabricated.
#include <android/sharedmem.h>
#include <cstdint>
#include <fcntl.h>
#include <sys/mman.h>
#include <unistd.h>

// ABI-INTEROP: ASharedMemory_getSize
extern "C" bool native_cts_shared_memory_write_byte(int original, int index, int8_t value) {
    int fd = original == -1 ? -1 : fcntl(original, F_DUPFD_CLOEXEC, 0);
    if (fd == -1) return false;
    if (ASharedMemory_getSize(fd) == 0) { close(fd); return false; }
    void* address = mmap(nullptr, 1, PROT_READ | PROT_WRITE, MAP_SHARED, fd, index);
    // Original only tested nullptr, leaving MAP_FAILED dereference undefined. This fixture's
    // original case uses valid index 0; reject either failure without creating a new scenario.
    if (address == nullptr || address == MAP_FAILED) { close(fd); return false; }
    reinterpret_cast<int8_t*>(address)[0] = value;
    munmap(address, 1);
    close(fd);
    return true;
}
