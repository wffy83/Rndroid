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

// Original intrusive Monitor wait/wake list operations, independent of managed objects.
#pragma once
namespace art::monitor_wait_set {
template <class Thread> void Append(Thread*& set, Thread* thread) {
    if (set == nullptr) { set = thread; return; }
    Thread* tail = set;
    while (tail->GetWaitNext() != nullptr) tail = tail->GetWaitNext();
    tail->SetWaitNext(thread);
}
template <class Thread> bool Remove(Thread*& set, Thread* thread) {
    if (set == nullptr) return false;
    if (set == thread) { set = thread->GetWaitNext(); thread->SetWaitNext(nullptr); return true; }
    Thread* previous = set;
    while (previous->GetWaitNext() != nullptr) {
        if (previous->GetWaitNext() == thread) {
            previous->SetWaitNext(thread->GetWaitNext()); thread->SetWaitNext(nullptr); return true;
        }
        previous = previous->GetWaitNext();
    }
    return false;
}
template <class Thread> void Notify(Thread*& waiting, Thread*& waking) {
    if (waiting == nullptr) return;
    Thread* thread = waiting; waiting = thread->GetWaitNext();
    thread->SetWaitNext(waking); waking = thread;
}
template <class Thread> void NotifyAll(Thread*& waiting, Thread*& waking) {
    if (waiting == nullptr) return;
    Thread* thread = waiting; waiting = nullptr;
    Append(waking, thread);
}
}
