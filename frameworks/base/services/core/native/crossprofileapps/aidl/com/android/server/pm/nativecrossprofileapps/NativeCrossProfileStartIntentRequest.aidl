// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativecrossprofileapps;

import com.android.server.pm.nativecrossprofileapps.NativeCrossProfileActivityOptions;
import com.android.server.pm.nativecrossprofileapps.NativeCrossProfileIntent;

/** @hide Typed counterpart of ICrossProfileApps.startActivityAsUserByIntent. */
parcelable NativeCrossProfileStartIntentRequest {
    @nullable IBinder callerApplicationThread;
    String callingPackage;
    @nullable String callingFeatureId;
    NativeCrossProfileIntent intent;
    int userId;
    @nullable IBinder callingActivity;
    NativeCrossProfileActivityOptions options;
}
