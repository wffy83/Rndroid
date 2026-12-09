// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitymanager;

import android.content.nativecontent.INativeContentProviderLifecycle;
import android.content.nativecontent.INativeContentProviderPublication;

/**
 * One generation-bound AMS ContentProvider endpoint receipt for Native app-process bootstrap.
 *
 * The process generation is an echo of the startSeq which AMS validated against the Binder
 * caller's kernel PID/UID and its one live pending ProcessRecord. Both endpoints remain backed by
 * the same AMS ContentProviderHelper/ProviderMap; this parcel owns no provider state.
 * @hide
 */
parcelable NativeContentProviderAppProcessHandoff {
    long processGeneration;
    INativeContentProviderLifecycle lifecycle;
    INativeContentProviderPublication publication;
}
