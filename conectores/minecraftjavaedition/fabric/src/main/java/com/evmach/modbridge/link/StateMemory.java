package com.evmach.modbridge.link;

import java.lang.foreign.Arena;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.MemoryLayout;
import java.lang.foreign.MemorySegment;
import java.lang.foreign.SymbolLookup;
import java.lang.foreign.ValueLayout;
import java.lang.invoke.MethodHandle;
import java.lang.invoke.VarHandle;
import java.nio.ByteOrder;
import java.time.Instant;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.function.Consumer;

import com.evmach.modbridge.protocol.v1.EntityState;
import com.evmach.modbridge.protocol.v1.TickSnapshot;
import com.evmach.modbridge.protocol.v1.WorldState;

/**
 * Protocolo 1.12: publica o estado do jogo em memória compartilhada (CONTRACTS §8.3), para o SDK ler sem esperar o tick.
 * Mesmo formato do {@code state_shm.rs} do mb-shim. Fora do Windows, ou se algo falhar, fica desligado e o SDK usa o bridge.
 * Só a thread do jogo chama.
 */
public final class StateMemory {
    private static final String PREFIX = "Local\\ModBridge.State.";
    private static final int MAGIC = 0x5453424D;
    private static final int LAYOUT = 1;
    private static final int HEADER = 64;
    private static final int SLOT_HEADER = 64;
    private static final int SLOTS = 3;
    private static final int SLOT_SIZE = 1 << 20;
    private static final long TOTAL = HEADER + (long) SLOTS * (SLOT_HEADER + SLOT_SIZE);

    private static final int PAGE_READWRITE = 4;
    private static final int FILE_MAP_WRITE = 2;
    private static final int ERROR_ALREADY_EXISTS = 183;

    private static final VarHandle INT = ValueLayout.JAVA_INT.withOrder(ByteOrder.LITTLE_ENDIAN).varHandle();
    private static final VarHandle LONG = ValueLayout.JAVA_LONG.withOrder(ByteOrder.LITTLE_ENDIAN).varHandle();

    private final String name;
    private final Consumer<String> warn;
    private final Map<String, EntityState> entities = new LinkedHashMap<>();
    private WorldState world;
    private MemorySegment memory;
    private boolean synced;
    private boolean failed;
    private long seq;

    public StateMemory(String instanceId, Consumer<String> warn) {
        this.name = PREFIX + instanceId;
        this.warn = warn;
        this.failed = instanceId.isEmpty() || !System.getProperty("os.name", "").startsWith("Windows");
    }

    public static long nowUs() {
        Instant now = Instant.now();
        return now.getEpochSecond() * 1_000_000L + now.getNano() / 1_000;
    }

    /** Junta um snapshot ao estado e publica o resultado. */
    public void apply(TickSnapshot snap) {
        if (failed) {
            return;
        }
        if (snap.getFull()) {
            entities.clear();
            world = null;
            synced = true;
        }
        if (!synced) {
            return; // delta antes do completo: o completo ainda vem
        }
        for (EntityState e : snap.getEntitiesList()) {
            String id = e.getRef().getId();
            if (!id.isEmpty()) {
                entities.merge(id, e, StateMemory::merge);
            }
        }
        snap.getRemovedList().forEach(entities::remove);
        if (snap.hasWorld()) {
            world = snap.getWorld();
        }
        publish(snap);
    }

    /** O jogo olhou de novo e nada mudou. */
    public void confirm(long capturedUs) {
        if (memory != null && synced) {
            LONG.setRelease(memory, 32L, capturedUs);
        }
    }

    /** A conexão caiu ou o mundo fechou: o estado não vale até o próximo completo. */
    public void close() {
        synced = false;
        if (memory != null) {
            LONG.setRelease(memory, 32L, 0L);
        }
    }

    private static EntityState merge(EntityState old, EntityState now) {
        boolean goals = now.getGoalsCount() == 0 && old.getGoalsCount() > 0;
        boolean parameters = old.getParametersCount() > 0;
        if (!goals && !parameters) {
            return now;
        }
        EntityState.Builder b = now.toBuilder();
        if (goals) {
            b.addAllGoals(old.getGoalsList());
        }
        if (parameters) {
            b.clearParameters().putAllParameters(old.getParametersMap()).putAllParameters(now.getParametersMap());
        }
        return b.build();
    }

    private void publish(TickSnapshot snap) {
        TickSnapshot.Builder b = TickSnapshot.newBuilder()
                .setSeq(snap.getSeq())
                .setGameTimeMs(snap.getGameTimeMs())
                .setFull(true)
                .addAllEntities(entities.values())
                .setSide(snap.getSide())
                .setCapturedUs(snap.getCapturedUs())
                .setCaptureCostUs(snap.getCaptureCostUs());
        if (world != null) {
            b.setWorld(world);
        }
        byte[] data = b.build().toByteArray();
        if (data.length > SLOT_SIZE) {
            disable("estado grande demais (" + entities.size() + " entidades)");
            return;
        }
        if (memory == null) {
            try {
                memory = open(name);
            } catch (Throwable t) {
                disable(t.toString());
                return;
            }
        }
        write(++seq, data, snap.getCapturedUs(), snap.getCaptureCostUs());
    }

