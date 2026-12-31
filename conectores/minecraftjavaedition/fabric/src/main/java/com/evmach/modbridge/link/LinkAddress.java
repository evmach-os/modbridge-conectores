package com.evmach.modbridge.link;

import java.net.InetSocketAddress;

import com.evmach.modbridge.core.Log;

/**
 * Endereço do Game Link. Padrão {@code 127.0.0.1:47800}; override pela propriedade de sistema
 * {@code modbridge.gamelink} ou pela variável de ambiente {@code MODBRIDGE_GAMELINK}
 * (formatos aceitos: {@code host:porta}, {@code tcp://host:porta}, {@code [::1]:porta}).
 */
public record LinkAddress(String host, int port) {
    public static final String DEFAULT_HOST = "127.0.0.1";
    public static final int DEFAULT_PORT = 47800;
    public static final String PROPERTY = "modbridge.gamelink";
    public static final String ENV = "MODBRIDGE_GAMELINK";

    public static LinkAddress resolve() {
        String raw = System.getProperty(PROPERTY);
        String source = "-D" + PROPERTY;
        if (raw == null || raw.isBlank()) {
            raw = System.getenv(ENV);
            source = ENV;
        }
        if (raw == null || raw.isBlank()) {
            return new LinkAddress(DEFAULT_HOST, DEFAULT_PORT);
        }
        LinkAddress parsed = parse(raw.trim());
        if (parsed == null) {
            Log.warn("endereço do Game Link inválido em {}: '{}'; usando {}:{}", source, raw, DEFAULT_HOST, DEFAULT_PORT);
            return new LinkAddress(DEFAULT_HOST, DEFAULT_PORT);
        }
        return parsed;
    }

    /** Interpreta "host:porta", "tcp://host:porta", ":porta" ou só "porta". Retorna null se inválido. */
    public static LinkAddress parse(String text) {
        String s = text;
        int scheme = s.indexOf("://");
        if (scheme >= 0) {
            s = s.substring(scheme + 3);
        }
        while (s.endsWith("/")) {
            s = s.substring(0, s.length() - 1);
        }
        if (s.isEmpty()) {
            return null;
        }
        String host;
        String portText;
        if (s.startsWith("[")) {
            int close = s.indexOf(']');
            if (close < 0) {
                return null;
            }
            host = s.substring(1, close);
            portText = close + 1 < s.length() && s.charAt(close + 1) == ':' ? s.substring(close + 2) : "";
        } else {
            int colon = s.lastIndexOf(':');
            if (colon < 0) {
                // Só a porta, ou só o host.
                if (s.chars().allMatch(Character::isDigit)) {
                    host = DEFAULT_HOST;
                    portText = s;
                } else {
                    host = s;
                    portText = "";
                }
            } else {
                host = s.substring(0, colon);
                portText = s.substring(colon + 1);
            }
        }
        if (host.isEmpty()) {
            host = DEFAULT_HOST;
        }
        int port = DEFAULT_PORT;
        if (!portText.isEmpty()) {
            try {
                port = Integer.parseInt(portText);
            } catch (NumberFormatException e) {
                return null;
            }
        }
        if (port <= 0 || port > 65535) {
            return null;
        }
        return new LinkAddress(host, port);
    }

    public InetSocketAddress toSocketAddress() {
        return new InetSocketAddress(host, port);
    }

    @Override
    public String toString() {
        return host.indexOf(':') >= 0 ? "[" + host + "]:" + port : host + ":" + port;
    }
}
