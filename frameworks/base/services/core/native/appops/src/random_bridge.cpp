// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include "native_appops/random_bridge.h"

#include <atomic>
#include <chrono>
#include <random>
#include <unistd.h>

namespace {

std::mt19937& appOpsThreadRandom() {
    static std::atomic<uint32_t> sequence{0};
    thread_local std::mt19937 engine([] {
        const uint64_t now = static_cast<uint64_t>(
                std::chrono::steady_clock::now().time_since_epoch().count());
        std::seed_seq seed{
                static_cast<uint32_t>(now),
                static_cast<uint32_t>(now >> 32),
                static_cast<uint32_t>(getpid()),
                sequence.fetch_add(1, std::memory_order_relaxed),
        };
        return std::mt19937(seed);
    }());
    return engine;
}

}  // namespace

extern "C" uint32_t native_appops_random_uniform(uint32_t upper_bound) {
    if (upper_bound == 0) {
        return 0;
    }
    return std::uniform_int_distribution<uint32_t>(0, upper_bound - 1)(appOpsThreadRandom());
}

extern "C" float native_appops_random_float() {
    // ThreadLocalRandom.nextFloat() has 24 random mantissa bits and returns [0, 1).
    return std::generate_canonical<float, 24>(appOpsThreadRandom());
}
