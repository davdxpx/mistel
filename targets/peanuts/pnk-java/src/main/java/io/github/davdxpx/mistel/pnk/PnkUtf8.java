package io.github.davdxpx.mistel.pnk;

import io.github.davdxpx.mistel.pnk.toml.Toml;
import io.github.davdxpx.mistel.pnk.toml.TomlDateTime;
import io.github.davdxpx.mistel.pnk.toml.TomlException;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.ArrayList;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;

/**
 * Strict UTF-8 (RFC 3629), LF-only decoding, SHA-256 helpers, and TOML 1.0 schema helpers for
 * pnk/1 documents.
 */
final class PnkUtf8 {

    static final int MAX_TOML_DEPTH = 128;

    private static final char[] HEX_LOWER = "0123456789abcdef".toCharArray();

    private PnkUtf8() {
    }

    /**
     * Checks RFC 3629 UTF-8 validity (rejects overlong encodings, surrogates, and values above
     * U+10FFFF). Returns null when valid, or an error description.
     */
    static String checkUtf8(byte[] data) {
        int i = 0;
        while (i < data.length) {
            int b = data[i] & 0xFF;
            if (b < 0x80) {
                i++;
                continue;
            }
            int need;
            int low = 0x80;
            int high = 0xBF;
            if (b >= 0xC2 && b <= 0xDF) {
                need = 1;
            } else if (b >= 0xE0 && b <= 0xEF) {
                need = 2;
                if (b == 0xE0) {
                    low = 0xA0;
                } else if (b == 0xED) {
                    high = 0x9F;
                }
            } else if (b >= 0xF0 && b <= 0xF4) {
                need = 3;
                if (b == 0xF0) {
                    low = 0x90;
                } else if (b == 0xF4) {
                    high = 0x8F;
                }
            } else {
                return "invalid start byte at byte " + i;
            }
            for (int k = 1; k <= need; k++) {
                if (i + k >= data.length) {
                    return "unexpected end of data at byte " + i;
                }
                int c = data[i + k] & 0xFF;
                int lo = k == 1 ? low : 0x80;
                int hi = k == 1 ? high : 0xBF;
                if (c < lo || c > hi) {
                    return "invalid continuation byte at byte " + i;
                }
            }
            i += need + 1;
        }
        return null;
    }

    /** Decodes UTF-8 without BOM and with LF-only line endings. */
    static String decodeStrict(byte[] data, String context) throws PnkException {
        if (data.length >= 3 && (data[0] & 0xFF) == 0xEF && (data[1] & 0xFF) == 0xBB && (data[2] & 0xFF) == 0xBF) {
            throw new PnkException("encoding", context + ": file starts with a UTF-8 byte order mark");
        }
        String problem = checkUtf8(data);
        if (problem != null) {
            throw new PnkException("encoding", context + ": invalid UTF-8 (" + problem + ")");
        }
        String text = new String(data, StandardCharsets.UTF_8);
        if (text.indexOf('\r') >= 0) {
            throw new PnkException("encoding", context + ": contains CR characters; line endings must be LF only");
        }
        return text;
    }

    /** Parses a strict pnk/1 TOML document and checks that format is the first key. */
    static Map<String, Object> parseStrictToml(byte[] data, String expectedFormat, String context)
            throws PnkException {
        if (data.length > PnkArchive.MAX_TOML_BYTES) {
            throw new PnkException("size",
                    context + ": exceeds " + PnkArchive.MAX_TOML_BYTES + " byte TOML limit");
        }
        String text = decodeStrict(data, context);
        return parseStrictTomlText(text, expectedFormat, context);
    }

    /** Parses strict TOML text and checks depth, absence of date-time values, and leading format key. */
    static Map<String, Object> parseStrictTomlText(String text, String expectedFormat, String context)
            throws PnkException {
        if (text.indexOf('\r') >= 0) {
            throw new PnkException("encoding", context + ": contains CR characters; line endings must be LF only");
        }
        if (!text.isEmpty() && text.charAt(0) == '\uFEFF') {
            throw new PnkException("encoding", context + ": file starts with a UTF-8 byte order mark");
        }
        Map<String, Object> doc;
        try {
            doc = Toml.parse(text);
        } catch (TomlException e) {
            throw new PnkException("toml", context + ": " + e.getMessage());
        }
        checkDepthAndDates(doc, 0, context);
        if (doc.isEmpty() || !"format".equals(doc.keySet().iterator().next())
                || !expectedFormat.equals(doc.get("format"))) {
            throw new PnkException("format",
                    context + ": `format = \"" + expectedFormat + "\"` must be the first key");
        }
        return doc;
    }

