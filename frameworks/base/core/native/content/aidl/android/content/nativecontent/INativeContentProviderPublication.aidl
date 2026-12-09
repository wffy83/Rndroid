// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.nativecontent;

import android.content.nativecontent.NativePublishedContentProvider;

/**
 * Native-only ActivityThread to AMS publication edge, attached to the existing activity Binder.
 * The list is one ordered publishContentProviders batch; it is never a per-provider RPC.
 * caller is the exact already-published Native application-thread Binder, not a second token.
 */
interface INativeContentProviderPublication {
    void publishContentProviders(IBinder caller, long processGeneration, long packageGeneration,
            in @nullable NativePublishedContentProvider[] providers);
}
