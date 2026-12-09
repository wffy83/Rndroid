/* Copyright (C) 2026 The Android Open Source Project
 * SPDX-License-Identifier: Apache-2.0
 */
#include "generate_rust_platform.h"

#include <algorithm>
#include <optional>
#include <string>
#include <vector>

#include "aidl_to_cpp_common.h"
#include "code_writer.h"

namespace android::aidl::rust {
namespace {
using std::optional;
using std::string;
using std::vector;

// These are the original Java Parcel operations, not Rust/NDK String or Status
// encodings. Reference types remain nullable even without an AIDL @nullable:
// the Java-generated Stub reads a nullable String/IBinder without validating it.
enum class Kind { Scalar, Binder, Parcelable, ParcelableArray };
struct Value {
  string owned;
  string input;
  string read;
  string write;
  Kind kind = Kind::Scalar;
  string codec = {};
};

string ParcelableName(const AidlTypeSpecifier& type) {
  const auto* definition = type.GetDefinedType();
  if (!definition || !definition->AsUnstructuredParcelable()) return "";
  return definition->GetCanonicalName() + (type.IsArray() ? "[]" : "");
}

optional<Value> Describe(const AidlTypeSpecifier& type, const Options& options) {
  const auto& name = type.GetName();
  const string parcelable = ParcelableName(type);
  const auto binding = options.RustPlatformParcelables().find(parcelable);
  if (!parcelable.empty() && binding != options.RustPlatformParcelables().end()) {
    if (type.IsArray() && !type.IsDynamicArray()) return std::nullopt;
    const auto& sdk = binding->second;
    return Value{"Option<" + sdk + ">", "Option<&" + sdk + ">", "", "",
                 type.IsArray() ? Kind::ParcelableArray : Kind::Parcelable, sdk};
  }
  if (type.IsArray()) {
    if (type.IsDynamicArray() && name == "int") {
      return Value{"Option<Vec<i32>>", "Option<&[i32]>", "create_int_array_classified",
                   "write_int_array"};
    }
    if (type.IsDynamicArray() && name == "String") {
      return Value{"Option<Vec<Option<Vec<u16>>>>", "Option<&[Option<Vec<u16>>]>",
                   "create_string16_array_classified", "write_string16_array"};
    }
    return std::nullopt;
  }
  if (name == "String") {
    return Value{"Option<Vec<u16>>", "Option<&[u16]>", "read_string16_original",
                 "write_string16"};
  }
  if (name == "IBinder" || (type.GetDefinedType() && type.GetDefinedType()->AsInterface())) {
    return Value{"Option<binder::SpIBinder>", "Option<&binder::SpIBinder>", "read_strong_binder",
                 "write_strong_binder", Kind::Binder};
  }
  if (type.IsNullable()) return std::nullopt;
  if (name == "int") return Value{"i32", "i32", "read_int", "write_int"};
  if (name == "long") return Value{"i64", "i64", "read_long", "write_long"};
  if (name == "boolean") return Value{"bool", "bool", "read_int", "write_int"};
  if (name == "float") return Value{"f32", "f32", "read_float", "write_float"};
  return std::nullopt;
}

bool Supported(const AidlMethod& method, const Options& options) {
  if (!method.IsUserDefined() || !method.GetAnnotations().empty()) return false;
  const auto& result = method.GetType();
  if (result.GetName() != "void" && !Describe(result, options)) return false;
  if (!result.GetAnnotations().empty()) return false;
  for (const auto& argument : method.GetArguments()) {
    if (!argument->IsIn() || argument->IsOut() || !Describe(argument->GetType(), options)) return false;
  }
  return true;
}

void Arguments(CodeWriter& out, const AidlMethod& method, bool input, const Options& options) {
  for (const auto& argument : method.GetArguments()) {
    const auto value = *Describe(argument->GetType(), options);
    out << ", r#" << argument->GetName() << ": " << (input ? value.input : value.owned);
  }
}

void Names(CodeWriter& out, const AidlMethod& method) {
  bool first = true;
  for (const auto& argument : method.GetArguments()) {
    if (!first) out << ", ";
    first = false;
    out << "r#" << argument->GetName();
  }
}

string ResultType(const AidlMethod& method, const Options& options) {
  if (method.GetType().GetName() == "void") return "()";
  return Describe(method.GetType(), options)->owned;
}

void Read(CodeWriter& out, const AidlTypeSpecifier& type, const string& variable,
          const string& parcel, const Options& options) {
  const auto value = *Describe(type, options);
  const auto& name = type.GetName();
  if (value.kind == Kind::ParcelableArray) {
    out << "let " << variable << " = " << value.codec << "::from_parcel(" << parcel << ")?;\n";
    return;
  }
  if (value.kind == Kind::Parcelable) {
    out << "let " << variable << " = if native_binder_death::proxy::read_int(" << parcel
        << ") != 0 { Some(" << value.codec << "::from_parcel(" << parcel << ")?) } else { None };\n";
    return;
  }
  out << "let " << variable << " = native_binder_death::proxy::" << value.read << "(" << parcel << ")";
  if (name == "String" || type.IsArray()) out << "?";
  if (name == "boolean") out << " != 0";
  out << ";\n";
}

void Write(CodeWriter& out, const AidlTypeSpecifier& type, const string& variable,
           const string& parcel, bool owned, const Options& options) {
  const auto value = *Describe(type, options);
  const auto& name = type.GetName();
  if (value.kind == Kind::ParcelableArray) {
    out << value.codec << "::write_optional_to_parcel(" << variable;
    if (owned) out << ".as_ref()";
    out << ", " << parcel << ", " << (owned ? "1" : "0") << ")?;\n";
    return;
  }
  if (value.kind == Kind::Parcelable) {
    out << "if let Some(value) = " << variable;
    if (owned) out << ".as_ref()";
    out << " {\nnative_binder_death::proxy::write_int(" << parcel
        << ", 1).map_err(native_binder_failure_sdk::status_to_callback_failure)?;\n"
           "value.write_to_parcel(" << parcel << ", " << (owned ? "1" : "0") << ")?;\n"
           "} else { native_binder_death::proxy::write_int(" << parcel
        << ", 0).map_err(native_binder_failure_sdk::status_to_callback_failure)?; }\n";
    return;
  }
  if (type.IsArray()) {
    out << "native_binder_death::proxy::" << value.write << "(" << parcel << ", " << variable;
    if (owned) out << ".as_deref()";
    out << ")?;\n";
    return;
  }
  if (value.kind == Kind::Binder) {
    out << "native_binder_failure_sdk::write_strong_binder(" << parcel << ", " << variable;
    if (owned) out << ".as_ref()";
    out << ")?;\n";
    return;
  }
  out << "native_binder_death::proxy::" << value.write << "(" << parcel << ", ";
  if (name == "boolean") out << "i32::from(" << variable << ")";
  else out << variable;
  if (name == "String" && owned) out << ".as_deref()";
  out << ").map_err(native_binder_failure_sdk::status_to_callback_failure)?;\n";
}

void Metadata(CodeWriter& out, const AidlInterface& interface) {
  out << "pub const DESCRIPTOR: &str = " << QuotedEscape(interface.GetDescriptor()) << ";\n";
  out << "pub mod transactions {\n";
  for (const auto& method : interface.GetMethods()) {
    out << "pub const r#" << method->GetName()
        << ": binder::binder_impl::TransactionCode = binder::binder_impl::FIRST_CALL_TRANSACTION + "
        << std::to_string(method->GetId()) << ";\n";
  }
  out << "}\n";
  out << "/// All declared transactions, including functions outside this native batch.\n";
  out << "pub fn is_transaction(code: binder::binder_impl::TransactionCode) -> bool { matches!(code, ";
  bool first = true;
  for (const auto& method : interface.GetMethods()) {
    if (!first) out << " | ";
    first = false;
    out << "transactions::r#" << method->GetName();
  }
  out << ") }\n";
  out << "pub fn methods() -> [native_binder_constructor_abi::Method; "
      << std::to_string(interface.GetMethods().size()) << "] { [\n";
  for (const auto& method : interface.GetMethods()) {
    const string trace = "AIDL::java::" + interface.GetName() + "::" + method->GetName() + "::server";
    out << "native_binder_constructor_abi::Method { code: transactions::r#" << method->GetName()
        << ", name: native_binder_constructor_abi::Bytes { data: " << QuotedEscape(method->GetName())
        << ".as_bytes().as_ptr(), length: " << std::to_string(method->GetName().size())
        << " }, trace: native_binder_constructor_abi::Bytes { data: " << QuotedEscape(trace)
        << ".as_bytes().as_ptr(), length: " << std::to_string(trace.size()) << " } },\n";
  }
  out << "] }\n";
}

void Dispatch(CodeWriter& out, const AidlInterface& interface,
              const vector<const AidlMethod*>& methods, const Options& options) {
  out << "/// Original Stub body; the enclosing Framework Binder owns entry/header/finally.\n";
  out << "pub fn on_transact(service: &dyn r#" << ClassName(interface, cpp::ClassNames::INTERFACE)
      << ", code: binder::binder_impl::TransactionCode, data: &binder::binder_impl::BorrowedParcel<'_>, "
         "reply: &mut binder::binder_impl::BorrowedParcel<'_>) -> Result<bool, native_handler_runtime::CallbackFailure> {\n"
         "match code {\n";
  for (const auto* method : methods) {
    out << "transactions::r#" << method->GetName() << " => {\n";
    for (const auto& argument : method->GetArguments()) {
      Read(out, argument->GetType(), "r#" + argument->GetName(), "data", options);
    }
    out << "native_binder_failure_sdk::enforce_no_data_avail(data)?;\n";
    if (method->GetType().GetName() != "void") out << "let result = ";
    out << "service.r#" << method->GetName() << "(";
    Names(out, *method);
    out << ")?;\n";
    if (!method->IsOneway()) {
      out << "native_binder_failure_sdk::write_no_exception_status(reply)"
             ".map_err(native_binder_failure_sdk::status_to_callback_failure)?;\n";
      if (method->GetType().GetName() != "void") {
        Write(out, method->GetType(), "result", "reply", true, options);
      }
    }
    out << "Ok(true)\n},\n";
  }
  // Missing native functions cannot be confused with a genuinely unknown code,
  // nor return a successful empty reply. Their metadata and IDs remain original.
  out << "_ if is_transaction(code) => Err(native_throwable_sdk::unsupported_operation_message(Some(&"
         "format!(\"Native function {} transaction {} has not been ported\", DESCRIPTOR, code)"
         ".encode_utf16().collect::<Vec<_>>()))),\n"
         "_ => Ok(false),\n} }\n";
}

void Proxies(CodeWriter& out, const vector<const AidlMethod*>& methods, const Options& options) {
  out << "/// Generated remote calls; true-local interface dispatch remains at the original owner.\n"
         "pub mod proxy {\n";
  for (const auto* method : methods) {
    out << "pub fn r#" << method->GetName() << "(target: &binder::SpIBinder";
    Arguments(out, *method, true, options);
    out << ") -> Result<" << ResultType(*method, options)
        << ", native_binder_failure_sdk::BinderTransactionFailure> {\n"
           "let descriptor: Vec<u16> = super::DESCRIPTOR.encode_utf16().collect();\n"
           "let reply = native_binder_failure_sdk::transact_with_descriptor(target, &descriptor, "
           "super::transactions::r#" << method->GetName() << ", "
        << (method->IsOneway() ? "binder::binder_impl::FLAG_ONEWAY, false" : "0, true")
        << ", |mut data| {\n";
    for (const auto& argument : method->GetArguments()) {
      Write(out, argument->GetType(), "r#" + argument->GetName(), "&mut data", false, options);
    }
    out << "Ok(())\n})?;\n";
    if (method->IsOneway()) {
      out << "let _ = reply;\nOk(())\n";
    } else {
      out << "let parcel = reply.parcel.as_ref().ok_or_else(|| super::local_failure("
             "native_handler_runtime::CallbackFailure::new(std::io::Error::new("
             "std::io::ErrorKind::InvalidData, \"NativeBoundary: synchronous Binder reply absent\"))))?;\n"
             "let data = parcel.borrowed_ref();\n"
             "native_binder_failure_sdk::read_exception(&data)?;\n";
      if (method->GetType().GetName() == "void") out << "Ok(())\n";
      else {
        out << "let result = (|| {\n";
        Read(out, method->GetType(), "result", "&data", options);
        out << "Ok::<_, native_handler_runtime::CallbackFailure>(result)\n})();\n"
               "result.map_err(super::local_failure)\n";
      }
    }
    out << "}\n";
  }
  out << "}\n";
}
}  // namespace

void GeneratePlatformFunctions(CodeWriter& out, const AidlInterface& interface,
                               const Options& options) {
  bool supported = !options.IsStructured() && options.Version() == 0 && options.Hash().empty() &&
      options.GetStability() == Options::Stability::UNSPECIFIED && !options.GenRpcExplicitlyRequested() &&
      !options.GenTraces() && !options.GenLog() && !options.GenTransactionNames() &&
      !interface.IsVintfStability() && interface.GetAnnotations().empty() &&
      !interface.GetParentType() && interface.GetNestedTypes().empty() &&
      interface.GetConstantDeclarations().empty();
  auto remaining = options.RustPlatformMethods();
  vector<const AidlMethod*> methods;
  for (const auto& method : interface.GetMethods()) {
    if (remaining.erase(method->GetName())) {
      supported &= Supported(*method, options);
      methods.push_back(method.get());
    }
  }
  auto unbound = options.RustPlatformParcelables();
  for (const auto* method : methods) {
    unbound.erase(ParcelableName(method->GetType()));
    for (const auto& argument : method->GetArguments()) unbound.erase(ParcelableName(argument->GetType()));
  }
  if (!supported || !remaining.empty() || methods.empty() || !unbound.empty()) {
    out << "compile_error!(\"native selected AIDL functions require an unstable flat interface, "
           "known unannotated IN functions and supported original Java Parcel types\");\n";
    return;
  }
  out << "#![allow(non_snake_case)]\n#![allow(non_upper_case_globals)]\n"
         "#![allow(unused_variables, unused_mut)]\n";
  Metadata(out, interface);
  out << "pub trait r#" << ClassName(interface, cpp::ClassNames::INTERFACE) << ": Send + Sync {\n";
  for (const auto* method : methods) {
    out << "fn r#" << method->GetName() << "(&self";
    Arguments(out, *method, false, options);
    out << ") -> Result<" << ResultType(*method, options) << ", native_handler_runtime::CallbackFailure>;\n";
  }
  out << "}\n";
  if (std::any_of(methods.begin(), methods.end(), [](const auto* method) { return !method->IsOneway(); })) {
    out << "fn local_failure(failure: native_handler_runtime::CallbackFailure) "
         "-> native_binder_failure_sdk::BinderTransactionFailure {\n"
         "native_binder_failure_sdk::BinderTransactionFailure { remote_exception: "
           "native_binder_death::is_remote_callback_failure(&failure), failure }\n}\n";
  }
  Dispatch(out, interface, methods, options);
  Proxies(out, methods, options);
}
}  // namespace android::aidl::rust
