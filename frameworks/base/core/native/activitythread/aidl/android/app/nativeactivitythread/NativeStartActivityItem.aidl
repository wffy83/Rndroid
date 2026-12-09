// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

import android.app.nativeactivitythread.NativeLaunchBundle;

/** Original StartActivityItem options for the existing Activity token. */
parcelable NativeStartActivityItem {
    @nullable NativeLaunchBundle activityOptions;
}
