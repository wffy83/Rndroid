// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;
import com.android.server.pm.nativepackage.NativeApplicationResources;

/** One ActivityInfo/ResolveInfo projection for Input's fixed keyboard-layout receiver query. */
parcelable NativeKeyboardLayoutReceiver {
    String packageName;
    String className;
    int priority;
    boolean systemApp;
    /** PackageInfoUtils.generateActivityInfo(GET_META_DATA) leaves an empty Bundle null. */
    boolean hasMetaData;
    int keyboardLayoutsResourceId;
    int labelResourceId;
    @nullable String nonLocalizedLabel;
    /** ActivityInfo.applicationInfo resource paths from the same Package query snapshot. */
    NativeApplicationResources applicationResources;
}
