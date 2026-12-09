// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.nativecontent;
import android.content.nativecontent.NativeContentStringUtf16;
/** Original Account fields, not account visibility or authenticator authority. */
parcelable NativeSyncAccount {
    NativeContentStringUtf16 name;
    NativeContentStringUtf16 accountType;
    @nullable NativeContentStringUtf16 accessId;
}