    private static void checkDepthAndDates(Object value, int depth, String context) throws PnkException {
        if (depth > MAX_TOML_DEPTH) {
            throw new PnkException("toml", context + ": nesting exceeds " + MAX_TOML_DEPTH + " levels");
        }
        if (value instanceof TomlDateTime) {
            throw new PnkException("toml", context + ": TOML date-time values are not allowed");
        }
        if (value instanceof Map) {
            for (Object child : ((Map<?, ?>) value).values()) {
                checkDepthAndDates(child, depth + 1, context);
            }
        } else if (value instanceof List) {
            for (Object child : (List<?>) value) {
                checkDepthAndDates(child, depth + 1, context);
            }
        }
    }

    /** Deep-freezes parsed TOML maps and lists into unmodifiable views. */
    static Object freezeToml(Object value) {
        if (value instanceof Map) {
            Map<String, Object> out = new LinkedHashMap<>();
            for (Map.Entry<?, ?> entry : ((Map<?, ?>) value).entrySet()) {
                out.put(String.valueOf(entry.getKey()), freezeToml(entry.getValue()));
            }
            return Collections.unmodifiableMap(out);
        }
        if (value instanceof List) {
            List<Object> out = new ArrayList<>();
            for (Object item : (List<?>) value) {
                out.add(freezeToml(item));
            }
            return Collections.unmodifiableList(out);
        }
        return value;
    }

    /** Computes raw 32-byte SHA-256. */
    static byte[] sha256(byte[] data) {
        try {
            return MessageDigest.getInstance("SHA-256").digest(data);
        } catch (NoSuchAlgorithmException e) {
            throw new IllegalStateException("SHA-256 is not available", e);
        }
    }

    /** Computes 64-character lower-case hexadecimal SHA-256. */
    static String sha256Hex(byte[] data) {
        return toLowerHex(sha256(data));
    }

    /** Converts bytes to lower-case ASCII hexadecimal. */
    static String toLowerHex(byte[] bytes) {
        char[] out = new char[bytes.length * 2];
        for (int i = 0; i < bytes.length; i++) {
            int v = bytes[i] & 0xFF;
            out[2 * i] = HEX_LOWER[v >>> 4];
            out[2 * i + 1] = HEX_LOWER[v & 0x0F];
        }
        return new String(out);
    }

    /** Compares two strings by unsigned UTF-8 byte order (matching Rust's str::as_bytes().cmp). */
    static int compareUtf8Bytes(String a, String b) {
        byte[] ba = a.getBytes(StandardCharsets.UTF_8);
        byte[] bb = b.getBytes(StandardCharsets.UTF_8);
        int len = Math.min(ba.length, bb.length);
        for (int i = 0; i < len; i++) {
            int cmp = Integer.compare(ba[i] & 0xFF, bb[i] & 0xFF);
            if (cmp != 0) {
                return cmp;
            }
        }
        return Integer.compare(ba.length, bb.length);
    }

    static boolean isHex(String s, int minLen, int maxLen, boolean lowerOnly) {
        if (s == null || s.length() < minLen || s.length() > maxLen) {
            return false;
        }
        for (int i = 0; i < s.length(); i++) {
            char c = s.charAt(i);
            boolean ok = (c >= '0' && c <= '9') || (c >= 'a' && c <= 'f')
                    || (!lowerOnly && c >= 'A' && c <= 'F');
            if (!ok) {
                return false;
            }
        }
        return true;
    }

    static String lowerAscii(String s) {
        return s.toLowerCase(Locale.ROOT);
    }

    static String reqStr(Map<String, Object> table, String key, String scope) throws PnkException {
        Object v = table.get(key);
        if (v instanceof String && !((String) v).isEmpty()) {
            return (String) v;
        }
        throw new PnkException("schema:" + scope + "." + key, scope + "." + key + " must be a non-empty string");
    }

    static String optStr(Map<String, Object> table, String key, String scope) throws PnkException {
        if (!table.containsKey(key)) {
            return null;
        }
        Object v = table.get(key);
        if (v instanceof String) {
            return (String) v;
        }
        throw new PnkException("schema:" + scope + "." + key, scope + "." + key + " must be a string");
    }

