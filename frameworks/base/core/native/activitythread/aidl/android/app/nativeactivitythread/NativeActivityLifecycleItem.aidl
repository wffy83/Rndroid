// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

import android.app.nativeactivitythread.NativePauseActivityItem;
import android.app.nativeactivitythread.NativeDestroyActivityItem;
import android.app.nativeactivitythread.NativeResumeActivityItem;
import android.app.nativeactivitythread.NativeStopActivityItem;
import android.app.nativeactivitythread.NativeStartActivityItem;

/** Concrete original lifecycle items used by the attached Activity finish path. */
union NativeActivityLifecycleItem {
    NativePauseActivityItem pause;
    NativeDestroyActivityItem destroy;
    NativeResumeActivityItem resume;
    NativeStopActivityItem stop;
    NativeStartActivityItem start;
}
