package com.evmach.modbridge.relay;

import java.util.ArrayList;
import java.util.List;

import com.evmach.modbridge.protocol.v1.CommandReply;
import com.evmach.modbridge.protocol.v1.CommandResult;
import com.evmach.modbridge.protocol.v1.EntityRef;
import com.evmach.modbridge.protocol.v1.EntityState;
import com.evmach.modbridge.protocol.v1.Event;
import com.evmach.modbridge.protocol.v1.GetPlayersResponse;
import com.evmach.modbridge.protocol.v1.HeardSound;
import com.evmach.modbridge.protocol.v1.ListCompanionsResponse;
import com.evmach.modbridge.protocol.v1.ListNpcsResponse;
import com.evmach.modbridge.protocol.v1.McRelay;
import com.evmach.modbridge.protocol.v1.McRelayEvents;
import com.evmach.modbridge.protocol.v1.PerceptionReport;
import com.evmach.modbridge.protocol.v1.ResultCode;
import com.evmach.modbridge.protocol.v1.SeenEntity;

/**
 * Utilitários de protobuf do relé: limpa o {@code session} das referências (o servidor não conhece a
 * sessão do bridge do jogador; o bridge preenche referências vazias) e faz resultados/eventos caberem
 * no limite de um payload.
 */
public final class RelayProtos {
    /** Folga para o envelope McRelay (tag, tamanho, relay_id). */
    private static final int ENVELOPE_OVERHEAD = 64;
    private static final String TRUNCATED = "lista truncada para caber no pacote do relé";

    private RelayProtos() {
    }

    // ---------------------------------------------------------------- sessão

    public static EntityRef strip(EntityRef ref) {
        return ref.getSession().isEmpty() ? ref : ref.toBuilder().clearSession().build();
    }

    public static EntityState strip(EntityState state) {
        EntityState.Builder b = state.toBuilder();
        if (state.hasRef()) {
            b.setRef(strip(state.getRef()));
        }
        if (state.hasTarget()) {
            b.setTarget(strip(state.getTarget()));
        }
        return b.build();
    }

    public static PerceptionReport strip(PerceptionReport report) {
        PerceptionReport.Builder b = report.toBuilder();
        if (report.hasObserver()) {
            b.setObserver(strip(report.getObserver()));
        }
        for (int i = 0; i < b.getSeenCount(); i++) {
            SeenEntity seen = b.getSeen(i);
            if (seen.hasEntity()) {
                b.setSeen(i, seen.toBuilder().setEntity(strip(seen.getEntity())));
            }
        }
        for (int i = 0; i < b.getHeardCount(); i++) {
            HeardSound heard = b.getHeard(i);
            if (heard.hasSource()) {
                b.setHeard(i, heard.toBuilder().setSource(strip(heard.getSource())));
            }
        }
        return b.build();
    }

    public static Event strip(Event event) {
        Event.Builder b = event.toBuilder().clearSession();
        if (event.hasSource()) {
            b.setSource(strip(event.getSource()));
        }
        if (event.hasTarget()) {
            b.setTarget(strip(event.getTarget()));
        }
        switch (event.getPayloadCase()) {
            case ENTITY -> b.setEntity(strip(event.getEntity()));
            case PERCEPTION -> b.setPerception(strip(event.getPerception()));
            default -> {
            }
        }
        return b.build();
    }

    public static CommandResult strip(CommandResult result) {
        CommandResult.Builder b = result.toBuilder();
        switch (result.getPayloadCase()) {
            case REPLY -> {
                CommandReply reply = result.getReply();
                if (reply.hasEntity()) {
                    b.setReply(reply.toBuilder().setEntity(strip(reply.getEntity())));
                }
            }
            case PLAYERS -> {
                GetPlayersResponse.Builder list = GetPlayersResponse.newBuilder();
                for (EntityState s : result.getPlayers().getPlayersList()) {
                    list.addPlayers(strip(s));
                }
                b.setPlayers(list);
            }
            case NPCS -> {
                ListNpcsResponse.Builder list = ListNpcsResponse.newBuilder();
                for (EntityState s : result.getNpcs().getNpcsList()) {
                    list.addNpcs(strip(s));
                }
                b.setNpcs(list);
            }
            case ENTITY -> b.setEntity(strip(result.getEntity()));
            case PERCEPTION -> b.setPerception(strip(result.getPerception()));
            case COMPANIONS -> {
                ListCompanionsResponse.Builder list = ListCompanionsResponse.newBuilder();
                for (EntityState s : result.getCompanions().getCompanionsList()) {
                    list.addCompanions(strip(s));
                }
                b.setCompanions(list);
            }
            default -> {
            }
        }
        return b.build();
    }

