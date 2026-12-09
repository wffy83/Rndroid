// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

/** Original ProfilerInfo fields, including the real nullable owned descriptor. */
parcelable NativeProfilerInfo {
    @nullable int[] profileFile;
    @nullable ParcelFileDescriptor profileFd;
    int samplingInterval;
    boolean autoStopProfiler;
    boolean streamingOutput;
    @nullable int[] agent;
    boolean attachAgentDuringBind;
    int clockType;
}
