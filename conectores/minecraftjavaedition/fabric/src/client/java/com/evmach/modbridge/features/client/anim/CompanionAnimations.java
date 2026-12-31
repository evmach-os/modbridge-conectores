package com.evmach.modbridge.features.client.anim;

import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.Map;

import static com.evmach.modbridge.features.client.anim.KeyframeAnimation.Channel.POSITION;
import static com.evmach.modbridge.features.client.anim.KeyframeAnimation.Channel.ROTATION;
import static com.evmach.modbridge.features.client.anim.KeyframeAnimation.Channel.SCALE;
import static com.evmach.modbridge.features.client.anim.KeyframeAnimation.Interpolation.CATMULLROM;
import static com.evmach.modbridge.features.client.anim.KeyframeAnimation.Interpolation.LINEAR;
import static com.evmach.modbridge.features.client.anim.KeyframeAnimation.Interpolation.STEP;
import static com.evmach.modbridge.features.client.anim.KeyframeAnimation.kf;

/**
 * Animações do companheiro. ARQUIVO GERADO por blockbench/tools/bbmodel_to_java.py a partir de
 * blockbench/companion.bbmodel; não edite à mão (edite no Blockbench e rode o script).
 * Valores na convenção do Blockbench (graus / pixels / multiplicador).
 */
@SuppressWarnings("unused")
public final class CompanionAnimations {
    public static final KeyframeAnimation IDLE = KeyframeAnimation.builder("idle", 3.0F, KeyframeAnimation.LoopMode.LOOP, false)
        .add("head", ROTATION,
            kf(0.0F, 0.0F, 0.0F, 0.0F, CATMULLROM),
            kf(1.5F, 2.0F, 0.0F, 0.0F, CATMULLROM),
            kf(3.0F, 0.0F, 0.0F, 0.0F, CATMULLROM))
        .add("body", SCALE,
            kf(0.0F, 1.0F, 1.0F, 1.0F, CATMULLROM),
            kf(1.5F, 1.0F, 1.015F, 1.0F, CATMULLROM),
            kf(3.0F, 1.0F, 1.0F, 1.0F, CATMULLROM))
        .add("right_arm", ROTATION,
            kf(0.0F, 0.0F, 0.0F, 3.0F, CATMULLROM),
            kf(1.5F, 0.0F, 0.0F, 6.0F, CATMULLROM),
            kf(3.0F, 0.0F, 0.0F, 3.0F, CATMULLROM))
        .add("left_arm", ROTATION,
            kf(0.0F, 0.0F, 0.0F, -3.0F, CATMULLROM),
            kf(1.5F, 0.0F, 0.0F, -6.0F, CATMULLROM),
            kf(3.0F, 0.0F, 0.0F, -3.0F, CATMULLROM))
        .add("antenna", ROTATION,
            kf(0.0F, 0.0F, 0.0F, -8.0F, CATMULLROM),
            kf(1.5F, 0.0F, 0.0F, 8.0F, CATMULLROM),
            kf(3.0F, 0.0F, 0.0F, -8.0F, CATMULLROM))
        .build();

    public static final KeyframeAnimation WALK = KeyframeAnimation.builder("walk", 1.0F, KeyframeAnimation.LoopMode.LOOP, false)
        .add("right_leg", ROTATION,
            kf(0.0F, -30.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.5F, 30.0F, 0.0F, 0.0F, CATMULLROM),
            kf(1.0F, -30.0F, 0.0F, 0.0F, CATMULLROM))
        .add("left_leg", ROTATION,
            kf(0.0F, 30.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.5F, -30.0F, 0.0F, 0.0F, CATMULLROM),
            kf(1.0F, 30.0F, 0.0F, 0.0F, CATMULLROM))
        .add("right_arm", ROTATION,
            kf(0.0F, 30.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.5F, -30.0F, 0.0F, 0.0F, CATMULLROM),
            kf(1.0F, 30.0F, 0.0F, 0.0F, CATMULLROM))
        .add("left_arm", ROTATION,
            kf(0.0F, -30.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.5F, 30.0F, 0.0F, 0.0F, CATMULLROM),
            kf(1.0F, -30.0F, 0.0F, 0.0F, CATMULLROM))
        .add("root", POSITION,
            kf(0.0F, 0.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.25F, 0.0F, 0.5F, 0.0F, CATMULLROM),
            kf(0.5F, 0.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.75F, 0.0F, 0.5F, 0.0F, CATMULLROM),
            kf(1.0F, 0.0F, 0.0F, 0.0F, CATMULLROM))
        .add("antenna", ROTATION,
            kf(0.0F, 0.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.25F, 0.0F, 0.0F, 6.0F, CATMULLROM),
            kf(0.5F, 0.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.75F, 0.0F, 0.0F, -6.0F, CATMULLROM),
            kf(1.0F, 0.0F, 0.0F, 0.0F, CATMULLROM))
        .build();

