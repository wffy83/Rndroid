package com.android.server.pm.nativepackage;
import com.android.server.pm.nativepackage.NativeServiceComponent;
import com.android.server.pm.nativepackage.NativeApplicationResources;
import com.android.server.pm.nativepackage.NativeServiceApplicationDeclaration;
import com.android.server.pm.nativepackage.NativeServiceApplicationState;
import com.android.server.pm.nativepackage.NativeServiceIntentMatch;

/** Same-query ResolveInfo/ServiceInfo inputs consumed by Framework and Services.
 * Metadata entries retain their boxed kind; metadataPresent preserves the original
 * GET_META_DATA and empty-Bundle-to-null generation. Application flags are not service flags.
 * XML opening, parsing, subtype selection and parser close remain with the Framework caller. */
parcelable NativeServiceResolveInfo {
    NativeServiceComponent service;
    boolean directBootAware;
    boolean metadataPresent;
    int applicationFlags;
    NativeApplicationResources applicationResources;
    /** A direct ServiceInfo lookup has no enclosing intent match. */
    @nullable NativeServiceIntentMatch intentMatch;
    int serviceLabelResourceId;
    @nullable char[] serviceNonLocalizedLabel;
    NativeServiceApplicationDeclaration applicationDeclaration;
    NativeServiceApplicationState applicationState;
    /** The ServiceInfo fields copied from ParsedService, before application or match policy. */
    boolean componentEnabled;
    boolean componentExported;
    @nullable String componentSplitName;
    String[] componentAttributionTags;
    int foregroundServiceType;
    int componentIconResourceId;
    int componentLogoResourceId;
    int componentBannerResourceId;
    int componentDescriptionResourceId;
}
