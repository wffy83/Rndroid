// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;
import com.android.server.pm.nativepackage.NativeApplicationResources;
import com.android.server.pm.nativepackage.NativeServiceMetaData;

/** Original ResolveInfo/ActivityInfo fields from one Package Computer query.
 * Searchables keeps its own original cache; this value is not a Package cache or
 * Search authority. Component Bundle values use the existing lossless carrier. */
parcelable NativeSearchActivity {
    String packageName;
    String className;
    int priority;
    int applicationFlags;
    @nullable NativeApplicationResources applicationResources;
    NativeServiceMetaData[] metadata;
}
