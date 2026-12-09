// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

/** Original DestroyActivityItem values; preExecute retains the decoded item on AT. */
parcelable NativeDestroyActivityItem {
    boolean finished;
    int configChanges;
}
