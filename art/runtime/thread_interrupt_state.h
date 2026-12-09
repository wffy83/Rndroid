/*
 * Copyright (C) 2011 The Android Open Source Project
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

// Observable interrupt/permit transitions shared by ART and the VM-free thread primitives.
#pragma once
#include <atomic>

namespace art::thread_interrupt_state {
template <class Atomic> bool IsInterrupted(const Atomic& flag) {
    return flag.load(std::memory_order_seq_cst);
}
template <class Atomic> bool Interrupted(Atomic& flag) {
    // Only the current thread clears the flag. Preserve the original load/store, not exchange.
    const bool interrupted = flag.load(std::memory_order_seq_cst);
    if (interrupted) flag.store(false, std::memory_order_seq_cst);
    return interrupted;
}
template <class Atomic> bool BeginInterrupt(Atomic& flag) {
    // Caller holds the target's wait mutex.
    if (flag.load(std::memory_order_seq_cst)) return false;
    flag.store(true, std::memory_order_seq_cst);
    return true;
}
template <class Atomic, class State> bool UnparkNeedsWake(Atomic& state, State permit, State waiting) {
    return state.exchange(permit, std::memory_order_relaxed) == waiting;
}
}
