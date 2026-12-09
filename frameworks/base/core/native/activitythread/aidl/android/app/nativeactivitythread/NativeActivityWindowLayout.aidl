// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

/** ActivityInfo.WindowLayout at its original Parcel boundary, not a live server object. */
parcelable NativeActivityWindowLayout {
    int width;
    float widthFraction;
    int height;
    float heightFraction;
    int gravity;
    int minWidth;
    int minHeight;
    @nullable String windowLayoutAffinity;
}
