// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

import android.app.nativeactivitythread.NativeActivityLifecycleItem;
import android.app.nativeactivitythread.NativeActivityCallbackItem;

/** Original nullable callback list and nullable final lifecycle request on one transaction. */
parcelable NativeActivityClientTransaction {
    @nullable IBinder activityToken;
    @nullable NativeActivityCallbackItem[] callbacks;
    @nullable NativeActivityLifecycleItem lifecycleRequest;
}
