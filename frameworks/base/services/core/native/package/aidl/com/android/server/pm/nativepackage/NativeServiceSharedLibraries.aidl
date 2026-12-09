// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

import com.android.server.pm.nativepackage.NativeServiceSharedLibrary;

/** @hide ApplicationInfo shared-library objects from one Package generation. */
parcelable NativeServiceSharedLibraries {
    int[] roots;
    NativeServiceSharedLibrary[] entries;
}
