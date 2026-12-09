// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

/** @hide Original CompatibilityInfo's four Parcel fields, not DEFAULT_COMPATIBILITY_INFO. */
parcelable NativeCompatibilityInfoData {
    int compatibilityFlags;
    int applicationDensity;
    float applicationScale;
    float applicationInvertedScale;
}
