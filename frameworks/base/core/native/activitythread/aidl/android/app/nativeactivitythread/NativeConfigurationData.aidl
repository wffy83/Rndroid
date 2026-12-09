// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

/** @hide Complete Configuration value at the original ApplicationThread transaction boundary. */
parcelable NativeConfigurationData {
    float fontScale;
    int mcc;
    int mnc;
    String localeTags;
    boolean userSetLocale;
    int touchscreen;
    int keyboard;
    int keyboardHidden;
    int hardKeyboardHidden;
    int navigation;
    int navigationHidden;
    int orientation;
    int screenLayout;
    int colorMode;
    int uiMode;
    int screenWidthDp;
    int screenHeightDp;
    int smallestScreenWidthDp;
    int densityDpi;
    int compatScreenWidthDp;
    int compatScreenHeightDp;
    int compatSmallestScreenWidthDp;
    int assetsSeq;
    int seq;
    int fontWeightAdjustment;
    int grammaticalGender;
    int boundsLeft;
    int boundsTop;
    int boundsRight;
    int boundsBottom;
    int maxBoundsLeft;
    int maxBoundsTop;
    int maxBoundsRight;
    int maxBoundsBottom;
    boolean appBoundsPresent;
    int appBoundsLeft;
    int appBoundsTop;
    int appBoundsRight;
    int appBoundsBottom;
    int windowingMode;
    int activityType;
    int alwaysOnTop;
    int rotation;
    int displayWindowingMode;
    int displayRotation;
}
