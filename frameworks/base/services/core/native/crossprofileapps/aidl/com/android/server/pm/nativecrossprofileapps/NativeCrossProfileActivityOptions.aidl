// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativecrossprofileapps;

/**
 * @hide CrossProfileApps' typed ActivityOptions handoff.
 *
 * Activity/Task ownership remains D04.  `present` distinguishes a null Bundle from an empty
 * ActivityOptions instance, which affects API-34 main-launch task flags.  Before D04 supplies
 * the real typed ActivityOptions adapter, every launch is rejected by the service rather than
 * treating this value as a successful launch.
 */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeCrossProfileActivityOptions {
    boolean present;
    int launchDisplayId;
    int launchTaskId;
    boolean avoidMoveToFront;
    boolean disallowEnterPictureInPictureWhileLaunching;
    boolean forceOpenCrossProfileAppsAnimation;
}
