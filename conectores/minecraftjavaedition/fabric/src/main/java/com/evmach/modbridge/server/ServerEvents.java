package com.evmach.modbridge.server;

import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.ConcurrentLinkedQueue;
import java.util.concurrent.atomic.AtomicInteger;

import com.evmach.modbridge.core.Log;
import com.evmach.modbridge.protocol.v1.Event;

/** Fila de eventos do lado servidor, esvaziada no próximo TickSnapshot. */
public final class ServerEvents {
    private static final int MAX_QUEUED = 10_000;
    private static final ConcurrentLinkedQueue<Event> QUEUE = new ConcurrentLinkedQueue<>();
    private static final AtomicInteger SIZE = new AtomicInteger();

    private ServerEvents() {
    }

    /**
     * Enfileira um evento para o próximo TickSnapshot. Seguro em qualquer thread.
     * Preenche {@code session} e {@code timestamp_ms} (Unix epoch, ms) quando vazios.
     * Sem consumidor (link servidor desconectado e nenhum jogador do relé querendo eventos) o evento é
     * descartado (não há quem o receba).
     */
    public static void emit(Event.Builder event) {
        if (event == null || !ServerRuntime.wantsEvents()) {
            return;
        }
        if (event.getSession().isEmpty()) {
            event.setSession(ServerRuntime.sessionId());
        }
        if (event.getTimestampMs() == 0L) {
            event.setTimestampMs(System.currentTimeMillis());
        }
        if (SIZE.get() >= MAX_QUEUED) {
            Log.warnRateLimited("server-events-full", 10_000L, "fila de eventos cheia; evento {} descartado",
                    event.getType());
            return;
        }
        QUEUE.add(event.build());
        SIZE.incrementAndGet();
    }

    /** true se há eventos esperando. */
    public static boolean hasPending() {
        return SIZE.get() > 0;
    }

    /** Retira até {@code max} eventos, na ordem de emissão. */
    public static List<Event> drain(int max) {
        List<Event> out = new ArrayList<>();
        Event e;
        while (out.size() < max && (e = QUEUE.poll()) != null) {
            SIZE.decrementAndGet();
            out.add(e);
        }
        return out;
    }

    public static void clear() {
        while (QUEUE.poll() != null) {
            SIZE.decrementAndGet();
        }
        SIZE.set(0);
    }
}
