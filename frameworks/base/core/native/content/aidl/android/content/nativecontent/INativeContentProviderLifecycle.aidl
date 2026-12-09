// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.nativecontent;

import android.content.nativecontent.INativeContentProviderConnection;
import android.content.nativecontent.INativeExternalProviderToken;
import android.content.nativecontent.NativeAcquiredExternalProvider;
import android.content.nativecontent.NativeContentProviderAcquireResult;

/**
 * Native-only ContentProviderHelper extension on the existing activity Binder.
 *
 * The AMS Stub captures Binder calling PID/UID before clearing identity. PID/UID are deliberately
 * absent from request fields so a caller cannot claim another identity. External acquire/remove
 * enforce ACCESS_CONTENT_PROVIDERS_EXTERNALLY and link the supplied caller token to death before
 * returning. Provider ANR enforces REMOVE_TASKS and accepts only a normal connection token.
 */
interface INativeContentProviderLifecycle {
    NativeContentProviderAcquireResult acquireProvider(String callingPackage, String authority,
            int userId, int referenceKind, long readyTimeoutMillis);
    boolean adjustProviderRefs(INativeContentProviderConnection connection,
            int stableDelta, int unstableDelta);
    void removeProvider(INativeContentProviderConnection connection, boolean stable);
    void unstableProviderDied(INativeContentProviderConnection connection);

    @nullable NativeAcquiredExternalProvider acquireExternalProvider(String authority, int userId,
            String callingTag, INativeExternalProviderToken token, long readyTimeoutMillis);
    boolean removeExternalProvider(INativeExternalProviderToken token, String authority,
            int userId, long generation);

    void appNotRespondingViaProvider(INativeContentProviderConnection connection);
}
