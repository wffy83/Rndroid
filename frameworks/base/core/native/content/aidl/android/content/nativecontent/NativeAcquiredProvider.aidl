// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.nativecontent;

import android.content.nativecontent.INativeContentProvider;
import android.content.nativecontent.NativeContentProviderReference;

/** Remote arm of the Native ContentProvider acquisition result. */
parcelable NativeAcquiredProvider {
    @nullable INativeContentProvider provider;
    String[] authorities;
    NativeContentProviderReference reference;
}
