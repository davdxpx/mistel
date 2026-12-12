package io.github.davdxpx.mistel.pnk;

import java.math.BigInteger;
import java.util.Arrays;
import java.util.Map;
import java.util.Objects;

/**
 * Target location for a typed patch operation, raw code cut, or named anchor. Either an unsigned
 * 64-bit module offset or a byte pattern with a signed relative offset and optional section.
 * Immutable.
 */
public final class PatchSite {

    public enum Kind {
        OFFSET,
        PATTERN
    }

    private static final BigInteger MAX_U64 = new BigInteger("FFFFFFFFFFFFFFFF", 16);
    private static final BigInteger MIN_I64 = BigInteger.valueOf(Long.MIN_VALUE);
    private static final BigInteger MAX_I64 = BigInteger.valueOf(Long.MAX_VALUE);

    private final Kind kind;
    private final long offset;
    private final int[] pattern;
    private final String section;

    private PatchSite(Kind kind, long offset, int[] pattern, String section) {
        this.kind = kind;
        this.offset = offset;
        this.pattern = pattern;
        this.section = section;
    }

    public static PatchSite ofOffset(long unsignedOffset) {
        return new PatchSite(Kind.OFFSET, unsignedOffset, null, null);
    }

    public static PatchSite ofPattern(int[] pattern, long relativeOffset, String section) {
        return new PatchSite(Kind.PATTERN, relativeOffset, pattern.clone(), section);
    }

    @SuppressWarnings("unchecked")
    static PatchSite parse(Object val, String scope) throws PnkException {
        BigInteger num = parseInteger(val);
        if (num != null) {
            if (num.signum() < 0 || num.compareTo(MAX_U64) > 0) {
                throw new PnkException("schema:" + scope + ".site",
                        "site offset must be an unsigned 64-bit integer");
            }
            return ofOffset(num.longValue());
        }
        if (!(val instanceof Map)) {
            throw new PnkException("schema:" + scope + ".site",
                    "site must be an integer/hex offset or a pattern table");
        }
        Map<String, Object> tbl = (Map<String, Object>) val;
        if (!tbl.containsKey("find")) {
            throw new PnkException("schema:" + scope + ".site.find", "pattern site requires `find`");
        }
        int[] pattern = parsePattern(tbl.get("find"));
        if (pattern == null) {
            throw new PnkException("schema:" + scope + ".site.find", "invalid byte pattern in site.find");
        }
        long relOffset = 0L;
        if (tbl.containsKey("offset")) {
            BigInteger offNum = parseInteger(tbl.get("offset"));
            if (offNum == null || offNum.compareTo(MIN_I64) < 0 || offNum.compareTo(MAX_I64) > 0) {
                throw new PnkException("schema:" + scope + ".site.offset", "site.offset must fit in i64");
            }
            relOffset = offNum.longValue();
        }
        String section = PnkUtf8.optStr(tbl, "section", scope + ".site");
        if (section != null && !"code".equals(section) && !"rodata".equals(section) && !"data".equals(section)) {
            throw new PnkException("schema:" + scope + ".site.section", "unknown site section: " + section);
        }
        return ofPattern(pattern, relOffset, section);
    }

    static BigInteger parseInteger(Object val) {
        if (val instanceof Long) {
            return BigInteger.valueOf(((Long) val).longValue());
        }
        if (val instanceof String) {
            String s = (String) val;
            if (!s.startsWith("0x")) {
                return null;
            }
            String digits = s.substring(2);
            if (!PnkUtf8.isHex(digits, 1, 16, false)) {
                return null;
            }
            return new BigInteger(digits, 16);
        }
        return null;
    }

    static int[] parsePattern(Object val) {
        if (!(val instanceof String)) {
            return null;
        }
        String s = (String) val;
        int len = s.length();
        if (len == 0 || (len + 1) % 3 != 0) {
            return null;
        }
        int count = (len + 1) / 3;
        if (count < 4) {
            return null;
        }
        int[] out = new int[count];
        for (int i = 0; i < count; i++) {
            int at = i * 3;
            if (at + 2 < len && s.charAt(at + 2) != ' ') {
                return null;
            }
            char c0 = s.charAt(at);
            char c1 = s.charAt(at + 1);
            if (c0 == '?' && c1 == '?') {
                out[i] = -1;
            } else {
                int hi = hexDigit(c0);
                int lo = hexDigit(c1);
                if (hi < 0 || lo < 0) {
                    return null;
                }
                out[i] = (hi << 4) | lo;
            }
        }
        if (out[0] < 0 || out[count - 1] < 0) {
            return null;
        }
        return out;
    }

    static byte[] parseHexBytes(String s) {
        if (s == null || s.isEmpty()) {
            return null;
        }
        if (s.indexOf(' ') >= 0) {
            int len = s.length();
            if ((len + 1) % 3 != 0) {
                return null;
            }
            int count = (len + 1) / 3;
            byte[] out = new byte[count];
            for (int i = 0; i < count; i++) {
                int at = i * 3;
                if (at + 2 < len && s.charAt(at + 2) != ' ') {
                    return null;
                }
                int hi = hexDigit(s.charAt(at));
                int lo = hexDigit(s.charAt(at + 1));
                if (hi < 0 || lo < 0) {
                    return null;
                }
                out[i] = (byte) ((hi << 4) | lo);
            }
            return out;
        }
        if ((s.length() & 1) != 0) {
            return null;
        }
        int count = s.length() / 2;
        byte[] out = new byte[count];
        for (int i = 0; i < count; i++) {
            int hi = hexDigit(s.charAt(i * 2));
            int lo = hexDigit(s.charAt(i * 2 + 1));
            if (hi < 0 || lo < 0) {
                return null;
            }
            out[i] = (byte) ((hi << 4) | lo);
        }
        return out;
    }

    private static int hexDigit(char c) {
        if (c >= '0' && c <= '9') {
            return c - '0';
        }
        if (c >= 'a' && c <= 'f') {
            return c - 'a' + 10;
        }
        if (c >= 'A' && c <= 'F') {
            return c - 'A' + 10;
        }
        return -1;
    }

    public Kind kind() {
        return kind;
    }

    public long offset() {
        return offset;
    }

    public int[] pattern() {
        return pattern == null ? null : pattern.clone();
    }

    public String section() {
        return section;
    }

    @Override
    public boolean equals(Object o) {
        if (this == o) {
            return true;
        }
        if (!(o instanceof PatchSite)) {
            return false;
        }
        PatchSite that = (PatchSite) o;
        return kind == that.kind
                && offset == that.offset
                && Arrays.equals(pattern, that.pattern)
                && Objects.equals(section, that.section);
    }

    @Override
    public int hashCode() {
        int result = Objects.hash(kind, offset, section);
        return 31 * result + Arrays.hashCode(pattern);
    }
}
