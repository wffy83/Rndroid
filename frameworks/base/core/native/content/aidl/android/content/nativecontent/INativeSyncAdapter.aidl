// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.nativecontent;
import android.content.nativecontent.INativeSyncContext;
import android.content.nativecontent.INativeSyncAdapterUnsyncableAccountCallback;
import android.content.nativecontent.NativeSyncAccount;
import android.content.nativecontent.NativeSyncExtra;
import android.content.nativecontent.NativeContentStringUtf16;
/** Original ISyncAdapter owner-specific one-way protocol, with Native value carriers. */
oneway interface INativeSyncAdapter {
    void onUnsyncableAccount(INativeSyncAdapterUnsyncableAccountCallback callback);
    void startSync(INativeSyncContext context, in NativeContentStringUtf16 authority,
            in NativeSyncAccount account, in NativeSyncExtra[] extras);
    void cancelSync(INativeSyncContext context);
}
