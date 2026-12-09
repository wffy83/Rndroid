// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativenotification;

/** ConditionProviderService's original Condition parcel, retaining nullable text and UTF-16. */
parcelable NativeCondition {
    int[] idUtf16;
    int[] summaryUtf16;
    @nullable int[] line1Utf16;
    @nullable int[] line2Utf16;
    int icon;
    int state;
    int flags;
}
