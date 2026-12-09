// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;
import android.app.nativeactivitythread.NativeContentCaptureComponentData;

/** @hide Original ContentCaptureOptions value at the bindApplication IPC boundary. */
parcelable NativeContentCaptureOptionsData {
    boolean lite;
    int loggingLevel;
    int maxBufferSize;
    int idleFlushingFrequencyMs;
    int textChangeFlushingFrequencyMs;
    int logHistorySize;
    boolean disableFlushForViewTreeAppearing;
    boolean whitelistedComponentsPresent;
    NativeContentCaptureComponentData[] whitelistedComponents;
}
