// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

import android.app.nativeactivitythread.NativeIntent;

/** @hide Nullable sticky registration result without Java Bundle semantics. */
parcelable NativeStickyResult {
    boolean hasSticky;
    @nullable NativeIntent intent;
    byte[] ownerPayload;
}
