// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
// org_apache_harmony_xml_ExpatParser.cpp JNI replacement. The parser algorithm,
// allocation and XML data remain in the original shared libexpat.
#include <expat.h>
#include <new>
#include <stddef.h>
#include <stdint.h>
#include <string.h>

struct ExpatEvent {
    int kind;
    const char* first;
    const char* second;
    const char* third;
    const char* fourth;
    const char* const* attributes;
    size_t length;
};
using Callback = int (*)(void*, const ExpatEvent*);
struct NativeExpat {
    XML_Parser parser;
    void* receiver;
    Callback callback;
    bool failed;
};
static NativeExpat* context(void* p) { return static_cast<NativeExpat*>(p); }
static void emit(NativeExpat* p, ExpatEvent event) {
    if (!p->failed && !p->callback(p->receiver, &event)) p->failed = true;
}
static void start(void* p, const char* name, const char** attrs) {
    emit(context(p), {0, name, nullptr, nullptr, nullptr, attrs, 0});
}
static void end(void* p, const char* name) {
    emit(context(p), {1, name, nullptr, nullptr, nullptr, nullptr, 0});
}
static void text(void* p, const char* data, int len) {
    emit(context(p), {2, data, nullptr, nullptr, nullptr, nullptr, static_cast<size_t>(len)});
}
static void comment(void* p, const char* data) {
    emit(context(p), {3, data, nullptr, nullptr, nullptr, nullptr, strlen(data)});
}
static void startCdata(void* p) { emit(context(p), {4, nullptr, nullptr, nullptr, nullptr, nullptr, 0}); }
static void endCdata(void* p) { emit(context(p), {5, nullptr, nullptr, nullptr, nullptr, nullptr, 0}); }
static void startNamespace(void* p, const char* prefix, const char* uri) {
    emit(context(p), {6, prefix, uri, nullptr, nullptr, nullptr, 0});
}
static void endNamespace(void* p, const char* prefix) {
    emit(context(p), {7, prefix, nullptr, nullptr, nullptr, nullptr, 0});
}
static void startDtd(void* p, const char* name, const char* systemId, const char* publicId, int) {
    emit(context(p), {8, name, publicId, systemId, nullptr, nullptr, 0});
}
static void endDtd(void* p) { emit(context(p), {9, nullptr, nullptr, nullptr, nullptr, nullptr, 0}); }
static void instruction(void* p, const char* target, const char* data) {
    emit(context(p), {10, target, data, nullptr, nullptr, nullptr, 0});
}
static void notation(void* p, const char* name, const char*, const char* systemId, const char* publicId) {
    emit(context(p), {11, name, publicId, systemId, nullptr, nullptr, 0});
}
static void unparsed(void* p, const char* name, const char*, const char* systemId,
                     const char* publicId, const char* notationName) {
    emit(context(p), {12, name, publicId, systemId, notationName, nullptr, 0});
}
static int external(XML_Parser parser, const char* entityContext, const char*,
                    const char* systemId, const char* publicId) {
    NativeExpat* p = context(XML_GetUserData(parser));
    emit(p, {13, entityContext, publicId, systemId, nullptr, nullptr, 0});
    return p->failed ? XML_STATUS_ERROR : XML_STATUS_OK;
}
static void handlers(NativeExpat* p, bool namespaces) {
    XML_SetUserData(p->parser, p);
    if (namespaces) {
        XML_SetNamespaceDeclHandler(p->parser, startNamespace, endNamespace);
        XML_SetReturnNSTriplet(p->parser, 1);
    }
    XML_SetElementHandler(p->parser, start, end);
    XML_SetCharacterDataHandler(p->parser, text);
    XML_SetCommentHandler(p->parser, comment);
    XML_SetCdataSectionHandler(p->parser, startCdata, endCdata);
    XML_SetDoctypeDeclHandler(p->parser, startDtd, endDtd);
    XML_SetProcessingInstructionHandler(p->parser, instruction);
    XML_SetNotationDeclHandler(p->parser, notation);
    XML_SetUnparsedEntityDeclHandler(p->parser, unparsed);
    XML_SetExternalEntityRefHandler(p->parser, external);
}
// ABI-INTEROP: ExpatParser_initialize
extern "C" NativeExpat* native_expat_create(const char* encoding, bool namespaces,
                                             void* receiver, Callback callback) {
    auto* p = new (std::nothrow) NativeExpat{nullptr, receiver, callback, false};
    if (!p) return nullptr;
    p->parser = namespaces ? XML_ParserCreateNS(encoding, '|') : XML_ParserCreate(encoding);
    if (!p->parser) { delete p; return nullptr; }
    handlers(p, namespaces);
    return p;
}
// ABI-INTEROP: ExpatParser_createEntityParser
extern "C" NativeExpat* native_expat_create_entity(NativeExpat* parent, const char* entityContext,
                                                    void* receiver, Callback callback) {
    auto* p = new (std::nothrow) NativeExpat{nullptr, receiver, callback, false};
    if (!p) return nullptr;
    p->parser = XML_ExternalEntityParserCreate(parent->parser, entityContext, nullptr);
    if (!p->parser) { delete p; return nullptr; }
    XML_SetUserData(p->parser, p);
    return p;
}
// ABI-INTEROP: ExpatParser_release, ExpatParser_releaseParser
extern "C" void native_expat_free(NativeExpat* p) { XML_ParserFree(p->parser); delete p; }
// ABI-INTEROP: ExpatParser_appendBytes, ExpatParser_appendChars, ExpatParser_appendString
extern "C" bool native_expat_append(NativeExpat* p, const void* bytes, int count, bool final) {
    p->failed = false;
    return XML_Parse(p->parser, static_cast<const char*>(bytes), count, final) == XML_STATUS_OK;
}
// ABI-INTEROP: ExpatParser_line
extern "C" int native_expat_line(NativeExpat* p) { return XML_GetCurrentLineNumber(p->parser); }
// ABI-INTEROP: ExpatParser_column
extern "C" int native_expat_column(NativeExpat* p) { return XML_GetCurrentColumnNumber(p->parser); }
// ABI-INTEROP: jniThrowExpatException
extern "C" const char* native_expat_error(NativeExpat* p) { return XML_ErrorString(XML_GetErrorCode(p->parser)); }
