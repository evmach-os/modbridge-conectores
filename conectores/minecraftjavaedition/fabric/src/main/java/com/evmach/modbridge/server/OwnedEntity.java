package com.evmach.modbridge.server;

import java.util.UUID;

/**
 * Entidade com dono próprio (o companheiro implementa). Usado pelo relé multiplayer para "o dono
 * controla o que é seu" (CONTRACTS.md §13.4). NPCs comuns usam a tag {@code modbridge.owner:<uuid>}.
 */
public interface OwnedEntity {
    /** UUID do dono, ou null se não tem. */
    UUID modbridgeOwnerId();
}