    public static final KeyframeAnimation WAVE = KeyframeAnimation.builder("wave", 1.6F, KeyframeAnimation.LoopMode.ONCE, false)
        .add("right_arm", ROTATION,
            kf(0.0F, 0.0F, 0.0F, 0.0F, LINEAR),
            kf(0.2F, 10.0F, 0.0F, 150.0F, CATMULLROM),
            kf(0.45F, 10.0F, 0.0F, 125.0F, CATMULLROM),
            kf(0.7F, 10.0F, 0.0F, 160.0F, CATMULLROM),
            kf(0.95F, 10.0F, 0.0F, 125.0F, CATMULLROM),
            kf(1.2F, 10.0F, 0.0F, 160.0F, CATMULLROM),
            kf(1.6F, 0.0F, 0.0F, 0.0F, LINEAR))
        .add("head", ROTATION,
            kf(0.0F, 0.0F, 0.0F, 0.0F, LINEAR),
            kf(0.3F, 0.0F, 0.0F, 8.0F, LINEAR),
            kf(1.3F, 0.0F, 0.0F, 8.0F, LINEAR),
            kf(1.6F, 0.0F, 0.0F, 0.0F, LINEAR))
        .add("antenna", ROTATION,
            kf(0.0F, 0.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.4F, 0.0F, 0.0F, 12.0F, CATMULLROM),
            kf(0.8F, 0.0F, 0.0F, -12.0F, CATMULLROM),
            kf(1.2F, 0.0F, 0.0F, 12.0F, CATMULLROM),
            kf(1.6F, 0.0F, 0.0F, 0.0F, CATMULLROM))
        .build();

    public static final KeyframeAnimation ATTACK = KeyframeAnimation.builder("attack", 0.5F, KeyframeAnimation.LoopMode.ONCE, false)
        .add("right_arm", ROTATION,
            kf(0.0F, 0.0F, 0.0F, 0.0F, LINEAR),
            kf(0.1F, 110.0F, 0.0F, 0.0F, LINEAR),
            kf(0.25F, 20.0F, 0.0F, 0.0F, LINEAR),
            kf(0.5F, 0.0F, 0.0F, 0.0F, LINEAR))
        .add("body", ROTATION,
            kf(0.0F, 0.0F, 0.0F, 0.0F, LINEAR),
            kf(0.1F, 0.0F, 15.0F, 0.0F, LINEAR),
            kf(0.25F, 0.0F, -15.0F, 0.0F, LINEAR),
            kf(0.5F, 0.0F, 0.0F, 0.0F, LINEAR))
        .build();

    public static final KeyframeAnimation PICKUP = KeyframeAnimation.builder("pickup", 1.0F, KeyframeAnimation.LoopMode.ONCE, false)
        .add("body", ROTATION,
            kf(0.0F, 0.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.35F, -40.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.65F, -40.0F, 0.0F, 0.0F, CATMULLROM),
            kf(1.0F, 0.0F, 0.0F, 0.0F, CATMULLROM))
        .add("right_arm", ROTATION,
            kf(0.0F, 0.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.35F, 40.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.65F, 40.0F, 0.0F, 0.0F, CATMULLROM),
            kf(1.0F, 0.0F, 0.0F, 0.0F, CATMULLROM))
        .add("left_arm", ROTATION,
            kf(0.0F, 0.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.35F, 30.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.65F, 30.0F, 0.0F, 0.0F, CATMULLROM),
            kf(1.0F, 0.0F, 0.0F, 0.0F, CATMULLROM))
        .add("root", POSITION,
            kf(0.0F, 0.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.35F, 0.0F, -1.5F, 0.0F, CATMULLROM),
            kf(0.65F, 0.0F, -1.5F, 0.0F, CATMULLROM),
            kf(1.0F, 0.0F, 0.0F, 0.0F, CATMULLROM))
        .build();

