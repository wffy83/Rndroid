// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

/** @hide Exact ComponentName String units inside ContentCaptureOptions' Parcel value. */
parcelable NativeContentCaptureComponentData {
    char[] packageName;
    char[] className;
}
