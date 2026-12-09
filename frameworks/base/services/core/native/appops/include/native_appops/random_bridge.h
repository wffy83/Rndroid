// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <stdint.h>

// Thread-local process randomness matching the ranges of AppOps' ThreadLocalRandom calls.
extern "C" uint32_t native_appops_random_uniform(uint32_t upper_bound);
extern "C" float native_appops_random_float();
