package com.evmach.modbridge.link;

import java.io.BufferedInputStream;
import java.io.BufferedOutputStream;
import java.io.EOFException;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.ConnectException;
import java.net.Socket;
import java.net.SocketTimeoutException;
import java.util.List;
import java.util.concurrent.ConcurrentLinkedQueue;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicLong;
import java.util.function.Supplier;

import com.evmach.modbridge.core.Log;
import com.evmach.modbridge.protocol.v1.BridgeMessage;
import com.evmach.modbridge.protocol.v1.CapabilitiesUpdate;
import com.evmach.modbridge.protocol.v1.Capability;
import com.evmach.modbridge.protocol.v1.Command;
import com.evmach.modbridge.protocol.v1.CommandResult;
import com.evmach.modbridge.protocol.v1.Goodbye;
import com.evmach.modbridge.protocol.v1.Hello;
import com.evmach.modbridge.protocol.v1.HelloAck;
import com.evmach.modbridge.protocol.v1.LinkPing;
import com.evmach.modbridge.protocol.v1.LinkPong;
import com.evmach.modbridge.protocol.v1.ResultCode;
import com.evmach.modbridge.protocol.v1.ShimMessage;
import com.evmach.modbridge.protocol.v1.Side;
import com.evmach.modbridge.protocol.v1.TickSnapshot;

/**
 * Cliente genérico do Game Link (shim -> bridge), independente de loader e de lado.
 *
 * <ul>
 *   <li>Uma thread de conexão/leitura (daemon) conecta, manda o Hello, espera o HelloAck e então
 *       lê {@link BridgeMessage} em laço. LinkPing é respondido na hora, nesta thread
 *       (nunca passa pela thread do jogo).</li>
 *   <li>Uma thread de escrita (daemon, uma por conexão) esvazia a fila de saída
 *       ({@code writeDelimitedTo} + flush) e manda o próprio LinkPing quando fica ociosa.</li>
 *   <li>Comandos vão para uma fila thread-safe, consumida pela thread do jogo a cada tick.</li>
 *   <li>Reconexão automática com backoff 0,5 / 1 / 2 / 4 / 5 s (máximo), para sempre.</li>
 * </ul>
 *
 * Nenhum método público bloqueia: a thread do jogo só enfileira e consome filas.
 */
public final class GameLinkConnection {
    private static final long[] BACKOFF_MS = {500L, 1000L, 2000L, 4000L, 5000L};
    private static final int CONNECT_TIMEOUT_MS = 2000;
    private static final int HELLO_ACK_TIMEOUT_MS = 5000;
    private static final int DEFAULT_HEARTBEAT_MS = 1000;
    private static final int DEFAULT_LINK_TIMEOUT_MS = 5000;
    private static final int MAX_OUTBOUND = 8192;
    private static final int MAX_INBOUND = 4096;
    private static final int MAX_WRITE_BATCH = 256;
    private static final long DEFAULT_COMMAND_TIMEOUT_MS = 2000L;

    /** Comando recebido, com o instante de chegada e a geração (conexão) que o trouxe. */
    public record Received(Command command, long receivedNanos, long generation) {
        /** true se o comando já passou do timeout dele (o bridge já desistiu de esperar). */
        public boolean isExpired(long nowNanos) {
            long timeoutMs = command.getTimeoutMs() > 0 ? command.getTimeoutMs() : DEFAULT_COMMAND_TIMEOUT_MS;
            return nowNanos - receivedNanos > TimeUnit.MILLISECONDS.toNanos(timeoutMs);
        }
    }

    private enum Outcome { FAILED, REJECTED, SESSION_ENDED }

    private final Side side;
    private final String label;
    private final LinkAddress address;
    private final Supplier<Hello> helloFactory;

    private final ConcurrentLinkedQueue<Received> inbound = new ConcurrentLinkedQueue<>();
    private final AtomicInteger inboundSize = new AtomicInteger();
    private final LinkedBlockingQueue<ShimMessage> outbound = new LinkedBlockingQueue<>(MAX_OUTBOUND);
    private final Object writeLock = new Object();
    private final AtomicBoolean resync = new AtomicBoolean(true);
    private final AtomicLong snapshotSeq = new AtomicLong();
    private final AtomicLong pingNonce = new AtomicLong();
    private final AtomicLong generation = new AtomicLong();
    /** Muda a cada {@link #updateCapabilities}; detecta troca de capacidades durante o handshake. */
    private final AtomicLong capabilityVersion = new AtomicLong();

