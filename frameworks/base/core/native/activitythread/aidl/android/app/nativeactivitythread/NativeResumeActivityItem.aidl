// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

/** Original ResumeActivityItem, including its process-state overload discriminator. */
parcelable NativeResumeActivityItem {
    int processState;
    boolean updateProcessState;
    boolean isForward;
    boolean shouldSendCompatFakeFocus;
}
