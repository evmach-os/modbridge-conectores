package com.evmach.modbridge.features.client;

import java.util.HashMap;
import java.util.Map;
import com.evmach.modbridge.client.voice.VoicePlayer;
import com.evmach.modbridge.features.client.anim.CompanionAnimations;
import com.evmach.modbridge.features.client.anim.KeyframeAnimation;
import com.evmach.modbridge.features.companion.CompanionEntity;
import com.evmach.modbridge.features.companion.CompanionFace;
import com.evmach.modbridge.features.companion.CompanionSkins;
import com.evmach.modbridge.features.companion.CompanionVitals;
import com.mojang.blaze3d.vertex.PoseStack;
import net.minecraft.client.renderer.entity.EntityRendererProvider;
import net.minecraft.client.renderer.entity.MobRenderer;
import net.minecraft.client.renderer.entity.layers.ItemInHandLayer;
import net.minecraft.client.renderer.entity.state.ArmedEntityRenderState;
import net.minecraft.resources.Identifier;

/**
 * Renderer do companheiro (padrão 26.x: extractRenderState -> estado -> modelo), com nome visível
 * (MobRenderer), o item da mão (ItemInHandLayer) e, protocolo 1.6, a viseira/antena emissivas
 * (CompanionVisorLayer) e a pose de desligado.
 */
public class CompanionRenderer extends MobRenderer<CompanionEntity, CompanionRenderState, CompanionModel> {
    public static final Identifier TEXTURE = Identifier.fromNamespaceAndPath("modbridge", "textures/entity/companion.png");
    /**
     * Texturas das cores do corpo ({@link CompanionSkins#SKINS}): {@code companion_<cor>.png}. A viseira, as expressões
     * e a antena (CompanionVisorLayer) são as mesmas em todas.
     */
    private static final Map<String, Identifier> SKIN_TEXTURES = skinTextures();

    /** Escala do modelo (32 px de altura -> 1,8 m). */
    private static final float MODEL_SCALE = 0.9F;
    private static final VoicePlayer.Mouth CLOSED_MOUTH = new VoicePlayer.Mouth(0, 0, "");
    /** Transição entre animações, em ticks. */
    private static final float FADE_TICKS = 4.0F;
    /** Unidades de "walkAnimationPos" por ciclo de passada (igual ao cos(pos * 0.6662) vanilla). */
    private static final float WALK_CYCLE = (float) (2.0 * Math.PI / 0.6662);
    /** Protocolo 1.6: tempos da pose de desligado (ticks): sentar, a cabeça cair e levantar depois de religar. */
    private static final float SIT_DOWN_TICKS = 14.0F;
    private static final float HEAD_DROP_TICKS = 16.0F;
    private static final float STAND_UP_TICKS = 12.0F;
    /** Expressão temporária vencida há mais que isto sem atualização do servidor → neutral. */
    private static final long STALE_FACE_TICKS = 20L;

    private final float[] scratch = new float[2];

    public CompanionRenderer(EntityRendererProvider.Context context) {
        super(context, new CompanionModel(context.bakeLayer(CompanionModel.LAYER)), 0.5F);
        this.addLayer(new ItemInHandLayer<>(this));
        // Protocolo 1.6: expressão da viseira e antena acesa, com brilho próprio.
        this.addLayer(new CompanionVisorLayer(this));
    }

    @Override
    public CompanionRenderState createRenderState() {
        return new CompanionRenderState();
    }

    @Override
    public Identifier getTextureLocation(CompanionRenderState state) {
        return state.skinTexture != null ? state.skinTexture : TEXTURE;
    }

    /** Textura do corpo pela cor sincronizada: "" (padrão) ou desconhecida → companion.png. */
    public static Identifier skinTexture(String skin) {
        if (skin == null || skin.isEmpty()) {
            return TEXTURE;
        }
        return SKIN_TEXTURES.getOrDefault(skin, TEXTURE);
    }

