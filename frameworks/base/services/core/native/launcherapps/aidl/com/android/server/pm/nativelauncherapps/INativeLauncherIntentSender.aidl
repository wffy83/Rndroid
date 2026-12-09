// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativelauncherapps;

import com.android.server.pm.nativelauncherapps.NativeActivityLaunchOptions;
import com.android.server.pm.nativelauncherapps.NativeIntent;

/** @hide D03-owned PendingIntent/IntentSender endpoint returned by LauncherApps. */
interface INativeLauncherIntentSender {
    boolean send(in @nullable NativeIntent fillInIntent,
            in @nullable NativeActivityLaunchOptions options);
}
