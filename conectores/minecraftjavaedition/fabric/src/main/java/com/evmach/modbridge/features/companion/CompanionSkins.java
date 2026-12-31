package com.evmach.modbridge.features.companion;

import java.util.ArrayList;
import java.util.List;
import java.util.Locale;

/**
 * Cores do corpo do companheiro ({@code CompanionExpression.skin}; campo novo e opcional, compatível com o
 * protocolo 1.6).
 *
 * <p>Só o corpo/roupa muda (macacão, emblema, calça, luvas, mochila); a viseira, as expressões e a antena são
 * iguais em todas. A cor é um dado sincronizado da entidade (outros jogadores com o mod veem igual) e fica salva
 * no mundo. Vazio = padrão ({@code textures/entity/companion.png}, azul); senão {@code companion_<cor>.png},
 * geradas por {@code blockbench/tools/gen_texture.py} (um resource pack pode trocar cada uma).
 */
public final class CompanionSkins {
    /** Volta ao padrão (CompanionExpression.skin = "default"); guardado como "". */
    public static final String DEFAULT = "default";

    /** A paleta, na ordem: azul é a aparência padrão. */
    public static final List<String> SKINS = List.of("azul", "vermelho", "verde", "amarelo", "roxo", "laranja", "rosa",
            "grafite");

    private CompanionSkins() {
    }

    /** Nome da paleta (minúsculas, sem espaços) ou "" se não for um ({@link #DEFAULT} também dá ""). */
    public static String normalize(String skin) {
        if (skin == null) {
            return "";
        }
        String s = skin.trim().toLowerCase(Locale.ROOT);
        return SKINS.contains(s) ? s : "";
    }

    /**
     * Protocolo 1.9: os nomes da ação {@code appearance} ({@code params.avatars} de {@code companion.appearance}):
     * {@link #DEFAULT} e a paleta, na ordem.
     */
    public static List<String> avatars() {
        List<String> out = new ArrayList<>(SKINS.size() + 1);
        out.add(DEFAULT);
        out.addAll(SKINS);
        return out;
    }

    /**
     * Protocolo 1.9: o avatar pedido no {@code appearance} normalizado ({@code ""} = o padrão, {@link #DEFAULT} ou um
     * da paleta), ou null se não for um nome aceito ({@code reason = "unknown_avatar"}).
     */
    public static String avatarOrNull(String avatar) {
        String s = avatar == null ? "" : avatar.trim().toLowerCase(Locale.ROOT);
        if (s.isEmpty() || DEFAULT.equals(s)) {
            return DEFAULT;
        }
        return SKINS.contains(s) ? s : null;
    }

    /** {@code skin} de {@code CompanionExpression} é aceito? ("" = não muda, {@link #DEFAULT} ou um da paleta.) */
    public static boolean isValidRequest(String skin) {
        String s = skin == null ? "" : skin.trim().toLowerCase(Locale.ROOT);
        return s.isEmpty() || DEFAULT.equals(s) || SKINS.contains(s);
    }
}