    private static Map<String, Identifier> skinTextures() {
        Map<String, Identifier> out = new HashMap<>();
        for (String skin : CompanionSkins.SKINS) {
            out.put(skin, Identifier.fromNamespaceAndPath("modbridge", "textures/entity/companion_" + skin + ".png"));
        }
        return Map.copyOf(out);
    }

    @Override
    protected void scale(CompanionRenderState state, PoseStack poseStack) {
        poseStack.scale(MODEL_SCALE, MODEL_SCALE, MODEL_SCALE);
    }

    @Override
    public void extractRenderState(CompanionEntity entity, CompanionRenderState state, float partialTicks) {
        super.extractRenderState(entity, state, partialTicks);
        ArmedEntityRenderState.extractArmedEntityRenderState(entity, state, this.itemModelResolver, partialTicks);

        long gameTime = entity.level().getGameTime();

        // cor do corpo (dado sincronizado; getTextureLocation lê daqui)
        state.skinTexture = skinTexture(entity.getSkin());

        // animação atual
        state.animation = null;
        state.animationTime = 0.0F;
        state.animationWeight = 0.0F;
        KeyframeAnimation current = CompanionAnimations.get(entity.getAnimationName());
        if (current != null) {
            float elapsed = (float) (gameTime - entity.getAnimationStart()) + partialTicks;
            if (this.evaluate(current, elapsed, entity.getAnimationMode(), entity.getAnimationDuration())) {
                state.animation = current;
                state.animationTime = this.scratch[0];
                state.animationWeight = this.scratch[1];
            }
        }

        // transição: a anterior some e a atual entra em FADE_TICKS
        state.previousAnimation = null;
        state.previousAnimationTime = 0.0F;
        state.previousAnimationWeight = 0.0F;
        float sinceChange = (float) (gameTime - entity.getAnimationChangedAt()) + partialTicks;
        if (sinceChange >= 0.0F && sinceChange < FADE_TICKS) {
            float fade = sinceChange / FADE_TICKS;
            KeyframeAnimation previous = CompanionAnimations.get(entity.getPrevAnimationName());
            if (previous != null) {
                float elapsed = (float) (gameTime - entity.getPrevAnimationStart()) + partialTicks;
                if (this.evaluate(previous, elapsed, entity.getPrevAnimationMode(), entity.getPrevAnimationDuration())) {
                    state.previousAnimation = previous;
                    state.previousAnimationTime = this.scratch[0];
                    state.previousAnimationWeight = this.scratch[1] * (1.0F - fade);
                    // só faz a transição de entrada quando há uma pose anterior para misturar
                    state.animationWeight *= fade;
                }
            }
        }

        // caminhada guiada pelo balanço dos membros
        KeyframeAnimation walk = CompanionAnimations.get("walk");
        state.walkWeight = Math.max(0.0F, Math.min(1.0F, state.walkAnimationSpeed * 2.0F));
        if (walk != null && walk.length() > 0.0F) {
            float cycles = state.walkAnimationPos / WALK_CYCLE;
            cycles -= (float) Math.floor(cycles);
            state.walkTime = cycles * walk.length();
        } else {
            state.walkTime = 0.0F;
        }

        this.extractAppearance(entity, state, gameTime, partialTicks);
    }

