package com.evmach.modbridge.features.client;

import com.evmach.modbridge.features.client.anim.CompanionAnimator;
import com.mojang.blaze3d.vertex.PoseStack;
import java.util.function.Function;
import net.minecraft.client.model.ArmedModel;
import net.minecraft.client.model.EntityModel;
import net.minecraft.client.model.geom.ModelLayerLocation;
import net.minecraft.client.model.geom.ModelPart;
import net.minecraft.client.model.geom.PartPose;
import net.minecraft.client.model.geom.builders.CubeDeformation;
import net.minecraft.client.model.geom.builders.CubeListBuilder;
import net.minecraft.client.model.geom.builders.LayerDefinition;
import net.minecraft.client.model.geom.builders.MeshDefinition;
import net.minecraft.client.model.geom.builders.PartDefinition;
import net.minecraft.resources.Identifier;
import net.minecraft.world.entity.HumanoidArm;

/**
 * Modelo do companheiro "player 2": robozinho amigável com viseira, antena, orelhas e mochila.
 *
 * <p>{@link #createBodyLayer()} está no formato do export "Modded Entity" (Java, nomes Mojang) do
 * Blockbench e é GERADO a partir de {@code blockbench/companion.bbmodel} por
 * {@code blockbench/tools/bbmodel_to_java.py} (trecho entre os marcadores bb-mesh). Os nomes dos
 * ossos são usados pelas animações: root, body, head, antenna, right_arm, left_arm, backpack,
 * right_leg, left_leg.
 */
public class CompanionModel extends EntityModel<CompanionRenderState> implements ArmedModel<CompanionRenderState> {
    public static final ModelLayerLocation LAYER =
            new ModelLayerLocation(Identifier.fromNamespaceAndPath("modbridge", "companion"), "main");

    private final Function<String, ModelPart> parts;
    private final ModelPart body;
    private final ModelPart head;
    private final ModelPart rightArm;
    private final ModelPart leftArm;

    public CompanionModel(ModelPart bakedRoot) {
        super(bakedRoot.getChild("root"));
        this.parts = this.root.createPartLookup();
        this.body = this.partOr("body", this.root);
        this.head = this.partOr("head", this.body);
        this.rightArm = this.partOr("right_arm", this.body);
        this.leftArm = this.partOr("left_arm", this.body);
    }

    private ModelPart partOr(String name, ModelPart fallback) {
        ModelPart p = this.parts.apply(name);
        return p != null ? p : fallback;
    }

    // <bb-mesh>
    public static LayerDefinition createBodyLayer() {
        MeshDefinition meshdefinition = new MeshDefinition();
        PartDefinition partdefinition = meshdefinition.getRoot();

        PartDefinition root = partdefinition.addOrReplaceChild("root", CubeListBuilder.create(),
            PartPose.offset(0.0F, 24.0F, 0.0F));

        PartDefinition body = root.addOrReplaceChild("body", CubeListBuilder.create()
            .texOffs(16, 16).addBox(-4.0F, -12.0F, -2.0F, 8.0F, 12.0F, 4.0F, new CubeDeformation(0.0F)),
            PartPose.offset(0.0F, -12.0F, 0.0F));

        PartDefinition head = body.addOrReplaceChild("head", CubeListBuilder.create()
            .texOffs(0, 0).addBox(-4.0F, -8.0F, -4.0F, 8.0F, 8.0F, 8.0F, new CubeDeformation(0.0F))
            .texOffs(32, 0).addBox(-3.0F, -5.0F, -4.5F, 6.0F, 2.0F, 1.0F, new CubeDeformation(0.0F))
            .texOffs(32, 4).addBox(-5.0F, -5.0F, -1.0F, 1.0F, 2.0F, 2.0F, new CubeDeformation(0.0F))
            .texOffs(40, 4).addBox(4.0F, -5.0F, -1.0F, 1.0F, 2.0F, 2.0F, new CubeDeformation(0.0F)),
            PartPose.offset(0.0F, -12.0F, 0.0F));

        PartDefinition antenna = head.addOrReplaceChild("antenna", CubeListBuilder.create()
            .texOffs(48, 0).addBox(-0.5F, -3.0F, -0.5F, 1.0F, 3.0F, 1.0F, new CubeDeformation(0.0F))
            .texOffs(52, 0).addBox(-1.0F, -5.0F, -1.0F, 2.0F, 2.0F, 2.0F, new CubeDeformation(0.0F)),
            PartPose.offset(0.0F, -8.0F, 0.0F));

        PartDefinition right_arm = body.addOrReplaceChild("right_arm", CubeListBuilder.create()
            .texOffs(40, 16).addBox(-3.0F, -2.0F, -2.0F, 4.0F, 12.0F, 4.0F, new CubeDeformation(0.0F)),
            PartPose.offset(-5.0F, -10.0F, 0.0F));

        PartDefinition left_arm = body.addOrReplaceChild("left_arm", CubeListBuilder.create()
            .texOffs(32, 48).addBox(-1.0F, -2.0F, -2.0F, 4.0F, 12.0F, 4.0F, new CubeDeformation(0.0F)),
            PartPose.offset(5.0F, -10.0F, 0.0F));

        PartDefinition backpack = body.addOrReplaceChild("backpack", CubeListBuilder.create()
            .texOffs(0, 32).addBox(-3.0F, 0.0F, 0.0F, 6.0F, 7.0F, 3.0F, new CubeDeformation(0.0F))
            .texOffs(18, 32).addBox(-2.0F, 3.0F, 3.0F, 4.0F, 3.0F, 1.0F, new CubeDeformation(0.0F))
            .texOffs(0, 42).addBox(-3.5F, -2.0F, 0.5F, 7.0F, 2.0F, 2.0F, new CubeDeformation(0.0F)),
            PartPose.offset(0.0F, -10.0F, 2.0F));

        PartDefinition right_leg = root.addOrReplaceChild("right_leg", CubeListBuilder.create()
            .texOffs(0, 16).addBox(-2.0F, 0.0F, -2.0F, 4.0F, 12.0F, 4.0F, new CubeDeformation(0.0F)),
            PartPose.offset(-1.9F, -12.0F, 0.0F));

        PartDefinition left_leg = root.addOrReplaceChild("left_leg", CubeListBuilder.create()
            .texOffs(16, 48).addBox(-2.0F, 0.0F, -2.0F, 4.0F, 12.0F, 4.0F, new CubeDeformation(0.0F)),
            PartPose.offset(1.9F, -12.0F, 0.0F));

        return LayerDefinition.create(meshdefinition, 64, 64);
    }
    // </bb-mesh>

    /** Parte pelo nome do osso (null se não existir). */
    public ModelPart part(String name) {
        return this.parts.apply(name);
    }

    public Function<String, ModelPart> partLookup() {
        return this.parts;
    }

    public ModelPart rootPart() {
        return this.root;
    }

    public ModelPart head() {
        return this.head;
    }

    @Override
    public void setupAnim(CompanionRenderState state) {
        super.setupAnim(state);
        CompanionAnimator.animate(this, state);
    }

    @Override
    public void translateToHand(CompanionRenderState state, HumanoidArm arm, PoseStack poseStack) {
        this.root.translateAndRotate(poseStack);
        if (this.body != this.root) {
            this.body.translateAndRotate(poseStack);
        }
        ModelPart armPart = arm == HumanoidArm.LEFT ? this.leftArm : this.rightArm;
        if (armPart != this.body) {
            armPart.translateAndRotate(poseStack);
        }
    }
}