    @SuppressWarnings("unchecked")
    static Map<String, Object> reqTable(Map<String, Object> table, String key, String scope) throws PnkException {
        Object v = table.get(key);
        if (v instanceof Map) {
            return (Map<String, Object>) v;
        }
        throw new PnkException("schema:" + scope + "." + key, scope + "." + key + " must be a table");
    }

    @SuppressWarnings("unchecked")
    static Map<String, Object> optTable(Map<String, Object> table, String key, String scope) throws PnkException {
        if (!table.containsKey(key)) {
            return null;
        }
        Object v = table.get(key);
        if (v instanceof Map) {
            return (Map<String, Object>) v;
        }
        throw new PnkException("schema:" + scope + "." + key, scope + "." + key + " must be a table");
    }

    static boolean optBool(Map<String, Object> table, String key, boolean defaultValue, String scope)
            throws PnkException {
        if (!table.containsKey(key)) {
            return defaultValue;
        }
        Object v = table.get(key);
        if (v instanceof Boolean) {
            return ((Boolean) v).booleanValue();
        }
        throw new PnkException("schema:" + scope + "." + key, scope + "." + key + " must be a boolean");
    }

    static Long optPosU32(Map<String, Object> table, String key, String scope) throws PnkException {
        if (!table.containsKey(key)) {
            return null;
        }
        Object v = table.get(key);
        if (v instanceof Long) {
            long n = ((Long) v).longValue();
            if (n >= 1L && n <= 0xFFFFFFFFL) {
                return Long.valueOf(n);
            }
        }
        throw new PnkException("schema:" + scope + "." + key,
                scope + "." + key + " must be a positive 32-bit integer");
    }

    static long reqPosU32(Map<String, Object> table, String key, String scope) throws PnkException {
        Long out = optPosU32(table, key, scope);
        if (out != null) {
            return out.longValue();
        }
        throw new PnkException("schema:" + scope + "." + key,
                scope + "." + key + " must be a positive 32-bit integer");
    }

    static Long optNonNegU32(Map<String, Object> table, String key, String scope) throws PnkException {
        if (!table.containsKey(key)) {
            return null;
        }
        Object v = table.get(key);
        if (v instanceof Long) {
            long n = ((Long) v).longValue();
            if (n >= 0L && n <= 0xFFFFFFFFL) {
                return Long.valueOf(n);
            }
        }
        throw new PnkException("schema:" + scope + "." + key,
                scope + "." + key + " must be a non-negative 32-bit integer");
    }

    static Long optNonNegLong(Map<String, Object> table, String key, String scope) throws PnkException {
        if (!table.containsKey(key)) {
            return null;
        }
        Object v = table.get(key);
        if (v instanceof Long && ((Long) v).longValue() >= 0L) {
            return (Long) v;
        }
        throw new PnkException("schema:" + scope + "." + key,
                scope + "." + key + " must be a non-negative integer");
    }

    static List<String> optStrList(Map<String, Object> table, String key, String scope) throws PnkException {
        if (!table.containsKey(key)) {
            return Collections.emptyList();
        }
        Object v = table.get(key);
        if (!(v instanceof List)) {
            throw new PnkException("schema:" + scope + "." + key, scope + "." + key + " must be an array of strings");
        }
        List<?> raw = (List<?>) v;
        List<String> out = new ArrayList<>(raw.size());
        for (Object item : raw) {
            if (!(item instanceof String)) {
                throw new PnkException("schema:" + scope + "." + key,
                        scope + "." + key + " must be an array of strings");
            }
            out.add((String) item);
        }
        return Collections.unmodifiableList(out);
    }

    static Double optNonNegFiniteDouble(Map<String, Object> table, String key, String scope)
            throws PnkException {
        Double d = optFiniteDouble(table, key, scope);
        if (d != null && d.doubleValue() < 0.0) {
            throw new PnkException("schema:" + scope + "." + key,
                    scope + "." + key + " must be a non-negative finite number");
        }
        return d;
    }

    static Double optFiniteDouble(Map<String, Object> table, String key, String scope) throws PnkException {
        if (!table.containsKey(key)) {
            return null;
        }
        Object v = table.get(key);
        if (v instanceof Long) {
            return Double.valueOf(((Long) v).doubleValue());
        }
        if (v instanceof Double) {
            double d = ((Double) v).doubleValue();
            if (Double.isFinite(d)) {
                return Double.valueOf(d);
            }
        }
        throw new PnkException("schema:" + scope + "." + key, scope + "." + key + " must be a finite number");
    }
}