    /** Capacidades atuais do link (protocolo 1.1); null = as do Hello montado pela fábrica. */
    private volatile List<Capability> capabilityOverride;
    private volatile String capabilityReason = "";
    private volatile boolean running;
    private volatile boolean connected;
    private volatile String sessionId = "";
    private volatile String bridgeVersion = "";
    private volatile String lastError = "";
    private volatile String disconnectReason = "";
    private volatile int heartbeatMs = DEFAULT_HEARTBEAT_MS;
    private volatile int linkTimeoutMs = DEFAULT_LINK_TIMEOUT_MS;
    private volatile long lastWriteNanos;
    private volatile long connectedAtMillis;
    private volatile Socket socket;
    private volatile Thread ioThread;
    private volatile Thread writerThread;
    private volatile boolean downLogged;

    /**
     * @param side         lado declarado no Hello
     * @param label        nome curto para logs e threads ("server", "client")
     * @param address      endereço do bridge
     * @param helloFactory monta o Hello a cada tentativa de conexão (chamado na thread de rede)
     */
    public GameLinkConnection(Side side, String label, LinkAddress address, Supplier<Hello> helloFactory) {
        this.side = side;
        this.label = label;
        this.address = address;
        this.helloFactory = helloFactory;
    }

    // ------------------------------------------------------------------ ciclo de vida

    /** Inicia a thread de conexão (idempotente). Não bloqueia. */
    public synchronized void start() {
        if (running) {
            return;
        }
        running = true;
        Thread t = new Thread(this::runLoop, "ModBridge-" + label + "-link");
        t.setDaemon(true);
        ioThread = t;
        t.start();
        Log.info("link {} iniciado; conectando ao bridge em {}", label, address);
    }

    /**
     * Para o link: manda Goodbye (se conectado) pela thread de escrita, fecha o socket e encerra as
     * threads. Não bloqueia a thread chamadora.
     */
    public void stop(String reason) {
        synchronized (this) {
            if (!running) {
                return;
            }
            running = false;
        }
        disconnectReason = "parado: " + reason;
        Socket s = socket;
        if (connected && s != null) {
            ShimMessage bye = ShimMessage.newBuilder().setGoodbye(Goodbye.newBuilder().setReason(reason)).build();
            if (!outbound.offer(bye)) {
                closeQuietly(s);
            } else {
                // Rede de segurança: se o escritor não conseguir mandar o Goodbye, fecha mesmo assim.
                Thread closer = new Thread(() -> {
                    try {
                        Thread.sleep(1000L);
                    } catch (InterruptedException ignored) {
                        Thread.currentThread().interrupt();
                    }
                    closeQuietly(s);
                }, "ModBridge-" + label + "-closer");
                closer.setDaemon(true);
                closer.start();
            }
        } else {
            closeQuietly(s);
        }
        Thread t = ioThread;
        if (t != null) {
            t.interrupt();
        }
        Log.info("link {} parado ({})", label, reason);
    }

    /** Espera (no máximo {@code millis}) as threads terminarem. Usado só no desligamento da JVM. */
    public void awaitTermination(long millis) {
        long deadline = System.nanoTime() + TimeUnit.MILLISECONDS.toNanos(millis);
        joinQuietly(writerThread, deadline);
        joinQuietly(ioThread, deadline);
    }

    // ------------------------------------------------------------------ API da thread do jogo

    /** Próximo comando recebido, ou null. */
    public Received pollCommand() {
        Received r = inbound.poll();
        if (r != null) {
            inboundSize.decrementAndGet();
        }
        return r;
    }

    /** Envia o resultado de um comando (descarta se a conexão que trouxe o comando já caiu). */
    public void reply(Received received, CommandResult result) {
        if (!connected || received.generation() != generation.get()) {
            return;
        }
        enqueue(ShimMessage.newBuilder().setResult(result).build(), false);
    }

    /**
     * Envia um TickSnapshot montado para a conexão {@code gen}. Se a conexão mudou ou a fila encheu,
     * descarta e pede um snapshot completo no próximo tick.
     */
    public boolean sendSnapshot(TickSnapshot snapshot, long gen) {
        if (!connected || gen != generation.get()) {
            resync.set(true);
            return false;
        }
        if (!enqueue(ShimMessage.newBuilder().setSnapshot(snapshot).build(), true)) {
            resync.set(true);
            return false;
        }
        return true;
    }

