// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

/** Original PauseActivityItem values; no server ActivityRecord object crosses Binder. */
parcelable NativePauseActivityItem {
    boolean finished;
    boolean userLeaving;
    int configChanges;
    boolean dontReport;
    boolean autoEnteringPip;
}
