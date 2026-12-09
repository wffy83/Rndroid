// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeurigrants;
import android.app.nativeurigrants.NativeUriPermission;
interface INativeUriGrantsManager {
    void takePersistableUriPermission(@nullable String uri, int modeFlags, @nullable String toPackage, int userId);
    void releasePersistableUriPermission(@nullable String uri, int modeFlags, @nullable String toPackage, int userId);
    void grantUriPermissionFromOwner(@nullable IBinder owner, int fromUid, @nullable String targetPkg,
        @nullable String uri, int mode, int sourceUserId, int targetUserId);
    NativeUriPermission[] getGrantedUriPermissions(@nullable String packageName, int userId);
    void clearGrantedUriPermissions(@nullable String packageName, int userId);
    NativeUriPermission[] getUriPermissions(@nullable String packageName, boolean incoming, boolean persistedOnly);
}
