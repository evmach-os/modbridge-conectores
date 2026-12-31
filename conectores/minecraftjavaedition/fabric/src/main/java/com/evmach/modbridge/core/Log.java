package com.evmach.modbridge.core;

import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.ConcurrentMap;

import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

/** Logs do ModBridge via SLF4J (o Minecraft já traz), sempre com o prefixo "[ModBridge]". */
public final class Log {
    private static final Logger LOGGER = LoggerFactory.getLogger("modbridge");
    private static final String PREFIX = "[ModBridge] ";
    private static final ConcurrentMap<String, Long> LAST_RATE_LIMITED = new ConcurrentHashMap<>();

    private Log() {
    }

    public static void info(String message, Object... args) {
        LOGGER.info(PREFIX + message, args);
    }

    public static void warn(String message, Object... args) {
        LOGGER.warn(PREFIX + message, args);
    }

    public static void error(String message, Object... args) {
        LOGGER.error(PREFIX + message, args);
    }

    public static void debug(String message, Object... args) {
        LOGGER.debug(PREFIX + message, args);
    }

    public static boolean isDebugEnabled() {
        return LOGGER.isDebugEnabled();
    }

    /**
     * Registra um erro no máximo uma vez a cada {@code intervalMs} para a mesma chave
     * (evita inundar o log quando algo falha em todo tick).
     */
    public static void errorRateLimited(String key, long intervalMs, String message, Object... args) {
        long now = System.currentTimeMillis();
        Long last = LAST_RATE_LIMITED.get(key);
        if (last != null && now - last < intervalMs) {
            return;
        }
        LAST_RATE_LIMITED.put(key, now);
        LOGGER.error(PREFIX + message, args);
    }

    /** Igual a {@link #errorRateLimited}, mas em nível INFO. */
    public static void infoRateLimited(String key, long intervalMs, String message, Object... args) {
        long now = System.currentTimeMillis();
        Long last = LAST_RATE_LIMITED.get(key);
        if (last != null && now - last < intervalMs) {
            return;
        }
        LAST_RATE_LIMITED.put(key, now);
        LOGGER.info(PREFIX + message, args);
    }

    /** Igual a {@link #errorRateLimited}, mas em nível WARN. */
    public static void warnRateLimited(String key, long intervalMs, String message, Object... args) {
        long now = System.currentTimeMillis();
        Long last = LAST_RATE_LIMITED.get(key);
        if (last != null && now - last < intervalMs) {
            return;
        }
        LAST_RATE_LIMITED.put(key, now);
        LOGGER.warn(PREFIX + message, args);
    }
}
