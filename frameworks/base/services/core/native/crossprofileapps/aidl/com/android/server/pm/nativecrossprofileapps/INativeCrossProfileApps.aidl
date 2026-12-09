// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativecrossprofileapps;

import com.android.server.pm.nativecrossprofileapps.NativeCrossProfileStartActivityRequest;
import com.android.server.pm.nativecrossprofileapps.NativeCrossProfileStartIntentRequest;

/**
 * @hide Coarse owner-specific Native Framework surface for CrossProfileAppsService.
 *
 * This is not a Java ICrossProfileApps compatibility facade.  The original Android authority,
 * calling identity, profile/AppOps policy, package visibility checks and ActivityTask delegation
 * are preserved behind this one owner boundary.
 */
interface INativeCrossProfileApps {
    void startActivityAsUser(in NativeCrossProfileStartActivityRequest request);
    void startActivityAsUserByIntent(in NativeCrossProfileStartIntentRequest request);

    int[] getTargetUserProfiles(String callingPackage);
    boolean canInteractAcrossProfiles(String callingPackage);
    boolean canRequestInteractAcrossProfiles(String callingPackage);

    void setInteractAcrossProfilesAppOp(int userId, String packageName, int newMode);
    boolean canConfigureInteractAcrossProfiles(int userId, String packageName);
    boolean canUserAttemptToConfigureInteractAcrossProfiles(int userId, String packageName);
    void resetInteractAcrossProfilesAppOps(int userId, in String[] packageNames);
    void clearInteractAcrossProfilesAppOps(int userId);
}
