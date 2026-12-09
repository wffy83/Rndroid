// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

/** @hide Facts of the winning ParsedIntentInfo in the same Package snapshot. */
parcelable NativeServiceIntentMatch {
    int priority;
    int matchValue;
    boolean isDefault;
    int labelResourceId;
    @nullable String nonLocalizedLabel;
    int iconResourceId;
}
