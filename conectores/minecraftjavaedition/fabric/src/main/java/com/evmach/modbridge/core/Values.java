package com.evmach.modbridge.core;

import java.util.List;
import java.util.Map;

import com.evmach.modbridge.protocol.v1.Value;
import com.evmach.modbridge.protocol.v1.ValueList;
import com.evmach.modbridge.protocol.v1.ValueMap;

/** Atalhos para montar e ler {@link Value} (mapas {@code extra} e {@code data}). */
public final class Values {
    private Values() {
    }

    public static Value of(String s) {
        return Value.newBuilder().setStringValue(s == null ? "" : s).build();
    }

    public static Value of(boolean b) {
        return Value.newBuilder().setBoolValue(b).build();
    }

    public static Value of(long l) {
        return Value.newBuilder().setIntValue(l).build();
    }

    public static Value of(int i) {
        return Value.newBuilder().setIntValue(i).build();
    }

    public static Value of(double d) {
        return Value.newBuilder().setDoubleValue(d).build();
    }

    public static Value of(com.evmach.modbridge.protocol.v1.Vec3 v) {
        return Value.newBuilder().setVec3Value(v).build();
    }

    public static Value ofStrings(List<String> items) {
        ValueList.Builder list = ValueList.newBuilder();
        for (String s : items) {
            list.addValues(of(s));
        }
        return Value.newBuilder().setListValue(list).build();
    }

    public static Value ofMap(Map<String, Value> fields) {
        return Value.newBuilder().setMapValue(ValueMap.newBuilder().putAllFields(fields)).build();
    }

    /** Converte um Value escalar em texto (para propriedades de bloco, por exemplo). */
    public static String asString(Value v) {
        if (v == null) {
            return "";
        }
        switch (v.getKindCase()) {
            case STRING_VALUE:
                return v.getStringValue();
            case BOOL_VALUE:
                return Boolean.toString(v.getBoolValue());
            case INT_VALUE:
                return Long.toString(v.getIntValue());
            case DOUBLE_VALUE: {
                double d = v.getDoubleValue();
                if (d == Math.rint(d) && !Double.isInfinite(d) && Math.abs(d) < 1e15) {
                    return Long.toString((long) d);
                }
                return Double.toString(d);
            }
            default:
                return "";
        }
    }

    public static boolean asBool(Value v, boolean fallback) {
        if (v == null) {
            return fallback;
        }
        switch (v.getKindCase()) {
            case BOOL_VALUE:
                return v.getBoolValue();
            case INT_VALUE:
                return v.getIntValue() != 0;
            case DOUBLE_VALUE:
                return v.getDoubleValue() != 0.0;
            case STRING_VALUE:
                return "true".equalsIgnoreCase(v.getStringValue()) || "1".equals(v.getStringValue());
            default:
                return fallback;
        }
    }
}