    public static final KeyframeAnimation GIVE = KeyframeAnimation.builder("give", 1.0F, KeyframeAnimation.LoopMode.ONCE, false)
        .add("right_arm", ROTATION,
            kf(0.0F, 0.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.3F, 75.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.7F, 75.0F, 0.0F, 0.0F, CATMULLROM),
            kf(1.0F, 0.0F, 0.0F, 0.0F, CATMULLROM))
        .add("left_arm", ROTATION,
            kf(0.0F, 0.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.3F, 60.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.7F, 60.0F, 0.0F, 0.0F, CATMULLROM),
            kf(1.0F, 0.0F, 0.0F, 0.0F, CATMULLROM))
        .add("body", ROTATION,
            kf(0.0F, 0.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.3F, -10.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.7F, -10.0F, 0.0F, 0.0F, CATMULLROM),
            kf(1.0F, 0.0F, 0.0F, 0.0F, CATMULLROM))
        .build();

    public static final KeyframeAnimation TALK = KeyframeAnimation.builder("talk", 0.8F, KeyframeAnimation.LoopMode.LOOP, false)
        .add("head", ROTATION,
            kf(0.0F, 0.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.2F, 6.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.4F, -2.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.6F, 4.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.8F, 0.0F, 0.0F, 0.0F, CATMULLROM))
        .add("antenna", ROTATION,
            kf(0.0F, 0.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.2F, 0.0F, 0.0F, 10.0F, CATMULLROM),
            kf(0.4F, 0.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.6F, 0.0F, 0.0F, -10.0F, CATMULLROM),
            kf(0.8F, 0.0F, 0.0F, 0.0F, CATMULLROM))
        .add("right_arm", ROTATION,
            kf(0.0F, 0.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.4F, 15.0F, 0.0F, 12.0F, CATMULLROM),
            kf(0.8F, 0.0F, 0.0F, 0.0F, CATMULLROM))
        .build();

    public static final KeyframeAnimation SIT = KeyframeAnimation.builder("sit", 0.5F, KeyframeAnimation.LoopMode.HOLD, true)
        .add("root", POSITION,
            kf(0.0F, 0.0F, 0.0F, 0.0F, LINEAR),
            kf(0.5F, 0.0F, -10.0F, 0.0F, LINEAR))
        .add("right_leg", ROTATION,
            kf(0.0F, 0.0F, 0.0F, 0.0F, LINEAR),
            kf(0.5F, 90.0F, -10.0F, 0.0F, LINEAR))
        .add("left_leg", ROTATION,
            kf(0.0F, 0.0F, 0.0F, 0.0F, LINEAR),
            kf(0.5F, 90.0F, 10.0F, 0.0F, LINEAR))
        .add("right_arm", ROTATION,
            kf(0.0F, 0.0F, 0.0F, 0.0F, LINEAR),
            kf(0.5F, 20.0F, 0.0F, 0.0F, LINEAR))
        .add("left_arm", ROTATION,
            kf(0.0F, 0.0F, 0.0F, 0.0F, LINEAR),
            kf(0.5F, 20.0F, 0.0F, 0.0F, LINEAR))
        .build();

    public static final KeyframeAnimation DANCE = KeyframeAnimation.builder("dance", 1.2F, KeyframeAnimation.LoopMode.LOOP, true)
        .add("root", POSITION,
            kf(0.0F, 0.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.3F, 0.0F, -1.0F, 0.0F, CATMULLROM),
            kf(0.6F, 0.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.9F, 0.0F, -1.0F, 0.0F, CATMULLROM),
            kf(1.2F, 0.0F, 0.0F, 0.0F, CATMULLROM))
        .add("body", ROTATION,
            kf(0.0F, 0.0F, 0.0F, -10.0F, CATMULLROM),
            kf(0.6F, 0.0F, 0.0F, 10.0F, CATMULLROM),
            kf(1.2F, 0.0F, 0.0F, -10.0F, CATMULLROM))
        .add("right_arm", ROTATION,
            kf(0.0F, 0.0F, 0.0F, 110.0F, CATMULLROM),
            kf(0.6F, 0.0F, 0.0F, 140.0F, CATMULLROM),
            kf(1.2F, 0.0F, 0.0F, 110.0F, CATMULLROM))
        .add("left_arm", ROTATION,
            kf(0.0F, 0.0F, 0.0F, -140.0F, CATMULLROM),
            kf(0.6F, 0.0F, 0.0F, -110.0F, CATMULLROM),
            kf(1.2F, 0.0F, 0.0F, -140.0F, CATMULLROM))
        .add("head", ROTATION,
            kf(0.0F, 0.0F, 0.0F, 8.0F, CATMULLROM),
            kf(0.6F, 0.0F, 0.0F, -8.0F, CATMULLROM),
            kf(1.2F, 0.0F, 0.0F, 8.0F, CATMULLROM))
        .add("antenna", ROTATION,
            kf(0.0F, 0.0F, 0.0F, -15.0F, CATMULLROM),
            kf(0.6F, 0.0F, 0.0F, 15.0F, CATMULLROM),
            kf(1.2F, 0.0F, 0.0F, -15.0F, CATMULLROM))
        .add("right_leg", ROTATION,
            kf(0.0F, 0.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.3F, -15.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.6F, 0.0F, 0.0F, 0.0F, CATMULLROM),
            kf(1.2F, 0.0F, 0.0F, 0.0F, CATMULLROM))
        .add("left_leg", ROTATION,
            kf(0.0F, 0.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.6F, 0.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.9F, -15.0F, 0.0F, 0.0F, CATMULLROM),
            kf(1.2F, 0.0F, 0.0F, 0.0F, CATMULLROM))
        .build();