    // ---------------------------------------------------------------- tamanho

    /**
     * Faz o resultado caber em {@code maxBytes} (serializado dentro de um McRelay): corta listas pela
     * metade até caber; se não houver lista para cortar, troca por um erro.
     */
    public static CommandResult fit(CommandResult result, int maxBytes) {
        CommandResult current = result;
        for (int guard = 0; guard < 32 && current.getSerializedSize() + ENVELOPE_OVERHEAD > maxBytes; guard++) {
            CommandResult smaller = halve(current);
            if (smaller == null) {
                return CommandResult.newBuilder()
                        .setRequestId(result.getRequestId())
                        .setCode(ResultCode.RESULT_CODE_ERROR)
                        .setMessage("resultado grande demais para o relé (" + result.getSerializedSize() + " bytes)")
                        .build();
            }
            current = smaller;
        }
        return current;
    }

    private static CommandResult halve(CommandResult r) {
        CommandResult.Builder b = r.toBuilder();
        switch (r.getPayloadCase()) {
            case PLAYERS -> {
                List<EntityState> list = r.getPlayers().getPlayersList();
                if (list.size() <= 1) {
                    return null;
                }
                b.setPlayers(GetPlayersResponse.newBuilder().addAllPlayers(list.subList(0, list.size() / 2)));
            }
            case NPCS -> {
                List<EntityState> list = r.getNpcs().getNpcsList();
                if (list.size() <= 1) {
                    return null;
                }
                b.setNpcs(ListNpcsResponse.newBuilder().addAllNpcs(list.subList(0, list.size() / 2)));
            }
            case COMPANIONS -> {
                List<EntityState> list = r.getCompanions().getCompanionsList();
                if (list.size() <= 1) {
                    return null;
                }
                b.setCompanions(ListCompanionsResponse.newBuilder().addAllCompanions(list.subList(0, list.size() / 2)));
            }
            case PERCEPTION -> {
                PerceptionReport p = r.getPerception();
                if (p.getSeenCount() <= 1 && p.getHeardCount() <= 1) {
                    return null;
                }
                PerceptionReport.Builder pb = p.toBuilder().clearSeen().clearHeard()
                        .addAllSeen(p.getSeenList().subList(0, p.getSeenCount() / 2))
                        .addAllHeard(p.getHeardList().subList(0, p.getHeardCount() / 2));
                b.setPerception(pb);
            }
            default -> {
                return null;
            }
        }
        return b.setMessage(TRUNCATED).build();
    }

    /** Divide eventos em envelopes McRelay(relay_events) de até {@code maxBytes} cada (descarta os enormes). */
    public static List<McRelay> eventBatches(List<Event> events, int maxBytes) {
        List<McRelay> out = new ArrayList<>();
        McRelayEvents.Builder batch = McRelayEvents.newBuilder();
        int size = 0;
        for (Event e : events) {
            int eventSize = e.getSerializedSize() + 8;
            if (eventSize + ENVELOPE_OVERHEAD > maxBytes) {
                continue;
            }
            if (size + eventSize + ENVELOPE_OVERHEAD > maxBytes && batch.getEventsCount() > 0) {
                out.add(McRelay.newBuilder().setRelayEvents(batch).build());
                batch = McRelayEvents.newBuilder();
                size = 0;
            }
            batch.addEvents(e);
            size += eventSize;
        }
        if (batch.getEventsCount() > 0) {
            out.add(McRelay.newBuilder().setRelayEvents(batch).build());
        }
        return out;
    }
}
