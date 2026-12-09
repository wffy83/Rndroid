// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

/** @hide One sparse-array entry in ApplicationInfo.splitDependencies. */
parcelable NativeApplicationSplitDependency {
    int splitIndex;
    int parentIndex;
    int[] configurationIndices;
}
