package com.evmach.modbridge.features.companion;

import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.Set;

/**
 * Nomes, durações e modo de loop das animações do companheiro, para o lado servidor (que não
 * conhece os keyframes). ARQUIVO GERADO por blockbench/tools/bbmodel_to_java.py; não edite à mão.
 */
public final class CompanionAnimationSpecs {
    public enum LoopMode { ONCE, LOOP, HOLD }

    /** override = substitui a base procedural (idle/walk) em vez de somar. */
    public record Spec(String name, float lengthSeconds, LoopMode loopMode, boolean override) {
        public int lengthTicks() {
            return Math.max(1, Math.round(this.lengthSeconds * 20.0F));
        }
    }

    private static final Map<String, Spec> SPECS;

    static {
        Map<String, Spec> map = new LinkedHashMap<>();
        map.put("idle", new Spec("idle", 3.0F, LoopMode.LOOP, false));
        map.put("walk", new Spec("walk", 1.0F, LoopMode.LOOP, false));
        map.put("wave", new Spec("wave", 1.6F, LoopMode.ONCE, false));
        map.put("attack", new Spec("attack", 0.5F, LoopMode.ONCE, false));
        map.put("pickup", new Spec("pickup", 1.0F, LoopMode.ONCE, false));
        map.put("give", new Spec("give", 1.0F, LoopMode.ONCE, false));
        map.put("talk", new Spec("talk", 0.8F, LoopMode.LOOP, false));
        map.put("sit", new Spec("sit", 0.5F, LoopMode.HOLD, true));
        map.put("dance", new Spec("dance", 1.2F, LoopMode.LOOP, true));
        map.put("celebrate", new Spec("celebrate", 1.5F, LoopMode.ONCE, true));
        SPECS = Collections.unmodifiableMap(map);
    }

    private CompanionAnimationSpecs() {
    }

    /** Especificação pelo nome (null se não existir). */
    public static Spec get(String name) {
        return name == null ? null : SPECS.get(name);
    }

    public static Set<String> names() {
        return SPECS.keySet();
    }
}
