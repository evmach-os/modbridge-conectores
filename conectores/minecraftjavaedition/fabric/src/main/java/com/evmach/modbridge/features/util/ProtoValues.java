package com.evmach.modbridge.features.util;

import com.evmach.modbridge.protocol.v1.Value;
import com.evmach.modbridge.protocol.v1.ValueList;
import java.util.Collection;
import java.util.Map;

/** Pequenos atalhos para montar {@link Value} (mapas {@code data}/{@code extra} dos protos). */
public final class ProtoValues {
    private ProtoValues() {
    }

    public static Value str(String s) {
        return Value.newBuilder().setStringValue(s == null ? "" : s).build();
    }

    public static Value bool(boolean b) {
        return Value.newBuilder().setBoolValue(b).build();
    }

    public static Value num(double d) {
        return Value.newBuilder().setDoubleValue(d).build();
    }

    public static Value integer(long i) {
        return Value.newBuilder().setIntValue(i).build();
    }

    public static Value vec3(net.minecraft.world.phys.Vec3 v) {
        return Value.newBuilder().setVec3Value(com.evmach.modbridge.protocol.v1.Vec3.newBuilder()
                .setX(v.x).setY(v.y).setZ(v.z)).build();
    }

    public static Value strList(Collection<String> items) {
        ValueList.Builder list = ValueList.newBuilder();
        for (String s : items) {
            list.addValues(str(s));
        }
        return Value.newBuilder().setListValue(list).build();
    }

    /** Lê um booleano de um mapa {@code extra} (aceita bool, número ou "true"/"1"). */
    public static boolean getBool(Map<String, Value> map, String key, boolean fallback) {
        Value v = map.get(key);
        if (v == null) {
            return fallback;
        }
        return switch (v.getKindCase()) {
            case BOOL_VALUE -> v.getBoolValue();
            case INT_VALUE -> v.getIntValue() != 0L;
            case DOUBLE_VALUE -> v.getDoubleValue() != 0.0;
            case STRING_VALUE -> "true".equalsIgnoreCase(v.getStringValue()) || "1".equals(v.getStringValue());
            default -> fallback;
        };
    }

    /** Lê uma string de um mapa {@code extra}. */
    public static String getString(Map<String, Value> map, String key, String fallback) {
        Value v = map.get(key);
        if (v == null || v.getKindCase() != Value.KindCase.STRING_VALUE) {
            return fallback;
        }
        return v.getStringValue();
    }
}
