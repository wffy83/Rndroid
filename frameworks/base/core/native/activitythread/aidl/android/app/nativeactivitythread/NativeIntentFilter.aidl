// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

import android.app.nativeactivitythread.NativeDataAuthority;
import android.app.nativeactivitythread.NativeDataPattern;

/** @hide Structural API-34 IntentFilter fields used by registered receivers. */
parcelable NativeIntentFilter {
    int priority;
    String[] actions;
    String[] categories;
    String[] mimeTypes;
    String[] schemes;
    NativeDataAuthority[] authorities;
    NativeDataPattern[] paths;
    NativeDataPattern[] schemeSpecificParts;
}
