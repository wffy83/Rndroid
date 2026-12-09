// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.nativecontent;
import android.content.nativecontent.NativeContentStringUtf16;
import android.content.nativecontent.NativeSyncAccount;
/** The scalar/Account types admitted by ContentResolver.validateSyncExtrasBundle. */
parcelable NativeSyncExtra {
    @nullable NativeContentStringUtf16 key;
    // 0=null, 1=String, 2=Integer, 3=Long, 4=Float, 5=Double, 6=Boolean, 7=Account.
    int kind;
    @nullable NativeContentStringUtf16 stringValue;
    long bits;
    @nullable NativeSyncAccount accountValue;
}