    /**
     * Protocolo 1.1: troca as capacidades declaradas por este link (lista inteira). Se conectado,
     * manda {@code ShimMessage.capabilities} na hora; senão, as próximas conexões já declaram estas
     * capacidades no Hello. Seguro em qualquer thread; não bloqueia.
     */
    public void updateCapabilities(List<Capability> capabilities, String reason) {
        capabilityOverride = List.copyOf(capabilities);
        capabilityReason = reason == null ? "" : reason;
        capabilityVersion.incrementAndGet();
        if (connected) {
            enqueueCapabilities();
        }
    }

    /** Capacidades atuais definidas por {@link #updateCapabilities} (null = as do Hello). */
    public List<Capability> capabilities() {
        return capabilityOverride;
    }

    /** Lê e zera o pedido de snapshot completo (primeiro snapshot da conexão ou ResyncRequest). */
    public boolean takeResync() {
        return resync.getAndSet(false);
    }

    public void requestResync() {
        resync.set(true);
    }

    /** Número de sequência do próximo TickSnapshot desta conexão (começa em 1 a cada conexão). */
    public long nextSnapshotSeq() {
        return snapshotSeq.incrementAndGet();
    }

    /** Identifica a conexão atual; muda a cada reconexão. */
    public long generation() {
        return generation.get();
    }

    public boolean isConnected() {
        return connected;
    }

    public boolean isRunning() {
        return running;
    }

    public String sessionId() {
        return sessionId;
    }

    public Side side() {
        return side;
    }

    public String label() {
        return label;
    }

    public LinkAddress address() {
        return address;
    }

    /** Uma linha de status para logs e para o comando /modbridge status. */
    public String status() {
        if (!running) {
            return label + ": parado";
        }
        if (connected) {
            long secs = (System.currentTimeMillis() - connectedAtMillis) / 1000L;
            return label + ": conectado a " + address + " (sessão " + sessionId + ", bridge " + bridgeVersion
                    + ", há " + secs + " s, fila de saída " + outbound.size() + ")";
        }
        String err = lastError.isEmpty() ? "" : " — último erro: " + lastError;
        return label + ": desconectado, tentando " + address + err;
    }

    // ------------------------------------------------------------------ thread de conexão / leitura

    private void runLoop() {
        int failures = 0;
        while (running) {
            Outcome outcome = connectOnce();
            if (!running) {
                break;
            }
            if (outcome == Outcome.SESSION_ENDED) {
                failures = 0;
            }
            long delay = BACKOFF_MS[Math.min(failures, BACKOFF_MS.length - 1)];
            failures++;
            try {
                Thread.sleep(delay);
            } catch (InterruptedException e) {
                if (!running) {
                    break;
                }
            }
        }
        Log.debug("thread do link {} terminou", label);
    }

