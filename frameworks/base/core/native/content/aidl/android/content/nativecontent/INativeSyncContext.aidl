// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.nativecontent;
import android.content.nativecontent.NativeSyncResult;
/** Original synchronous ISyncContext endpoint, owned by one ActiveSyncContext. */
interface INativeSyncContext {
    void sendHeartbeat();
    void onFinished(in @nullable NativeSyncResult result);
}
