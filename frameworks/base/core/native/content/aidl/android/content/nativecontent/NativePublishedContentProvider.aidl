// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.nativecontent;

import android.content.nativecontent.INativeContentProvider;
import android.content.nativecontent.NativeContentProviderInfo;

/**
 * One successfully installed local provider and its original provider Binder. Nullable fields
 * preserve API-34's malformed-holder skip behavior at the AMS publication boundary.
 */
parcelable NativePublishedContentProvider {
    @nullable NativeContentProviderInfo info;
    @nullable INativeContentProvider provider;
}
