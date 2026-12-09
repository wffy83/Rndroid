// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

import android.app.nativeactivitythread.NativeLaunchIntent;

/** Original ReferrerIntent, not a stripped resolution-only Intent projection. */
parcelable NativeReferrerIntent {
    NativeLaunchIntent intent;
    @nullable int[] referrer;
}