    private Outcome connectOnce() {
        Socket s = new Socket();
        socket = s;
        boolean accepted = false;
        try {
            s.setTcpNoDelay(true);
            s.setKeepAlive(true);
            s.connect(address.toSocketAddress(), CONNECT_TIMEOUT_MS);
            if (!running) {
                return Outcome.FAILED;
            }
            InputStream in = new BufferedInputStream(s.getInputStream(), 1 << 16);
            OutputStream out = new BufferedOutputStream(s.getOutputStream(), 1 << 16);

            long capsVersionAtHello = capabilityVersion.get();
            Hello helloBody = helloFactory.get();
            List<Capability> override = capabilityOverride;
            if (override != null) {
                helloBody = helloBody.toBuilder().clearCapabilities().addAllCapabilities(override).build();
            }
            ShimMessage hello = ShimMessage.newBuilder().setHello(helloBody).build();
            writeDirect(out, hello);

            s.setSoTimeout(HELLO_ACK_TIMEOUT_MS);
            BridgeMessage first = BridgeMessage.parseDelimitedFrom(in);
            if (first == null) {
                throw new EOFException("conexão fechada antes do HelloAck");
            }
            if (first.getMsgCase() != BridgeMessage.MsgCase.HELLO_ACK) {
                throw new IOException("esperava HelloAck, recebeu " + first.getMsgCase());
            }
            HelloAck ack = first.getHelloAck();
            if (!ack.getAccepted()) {
                lastError = "rejeitado pelo bridge: " + ack.getReason();
                Log.warn("link {} rejeitado pelo bridge em {}: {} (nova tentativa mais tarde)", label, address,
                        ack.getReason());
                return Outcome.REJECTED;
            }

            accepted = true;
            heartbeatMs = ack.getHeartbeatIntervalMs() > 0 ? ack.getHeartbeatIntervalMs() : DEFAULT_HEARTBEAT_MS;
            linkTimeoutMs = ack.getLinkTimeoutMs() > 0 ? ack.getLinkTimeoutMs() : DEFAULT_LINK_TIMEOUT_MS;
            long gen = generation.incrementAndGet();
            outbound.clear();
            clearInbound();
            snapshotSeq.set(0L);
            resync.set(true);
            sessionId = ack.getSessionId();
            bridgeVersion = ack.getBridgeVersion();
            lastError = "";
            disconnectReason = "";
            downLogged = false;
            connectedAtMillis = System.currentTimeMillis();
            lastWriteNanos = System.nanoTime();
            connected = true;
            Log.info("link {} conectado a {} (sessão {}, bridge {}, protocolo {}.{}, heartbeat {} ms, timeout {} ms)",
                    label, address, sessionId, bridgeVersion, ack.getProtocolVersion().getMajor(),
                    ack.getProtocolVersion().getMinor(), heartbeatMs, linkTimeoutMs);
            if (capabilityVersion.get() != capsVersionAtHello) {
                // As capacidades mudaram entre o Hello e o HelloAck: manda a lista atual.
                enqueueCapabilities();
            }

            Thread writer = new Thread(() -> writeLoop(s, out, gen), "ModBridge-" + label + "-writer");
            writer.setDaemon(true);
            writerThread = writer;
            writer.start();

            s.setSoTimeout(linkTimeoutMs);
            readLoop(in, out, gen);
            return Outcome.SESSION_ENDED;
        } catch (SocketTimeoutException e) {
            noteFailure(accepted, accepted
                    ? "nenhuma mensagem do bridge em " + linkTimeoutMs + " ms (link timeout)"
                    : "timeout esperando o HelloAck");
            return accepted ? Outcome.SESSION_ENDED : Outcome.FAILED;
        } catch (IOException | RuntimeException e) {
            noteFailure(accepted, describe(e));
            return accepted ? Outcome.SESSION_ENDED : Outcome.FAILED;
        } finally {
            boolean wasConnected = connected;
            connected = false;
            sessionId = "";
            closeQuietly(s);
            Thread w = writerThread;
            writerThread = null;
            if (w != null) {
                w.interrupt();
            }
            clearInbound();
            if (wasConnected) {
                String reason = disconnectReason.isEmpty() ? lastError : disconnectReason;
                Log.info("link {} desconectado: {}", label, reason);
            }
        }
    }

    private void readLoop(InputStream in, OutputStream out, long gen) throws IOException {
        while (true) {
            BridgeMessage msg = BridgeMessage.parseDelimitedFrom(in);
            if (msg == null) {
                if (disconnectReason.isEmpty()) {
                    disconnectReason = "conexão fechada pelo bridge";
                }
                return;
            }
            switch (msg.getMsgCase()) {
                case PING: {
                    LinkPing ping = msg.getPing();
                    writeDirect(out, ShimMessage.newBuilder()
                            .setPong(LinkPong.newBuilder().setNonce(ping.getNonce()).setSentUs(ping.getSentUs()))
                            .build());
                    break;
                }
                case COMMAND: {
                    Command command = msg.getCommand();
                    if (inboundSize.get() >= MAX_INBOUND) {
                        enqueue(ShimMessage.newBuilder().setResult(CommandResult.newBuilder()
                                .setRequestId(command.getRequestId())
                                .setCode(ResultCode.RESULT_CODE_UNAVAILABLE)
                                .setMessage("fila de comandos do shim cheia")).build(), false);
                    } else {
                        inbound.add(new Received(command, System.nanoTime(), gen));
                        inboundSize.incrementAndGet();
                    }
                    break;
                }
                case RESYNC:
                    resync.set(true);
                    break;
                case GOODBYE:
                    disconnectReason = "Goodbye do bridge: " + msg.getGoodbye().getReason();
                    return;
                case PONG:
                case HELLO_ACK:
                case MSG_NOT_SET:
                default:
                    break;
            }
        }
    }

