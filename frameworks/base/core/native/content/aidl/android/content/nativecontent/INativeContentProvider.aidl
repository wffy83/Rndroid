// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.nativecontent;

import android.content.nativecontent.NativeContentAttribution;
import android.content.nativecontent.NativeContentCallResult;
import android.content.nativecontent.NativeContentNamedValue;
import android.content.nativecontent.NativeContentMutationResult;
import android.content.nativecontent.NativeContentQueryResult;
import android.content.nativecontent.NativeContentUri;
import android.os.ParcelFileDescriptor;

/** Native-only structured replacement for the Java-shaped IContentProvider wire. */
interface INativeContentProvider {
    @nullable NativeContentQueryResult query(in NativeContentAttribution attribution,
            in NativeContentUri uri, in @nullable String[] projection,
            in @nullable NativeContentNamedValue[] arguments);
    @nullable NativeContentCallResult call(in NativeContentAttribution attribution,
            String authority, String method, @nullable String argument,
            in @nullable NativeContentNamedValue[] extras);
    NativeContentMutationResult mutate(in NativeContentAttribution attribution, int kind,
            in NativeContentUri uri, in NativeContentNamedValue[] values,
            in @nullable NativeContentNamedValue[] arguments);
    @nullable ParcelFileDescriptor openFile(in NativeContentAttribution attribution,
            in NativeContentUri uri, String mode);
    @nullable String getType(in NativeContentAttribution attribution,
            in NativeContentUri uri);
}
