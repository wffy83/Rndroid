// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

/** @hide One resolved ServiceInfo consumed by AppOpsPolicy's constructor/change callbacks. */
parcelable NativeAppOpsActivityRecognizerService {
    int appId;
    String packageName;
    @nullable String allowListedTagsMetadata;
}