    public static final KeyframeAnimation CELEBRATE = KeyframeAnimation.builder("celebrate", 1.5F, KeyframeAnimation.LoopMode.ONCE, true)
        .add("root", POSITION,
            kf(0.0F, 0.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.25F, 0.0F, -1.0F, 0.0F, CATMULLROM),
            kf(0.5F, 0.0F, 4.0F, 0.0F, CATMULLROM),
            kf(0.75F, 0.0F, 0.0F, 0.0F, CATMULLROM),
            kf(1.0F, 0.0F, 3.0F, 0.0F, CATMULLROM),
            kf(1.25F, 0.0F, 0.0F, 0.0F, CATMULLROM),
            kf(1.5F, 0.0F, 0.0F, 0.0F, CATMULLROM))
        .add("right_arm", ROTATION,
            kf(0.0F, 0.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.4F, 0.0F, 0.0F, 160.0F, CATMULLROM),
            kf(1.2F, 0.0F, 0.0F, 160.0F, CATMULLROM),
            kf(1.5F, 0.0F, 0.0F, 0.0F, CATMULLROM))
        .add("left_arm", ROTATION,
            kf(0.0F, 0.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.4F, 0.0F, 0.0F, -160.0F, CATMULLROM),
            kf(1.2F, 0.0F, 0.0F, -160.0F, CATMULLROM),
            kf(1.5F, 0.0F, 0.0F, 0.0F, CATMULLROM))
        .add("head", ROTATION,
            kf(0.0F, 0.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.4F, 10.0F, 0.0F, 0.0F, CATMULLROM),
            kf(1.2F, 10.0F, 0.0F, 0.0F, CATMULLROM),
            kf(1.5F, 0.0F, 0.0F, 0.0F, CATMULLROM))
        .add("antenna", ROTATION,
            kf(0.0F, 0.0F, 0.0F, 0.0F, CATMULLROM),
            kf(0.3F, 0.0F, 0.0F, 20.0F, CATMULLROM),
            kf(0.6F, 0.0F, 0.0F, -20.0F, CATMULLROM),
            kf(0.9F, 0.0F, 0.0F, 20.0F, CATMULLROM),
            kf(1.2F, 0.0F, 0.0F, -20.0F, CATMULLROM),
            kf(1.5F, 0.0F, 0.0F, 0.0F, CATMULLROM))
        .build();

    private static final Map<String, KeyframeAnimation> BY_NAME;

    static {
        Map<String, KeyframeAnimation> map = new LinkedHashMap<>();
        map.put(IDLE.name(), IDLE);
        map.put(WALK.name(), WALK);
        map.put(WAVE.name(), WAVE);
        map.put(ATTACK.name(), ATTACK);
        map.put(PICKUP.name(), PICKUP);
        map.put(GIVE.name(), GIVE);
        map.put(TALK.name(), TALK);
        map.put(SIT.name(), SIT);
        map.put(DANCE.name(), DANCE);
        map.put(CELEBRATE.name(), CELEBRATE);
        BY_NAME = Collections.unmodifiableMap(map);
    }

    private CompanionAnimations() {
    }

    /** Animação pelo nome (null se não existir). */
    public static KeyframeAnimation get(String name) {
        return name == null ? null : BY_NAME.get(name);
    }

    public static Map<String, KeyframeAnimation> all() {
        return BY_NAME;
    }
}