    /**
     * Protocolo 1.6: quadro da viseira e da antena (pelo tempo de jogo) e a pose de desligado (sentado,
     * cabeça caída; a cabeça levanta no "inicializando" e ele levanta depois de religar).
     */
    private void extractAppearance(CompanionEntity entity, CompanionRenderState state, long gameTime, float partialTicks) {
        int power = entity.getPowerState();
        float sincePower = Math.max(0.0F, (float) (gameTime - entity.getPowerSince()) + partialTicks);
        float sit;
        float head;
        switch (power) {
            case CompanionEntity.POWER_OFF -> {
                sit = clamp01(sincePower / SIT_DOWN_TICKS);
                head = clamp01((sincePower - 4.0F) / HEAD_DROP_TICKS);
            }
            case CompanionEntity.POWER_BOOTING -> {
                sit = 1.0F;
                head = 1.0F - clamp01(sincePower / CompanionVitals.BOOT_TICKS);
            }
            default -> {
                sit = entity.getPowerSince() > 0L && sincePower < STAND_UP_TICKS ? 1.0F - clamp01(sincePower / STAND_UP_TICKS) : 0.0F;
                head = 0.0F;
            }
        }
        state.shutdownWeight = sit;
        state.headDropWeight = head;
        if (sit > 0.0F) {
            // a cabeça para de seguir o olhar enquanto ele está sentado/desligado
            state.yRot *= 1.0F - sit;
            state.xRot *= 1.0F - sit;
        }

        if (power == CompanionEntity.POWER_OFF) {
            state.faceTexture = null;
            state.antennaTexture = null;
            return;
        }
        long clockTicks = Math.floorMod(gameTime + entity.getId() * 37L, CompanionFaceTextures.CLOCK_PERIOD);
        float clock = (float) clockTicks + partialTicks;
        String face = entity.getFaceName();
        long until = entity.getFaceUntil();
        if (power == CompanionEntity.POWER_ON && until >= 0L && gameTime - until > STALE_FACE_TICKS) {
            // expressão temporária vencida e o servidor não mandou a seguinte (pacote perdido/atrasado)
            face = CompanionFace.NEUTRAL;
        }
        float sinceFace = (float) (gameTime - entity.getFaceSince()) + partialTicks;
        state.faceTexture = CompanionFaceTextures.face(face, sinceFace, clock);
        // Protocolo 1.11: a boca segue a voz que este cliente toca; acabou ou foi cortada, fecha.
        VoicePlayer.Mouth mouth = VoicePlayer.mouth(entity.getId());
        if (mouth == null && CompanionFace.TALKING.equals(face)
                && VoicePlayer.mouthEndedWithin(entity.getId(), sinceFace)) {
            mouth = CLOSED_MOUTH;
        }
        if (mouth != null) {
            Identifier speaking = CompanionFaceTextures.speaking(face, mouth.open(), mouth.shape(), mouth.emotion());
            if (speaking != null) {
                state.faceTexture = speaking;
            }
        }
        state.antennaTexture = CompanionFaceTextures.antenna(entity.getAntennaMode(), power, clock);
    }

    private static float clamp01(float v) {
        return v < 0.0F ? 0.0F : Math.min(1.0F, v);
    }

    /**
     * Tempo local e peso de uma animação; false se ela não está ativa. Resultado em scratch[0]
     * (tempo, s) e scratch[1] (peso 0..1).
     */
    private boolean evaluate(KeyframeAnimation animation, float elapsedTicks, int modeId, int durationTicks) {
        KeyframeAnimation.LoopMode mode = switch (modeId) {
            case CompanionEntity.MODE_LOOP -> KeyframeAnimation.LoopMode.LOOP;
            case CompanionEntity.MODE_HOLD -> KeyframeAnimation.LoopMode.HOLD;
            default -> KeyframeAnimation.LoopMode.ONCE;
        };
        if (elapsedTicks < 0.0F) {
            elapsedTicks = 0.0F;
        }
        if (durationTicks > 0 && elapsedTicks >= durationTicks) {
            return false;
        }
        float time = animation.localTime(elapsedTicks / 20.0F, mode);
        if (time < 0.0F) {
            return false;
        }
        float weight = 1.0F;
        if (mode != KeyframeAnimation.LoopMode.ONCE) {
            weight = Math.min(weight, elapsedTicks / FADE_TICKS);
        }
        if (durationTicks > 0) {
            weight = Math.min(weight, (durationTicks - elapsedTicks) / FADE_TICKS);
        }
        this.scratch[0] = time;
        this.scratch[1] = Math.max(0.0F, Math.min(1.0F, weight));
        return true;
    }
}
