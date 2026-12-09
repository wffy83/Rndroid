// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.nativecontent;

import android.content.nativecontent.NativeContentProviderInfo;

/**
 * API-34 ContentProviderRecord.canRunHere result. ActivityThread instantiates this provider;
 * therefore this carrier deliberately contains no provider endpoint or AMS connection.
 */
parcelable NativeLocalAcquiredProvider {
    /** Must be true; rejects accidental construction through a remote-holder path. */
    boolean local;
    /** Live caller ProcessRecord generation against which AMS evaluated canRunHere. */
    long processGeneration;
    /** Must equal info.packageGeneration. */
    long packageGeneration;
    NativeContentProviderInfo info;
}
