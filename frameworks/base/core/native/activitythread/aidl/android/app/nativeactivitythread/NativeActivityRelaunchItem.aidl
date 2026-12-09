// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

import android.app.nativeactivitythread.NativeConfigurationData;
import android.app.nativeactivitythread.NativeReferrerIntent;
import android.app.nativeactivitythread.NativeResultInfo;

/** Original ActivityRelaunchItem arguments on the existing Activity transaction. */
parcelable NativeActivityRelaunchItem {
    @nullable NativeResultInfo[] pendingResults;
    @nullable NativeReferrerIntent[] pendingNewIntents;
    int configChanges;
    NativeConfigurationData globalConfiguration;
    NativeConfigurationData overrideConfiguration;
    boolean preserveWindow;
}
