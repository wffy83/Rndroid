// Copyright (C) 2019 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
package android.os;

import android.os.IPullAtomCallback;

// Native consumed surface of the original StatsManagerService, NOT another authority.
// IDs are the original zero-based method indices. Other operations are not implemented here
// or reported as supported; add them with their real consumers, not Java type dependencies.
interface IStatsManagerService {
    // @framework_binder_dispatch com.android.server.stats.StatsManagerService
    oneway void registerPullAtomCallback(int atomTag, long coolDownMillis, long timeoutMillis,
            in int[] additiveFields, @nullable IPullAtomCallback pullerCallback) = 11;
    // @framework_binder_dispatch com.android.server.stats.StatsManagerService
    oneway void unregisterPullAtomCallback(int atomTag) = 12;
}
