// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

import android.app.nativeactivitythread.NativeReferrerIntent;

/** Original NewIntentItem delivered to an existing Activity. */
parcelable NativeNewIntentItem {
    @nullable NativeReferrerIntent[] intents;
    boolean resume;
}
