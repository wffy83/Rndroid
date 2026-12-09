// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativecrossprofileapps;

import com.android.server.pm.nativecrossprofileapps.NativeCrossProfileActivityOptions;
import com.android.server.pm.nativecrossprofileapps.NativeCrossProfileComponent;

/** @hide Typed counterpart of ICrossProfileApps.startActivityAsUser. */
parcelable NativeCrossProfileStartActivityRequest {
    @nullable IBinder callerApplicationThread;
    String callingPackage;
    @nullable String callingFeatureId;
    NativeCrossProfileComponent component;
    int userId;
    boolean launchMainActivity;
    @nullable IBinder targetTask;
    NativeCrossProfileActivityOptions options;
}
