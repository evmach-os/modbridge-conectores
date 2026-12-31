// Proto.h — ajudantes de JSON no mapeamento canônico do proto3 (o que o mb-shim troca: lowerCamelCase, int64 como
// string, oneof pelo nome do campo, enums pelo nome). Tipos: proto/modbridge/v1/*.proto.
#pragma once

#include "Common.h"

namespace mb::pj {

// ---- Value (common.proto) ----
inline json Str(const std::string& s) { return json{{"stringValue", s}}; }
inline json Dbl(double d) { return json{{"doubleValue", std::isfinite(d) ? d : 0.0}}; }
inline json Int(int64_t i) { return json{{"intValue", std::to_string(i)}}; }
inline json Bool(bool b) { return json{{"boolValue", b}}; }
inline json Vec(double x, double y, double z) { return json{{"x", x}, {"y", y}, {"z", z}}; }
inline json VecValue(double x, double y, double z) { return json{{"vec3Value", Vec(x, y, z)}}; }
inline json List(const json& values) { return json{{"listValue", json{{"values", values}}}}; }
inline json StrList(const std::vector<std::string>& items)
{
	json arr = json::array();
	for (auto& s : items) arr.push_back(Str(s));
	return List(arr);
}
inline json Map(const json& fields) { return json{{"mapValue", json{{"fields", fields}}}}; }

// Lê um Value como texto/número/bool (aceita os formatos do mapeamento).
inline std::optional<double> AsNumber(const json& v)
{
	if (v.contains("doubleValue")) return v["doubleValue"].get<double>();
	if (v.contains("intValue")) {
		auto& i = v["intValue"];
		return i.is_string() ? std::stod(i.get<std::string>()) : i.get<double>();
	}
	if (v.contains("boolValue")) return v["boolValue"].get<bool>() ? 1.0 : 0.0;
	return std::nullopt;
}
inline std::optional<std::string> AsString(const json& v)
{
	if (v.contains("stringValue")) return v["stringValue"].get<std::string>();
	return std::nullopt;
}
inline std::optional<bool> AsBool(const json& v)
{
	if (v.contains("boolValue")) return v["boolValue"].get<bool>();
	return std::nullopt;
}

// ---- campos ----
inline int64_t I64(const json& obj, const char* key, int64_t def = 0)
{
	if (!obj.is_object() || !obj.contains(key)) return def;
	auto& v = obj[key];
	if (v.is_number()) return v.get<int64_t>();
	if (v.is_string()) {
		try { return std::stoll(v.get<std::string>()); } catch (...) { return def; }
	}
	return def;
}
inline double F64(const json& obj, const char* key, double def = 0.0)
{
	if (!obj.is_object() || !obj.contains(key)) return def;
	auto& v = obj[key];
	if (v.is_number()) return v.get<double>();
	if (v.is_string()) {
		try { return std::stod(v.get<std::string>()); } catch (...) { return def; }
	}
	return def;
}
inline std::string S(const json& obj, const char* key, const std::string& def = {})
{
	if (!obj.is_object() || !obj.contains(key) || !obj[key].is_string()) return def;
	return obj[key].get<std::string>();
}
inline bool B(const json& obj, const char* key, bool def = false)
{
	if (!obj.is_object() || !obj.contains(key) || !obj[key].is_boolean()) return def;
	return obj[key].get<bool>();
}
inline bool Has(const json& obj, const char* key) { return obj.is_object() && obj.contains(key) && !obj[key].is_null(); }

struct V3 {
	double x = 0, y = 0, z = 0;
};
inline V3 Vec3Of(const json& obj, const char* key)
{
	V3 v;
	if (!Has(obj, key)) return v;
	auto& o = obj[key];
	v.x = F64(o, "x");
	v.y = F64(o, "y");
	v.z = F64(o, "z");
	return v;
}

// ResultCode (common.proto)
enum class Code { Ok, Error, NotFound, Unsupported, InvalidArgument, Timeout, Unavailable };
inline const char* CodeName(Code c)
{
	switch (c) {
		case Code::Ok: return "RESULT_CODE_OK";
		case Code::Error: return "RESULT_CODE_ERROR";
		case Code::NotFound: return "RESULT_CODE_NOT_FOUND";
		case Code::Unsupported: return "RESULT_CODE_UNSUPPORTED";
		case Code::InvalidArgument: return "RESULT_CODE_INVALID_ARGUMENT";
		case Code::Timeout: return "RESULT_CODE_TIMEOUT";
		default: return "RESULT_CODE_UNAVAILABLE";
	}
}

}  // namespace mb::pj