    // ------------------------------------------------------------------ thread de escrita

    private void writeLoop(Socket s, OutputStream out, long gen) {
        try {
            while (!Thread.currentThread().isInterrupted() && generation.get() == gen) {
                int hb = heartbeatMs;
                ShimMessage first = outbound.poll(Math.max(50L, hb / 2L), TimeUnit.MILLISECONDS);
                if (first == null) {
                    if (System.nanoTime() - lastWriteNanos >= TimeUnit.MILLISECONDS.toNanos(hb)) {
                        writeDirect(out, ShimMessage.newBuilder().setPing(LinkPing.newBuilder()
                                .setNonce(pingNonce.incrementAndGet())
                                .setSentUs(System.currentTimeMillis() * 1000L)).build());
                    }
                    continue;
                }
                boolean goodbye = false;
                synchronized (writeLock) {
                    ShimMessage m = first;
                    int batch = 0;
                    while (m != null) {
                        m.writeDelimitedTo(out);
                        if (m.getMsgCase() == ShimMessage.MsgCase.GOODBYE) {
                            goodbye = true;
                            break;
                        }
                        if (++batch >= MAX_WRITE_BATCH) {
                            break;
                        }
                        m = outbound.poll();
                    }
                    out.flush();
                    lastWriteNanos = System.nanoTime();
                }
                if (goodbye) {
                    closeQuietly(s);
                    return;
                }
            }
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        } catch (IOException e) {
            // Falha de escrita derruba a conexão; a thread de leitura percebe e reconecta.
            if (generation.get() == gen) {
                lastError = describe(e);
                closeQuietly(s);
            }
        }
    }

    // ------------------------------------------------------------------ utilitários

    private void writeDirect(OutputStream out, ShimMessage msg) throws IOException {
        synchronized (writeLock) {
            msg.writeDelimitedTo(out);
            out.flush();
            lastWriteNanos = System.nanoTime();
        }
    }

    private void enqueueCapabilities() {
        List<Capability> caps = capabilityOverride;
        if (caps == null) {
            return;
        }
        enqueue(ShimMessage.newBuilder()
                .setCapabilities(CapabilitiesUpdate.newBuilder()
                        .addAllCapabilities(caps)
                        .setReason(capabilityReason))
                .build(), false);
    }

    private boolean enqueue(ShimMessage msg, boolean droppable) {
        if (outbound.offer(msg)) {
            return true;
        }
        if (droppable) {
            Log.warnRateLimited("outbound-full-" + label, 10_000L,
                    "fila de saída do link {} cheia; snapshot descartado (o próximo será completo)", label);
        } else {
            Log.warnRateLimited("outbound-full-result-" + label, 10_000L,
                    "fila de saída do link {} cheia; resultado de comando descartado", label);
        }
        return false;
    }

    private void clearInbound() {
        while (inbound.poll() != null) {
            inboundSize.decrementAndGet();
        }
        inboundSize.set(0);
    }

    private void noteFailure(boolean wasAccepted, String reason) {
        if (!running) {
            return;
        }
        lastError = reason;
        if (wasAccepted) {
            if (disconnectReason.isEmpty()) {
                disconnectReason = reason;
            }
            return;
        }
        if (!downLogged) {
            downLogged = true;
            Log.info("bridge indisponível em {} ({}); o link {} continua tentando em segundo plano",
                    address, reason, label);
        } else {
            Log.debug("link {}: tentativa falhou: {}", label, reason);
        }
    }

    private static String describe(Throwable e) {
        if (e instanceof ConnectException) {
            return "conexão recusada";
        }
        String msg = e.getMessage();
        return e.getClass().getSimpleName() + (msg == null ? "" : ": " + msg);
    }

    private static void closeQuietly(Socket s) {
        if (s == null) {
            return;
        }
        try {
            s.close();
        } catch (IOException ignored) {
            // nada a fazer
        }
    }

    private static void joinQuietly(Thread t, long deadlineNanos) {
        if (t == null || t == Thread.currentThread()) {
            return;
        }
        long remaining = TimeUnit.NANOSECONDS.toMillis(deadlineNanos - System.nanoTime());
        if (remaining <= 0) {
            return;
        }
        try {
            t.join(remaining);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        }
    }
}
