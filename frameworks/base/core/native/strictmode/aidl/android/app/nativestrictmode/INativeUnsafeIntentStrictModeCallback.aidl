// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativestrictmode;

import android.app.nativeactivitythread.NativeIntent;

/** Native value form of the original StrictMode-owned one-way application callback. */
oneway interface INativeUnsafeIntentStrictModeCallback {
    void onImplicitIntentMatchedInternalComponent(in NativeIntent intent);
}
