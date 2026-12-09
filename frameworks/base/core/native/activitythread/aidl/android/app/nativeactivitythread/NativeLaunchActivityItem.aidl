// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

import android.app.nativeactivitythread.NativeLaunchIntent;
import android.app.nativeactivitythread.NativeLaunchActivityInfo;
import android.app.nativeactivitythread.NativeConfigurationData;
import android.app.nativeactivitythread.NativeLaunchBundle;
import android.app.nativeactivitythread.NativeResultInfo;
import android.app.nativeactivitythread.NativeReferrerIntent;
import android.app.nativeactivitythread.NativeLaunchProfilerInfo;

/** Original LaunchActivityItem values, before preExecute and main-H record construction. */
parcelable NativeLaunchActivityItem {
    NativeLaunchIntent intent;
    int ident;
    NativeLaunchActivityInfo info;
    NativeConfigurationData currentConfiguration;
    NativeConfigurationData overrideConfiguration;
    int deviceId;
    @nullable int[] referrer;
    @nullable IBinder voiceInteractor;
    int processState;
    @nullable NativeLaunchBundle state;
    @nullable NativeLaunchBundle persistentState;
    @nullable List<NativeResultInfo> pendingResults;
    @nullable List<NativeReferrerIntent> pendingNewIntents;
    @nullable NativeLaunchBundle activityOptions;
    boolean isForward;
    @nullable NativeLaunchProfilerInfo profilerInfo;
    @nullable IBinder assistToken;
    @nullable IBinder activityClientController;
    @nullable IBinder shareableActivityToken;
    boolean launchedFromBubble;
    @nullable IBinder taskFragmentToken;
}
