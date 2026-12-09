// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

import android.app.nativeactivitythread.NativeLaunchActivityItem;
import android.app.nativeactivitythread.NativeActivityRelaunchItem;
import android.app.nativeactivitythread.NativeNewIntentItem;

/** Original callback request kinds implemented on the same ClientTransaction. */
union NativeActivityCallbackItem {
    NativeLaunchActivityItem launch;
    /** Original TopResumedActivityChangeItem.mOnTop on the same callback transaction. */
    boolean topResumed;
    NativeActivityRelaunchItem relaunch;
    NativeNewIntentItem newIntent;
}