    private void write(long n, byte[] data, long capturedUs, int costUs) {
        int i = (int) (n % SLOTS);
        long slot = HEADER + (long) i * SLOT_HEADER;
        LONG.setOpaque(memory, slot, 0L);
        VarHandle.fullFence(); // o 0 aparece antes de qualquer byte novo
        MemorySegment.copy(data, 0, memory, ValueLayout.JAVA_BYTE,
                HEADER + (long) SLOTS * SLOT_HEADER + (long) i * SLOT_SIZE, data.length);
        LONG.setOpaque(memory, slot + 8, capturedUs);
        LONG.setOpaque(memory, slot + 16, nowUs());
        INT.setOpaque(memory, slot + 24, data.length);
        INT.setOpaque(memory, slot + 28, costUs);
        LONG.setRelease(memory, slot, n);
        INT.setRelease(memory, 24L, i);
        LONG.setRelease(memory, 32L, capturedUs);
        LONG.setRelease(memory, 16L, n);
    }

    private void disable(String why) {
        close();
        failed = true;
        warn.accept("memória compartilhada do estado indisponível (" + why + "); segue só pelo bridge");
    }

    /** Cria o mapeamento. Vive até o jogo fechar: o Windows libera sozinho. */
    private static MemorySegment open(String name) throws Throwable {
        Linker linker = Linker.nativeLinker();
        SymbolLookup kernel = SymbolLookup.libraryLookup("kernel32", Arena.global());
        MemoryLayout captured = Linker.Option.captureStateLayout();
        VarHandle lastError = captured.varHandle(MemoryLayout.PathElement.groupElement("GetLastError"));
        Linker.Option withError = Linker.Option.captureCallState("GetLastError");
        MethodHandle create = linker.downcallHandle(kernel.findOrThrow("CreateFileMappingW"),
                FunctionDescriptor.of(ValueLayout.ADDRESS, ValueLayout.ADDRESS, ValueLayout.ADDRESS, ValueLayout.JAVA_INT,
                        ValueLayout.JAVA_INT, ValueLayout.JAVA_INT, ValueLayout.ADDRESS), withError);
        MethodHandle map = linker.downcallHandle(kernel.findOrThrow("MapViewOfFile"),
                FunctionDescriptor.of(ValueLayout.ADDRESS, ValueLayout.ADDRESS, ValueLayout.JAVA_INT, ValueLayout.JAVA_INT,
                        ValueLayout.JAVA_INT, ValueLayout.JAVA_LONG), withError);
        MethodHandle closeHandle = linker.downcallHandle(kernel.findOrThrow("CloseHandle"),
                FunctionDescriptor.of(ValueLayout.JAVA_INT, ValueLayout.ADDRESS));
        try (Arena arena = Arena.ofConfined()) {
            MemorySegment state = arena.allocate(captured);
            MemorySegment wide = arena.allocateFrom(name, java.nio.charset.StandardCharsets.UTF_16LE);
            MemorySegment handle = (MemorySegment) create.invokeExact(state, MemorySegment.ofAddress(-1L), MemorySegment.NULL,
                    PAGE_READWRITE, 0, (int) TOTAL, wide);
            int error = (int) lastError.get(state, 0L);
            if (handle.address() == 0) {
                throw new IllegalStateException("CreateFileMapping: erro " + error);
            }
            if (error == ERROR_ALREADY_EXISTS) {
                int ignored = (int) closeHandle.invokeExact(handle);
                throw new IllegalStateException("já existe outro com este nome");
            }
            MemorySegment view = (MemorySegment) map.invokeExact(state, handle, FILE_MAP_WRITE, 0, 0, TOTAL);
            if (view.address() == 0) {
                int code = (int) lastError.get(state, 0L);
                int ignored = (int) closeHandle.invokeExact(handle);
                throw new IllegalStateException("MapViewOfFile: erro " + code);
            }
            MemorySegment memory = view.reinterpret(TOTAL);
            INT.setOpaque(memory, 8L, SLOTS);
            INT.setOpaque(memory, 12L, SLOT_SIZE);
            INT.setOpaque(memory, 28L, (int) ProcessHandle.current().pid());
            INT.setOpaque(memory, 4L, LAYOUT);
            INT.setRelease(memory, 0L, MAGIC); // por último: antes disso ninguém confia no resto
            return memory;
        }
    }
}
