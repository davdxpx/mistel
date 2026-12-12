package io.github.davdxpx.mistel.pnk;

import java.io.ByteArrayOutputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.Comparator;
import java.util.List;
import java.util.zip.CRC32;
import java.util.zip.DataFormatException;
import java.util.zip.Inflater;

/**
 * Strict untrusted in-memory ZIP reader for .pnk archives.
 *
 * <p>Parses the central directory, rejects multi-disk archives, extraction versions above 6.3,
 * overlapping entry byte ranges, unsupported compression methods, encryption/patched flags,
 * local/central header mismatches, and CRC-32 mismatches.
 */
final class PnkZip {

    static final class Entry {
        String name;
        int flags;
        int method;
        long crc;
        long compressedSize;
        long size;
        long headerOffset;
        long endOffset;

        boolean readable() {
            return (method == 0 || method == 8) && (flags & 0x61) == 0;
        }
    }

    private static final int END_SIZE = 22;
    private static final int END64_SIZE = 56;
    private static final int LOCATOR_SIZE = 20;
    private static final int CENTRAL_SIZE = 46;
    private static final int LOCAL_SIZE = 30;
    private static final int MAX_COMMENT = 0xFFFF;
    private static final int MAX_EXTRACT_VERSION = 63;

    private static final String CP437_HIGH =
            "\u00C7\u00FC\u00E9\u00E2\u00E4\u00E0\u00E5\u00E7\u00EA\u00EB\u00E8\u00EF\u00EE\u00EC\u00C4\u00C5"
            + "\u00C9\u00E6\u00C6\u00F4\u00F6\u00F2\u00FB\u00F9\u00FF\u00D6\u00DC\u00A2\u00A3\u00A5\u20A7\u0192"
            + "\u00E1\u00ED\u00F3\u00FA\u00F1\u00D1\u00AA\u00BA\u00BF\u2310\u00AC\u00BD\u00BC\u00A1\u00AB\u00BB"
            + "\u2591\u2592\u2593\u2502\u2524\u2561\u2562\u2556\u2555\u2563\u2551\u2557\u255D\u255C\u255B\u2510"
            + "\u2514\u2534\u252C\u251C\u2500\u253C\u255E\u255F\u255A\u2554\u2569\u2566\u2560\u2550\u256C\u2567"
            + "\u2568\u2564\u2565\u2559\u2558\u2552\u2553\u256B\u256A\u2518\u250C\u2588\u2584\u258C\u2590\u2580"
            + "\u03B1\u00DF\u0393\u03C0\u03A3\u03C3\u00B5\u03C4\u03A6\u0398\u03A9\u03B4\u221E\u03C6\u03B5\u2229"
            + "\u2261\u00B1\u2265\u2264\u2320\u2321\u00F7\u2248\u00B0\u2219\u00B7\u221A\u207F\u00B2\u25A0\u00A0";

    private final byte[] data;
    private final List<Entry> entries;

    private PnkZip(byte[] data, List<Entry> entries) {
        this.data = data;
        this.entries = Collections.unmodifiableList(entries);
    }

    List<Entry> entries() {
        return entries;
    }

    private static int u16(byte[] b, long at) {
        int i = (int) at;
        return (b[i] & 0xFF) | ((b[i + 1] & 0xFF) << 8);
    }

    private static long u32(byte[] b, long at) {
        return u16(b, at) | ((long) u16(b, at + 2) << 16);
    }

    private static long u64(byte[] b, long at) {
        return u32(b, at) | (u32(b, at + 4) << 32);
    }

    private static boolean signature(byte[] b, long at, int third, int fourth) {
        int i = (int) at;
        return i >= 0 && i + 4 <= b.length
                && b[i] == 'P' && b[i + 1] == 'K' && b[i + 2] == third && b[i + 3] == fourth;
    }

    private static byte[] slice(byte[] b, long from, long length) {
        if (from < 0 || from >= b.length || length <= 0) {
            return new byte[0];
        }
        long end = Math.min(b.length, from + length);
        return Arrays.copyOfRange(b, (int) from, (int) end);
    }

    static PnkZip open(byte[] data) throws PnkException {
        long[] end = endRecord(data);
        if (end == null) {
            throw new PnkException("zip", "file is not a valid ZIP archive");
        }
        long sizeCd = end[0];
        long offsetCd = end[1];
        long location = end[2];
        boolean zip64 = end[3] != 0;
        long concat = location - sizeCd - offsetCd;
        if (zip64) {
            concat -= END64_SIZE + LOCATOR_SIZE;
        }
        long startDir = offsetCd + concat;
        if (startDir < 0 || sizeCd < 0 || startDir > data.length || startDir + sizeCd > data.length) {
            throw new PnkException("zip", "bad offset or size for central directory");
        }
        byte[] cd = slice(data, startDir, sizeCd);
        List<Entry> entries = new ArrayList<>();
        long total = 0;
        int pos = 0;
        while (total < sizeCd) {
            if (cd.length - pos < CENTRAL_SIZE) {
                throw new PnkException("zip", "truncated central directory");
            }
            if (!signature(cd, pos, 1, 2)) {
                throw new PnkException("zip", "bad magic number for central directory");
            }
            int extractVersion = cd[pos + 6] & 0xFF;
            int flags = u16(cd, pos + 8);
            int method = u16(cd, pos + 10);
            long crc = u32(cd, pos + 16);
            long compressedSize = u32(cd, pos + 20);
            long size = u32(cd, pos + 24);
            int nameLength = u16(cd, pos + 28);
            int extraLength = u16(cd, pos + 30);
            int commentLength = u16(cd, pos + 32);
            int diskStart = u16(cd, pos + 34);
            long headerOffset = u32(cd, pos + 42);
            if (diskStart != 0) {
                throw new PnkException("zip", "multi-disk ZIP archives are not supported");
            }
            int at = pos + CENTRAL_SIZE;
            if (at + nameLength + extraLength + commentLength > cd.length) {
                throw new PnkException("zip", "truncated central directory entry");
            }
            byte[] rawName = slice(cd, at, nameLength);
            at += nameLength;
            byte[] extra = slice(cd, at, extraLength);
            at += extraLength;
            at += commentLength;
            pos = at;
            if (extractVersion > MAX_EXTRACT_VERSION) {
                throw new PnkException("zip", "ZIP extraction version " + (extractVersion / 10.0) + " is not supported");
            }
            Entry e = new Entry();
            e.name = decodeName(rawName, flags);
            e.flags = flags;
            e.method = method;
            e.crc = crc;
            e.compressedSize = compressedSize;
            e.size = size;
            e.headerOffset = headerOffset;
            decodeExtra(e, extra, crc32(rawName));
            e.headerOffset += concat;
            entries.add(e);
            total += CENTRAL_SIZE + nameLength + extraLength + commentLength;
        }
        List<Entry> sorted = new ArrayList<>(entries);
        Collections.sort(sorted, new Comparator<Entry>() {
            @Override
            public int compare(Entry a, Entry b) {
                return Long.compare(a.headerOffset, b.headerOffset);
            }
        });
        long endOffset = startDir;
        for (int i = sorted.size() - 1; i >= 0; i--) {
            sorted.get(i).endOffset = endOffset;
            endOffset = sorted.get(i).headerOffset;
        }
        return new PnkZip(data, entries);
    }

    private static long[] endRecord(byte[] data) throws PnkException {
        int size = data.length;
        int start = -1;
        if (size >= END_SIZE) {
            int at = size - END_SIZE;
            if (signature(data, at, 5, 6) && data[size - 2] == 0 && data[size - 1] == 0) {
                start = at;
            }
        }
        if (start < 0) {
            int from = Math.max(size - MAX_COMMENT - END_SIZE, 0);
            for (int i = size - END_SIZE; i >= from; i--) {
                if (signature(data, i, 5, 6)) {
                    int commentLen = u16(data, i + 20);
                    if (i + END_SIZE + commentLen == size) {
                        start = i;
                        break;
                    }
                }
            }
        }
        if (start < 0 || size - start < END_SIZE) {
            return null;
        }
        int diskNum = u16(data, start + 4);
        int cdDisk = u16(data, start + 6);
        if (diskNum != 0 || cdDisk != 0) {
            throw new PnkException("zip", "multi-disk ZIP archives are not supported");
        }
        return end64(data, start, new long[] {u32(data, start + 12), u32(data, start + 16), start, 0});
    }

    private static long[] end64(byte[] data, int endAt, long[] record) throws PnkException {
        byte[] locator = slice(data, Math.max(0, endAt - LOCATOR_SIZE), LOCATOR_SIZE);
        if (locator.length != LOCATOR_SIZE || !signature(locator, 0, 6, 7)) {
            return record;
        }
        long disk = u32(locator, 4);
        long disks = u32(locator, 16);
        if (disk != 0 || disks > 1) {
            throw new PnkException("zip", "multi-disk ZIP archives are not supported");
        }
        byte[] end = slice(data, Math.max(0, endAt - LOCATOR_SIZE - END64_SIZE), END64_SIZE);
        if (end.length != END64_SIZE || !signature(end, 0, 6, 6)) {
            return record;
        }
        return new long[] {u64(end, 40), u64(end, 48), record[2], 1};
    }

    private static void decodeExtra(Entry e, byte[] extra, long nameCrc) throws PnkException {
        int at = 0;
        while (extra.length - at >= 4) {
            int type = u16(extra, at);
            int length = u16(extra, at + 2);
            if (length + 4 > extra.length - at) {
                throw new PnkException("zip", String.format("corrupt extra field %04x (size=%d)", type, length));
            }
            byte[] field = Arrays.copyOfRange(extra, at + 4, at + 4 + length);
            if (type == 0x0001) {
                int f = 0;
                if (e.size == 0xFFFFFFFFL) {
                    f = need(field, f, "file size");
                    e.size = u64(field, f - 8);
                }
                if (e.compressedSize == 0xFFFFFFFFL) {
                    f = need(field, f, "compressed size");
                    e.compressedSize = u64(field, f - 8);
                }
                if (e.headerOffset == 0xFFFFFFFFL) {
                    f = need(field, f, "header offset");
                    e.headerOffset = u64(field, f - 8);
                }
            } else if (type == 0x7075) {
                if (field.length < 5) {
                    throw new PnkException("zip", "corrupt unicode path extra field (0x7075)");
                }
                if (field[0] == 1 && u32(field, 1) == nameCrc) {
                    byte[] uname = Arrays.copyOfRange(field, 5, field.length);
                    if (PnkUtf8.checkUtf8(uname) != null) {
                        throw new PnkException("zip", "corrupt unicode path extra field (0x7075): invalid UTF-8");
                    }
                }
            }
            at += 4 + length;
        }
    }

    private static int need(byte[] field, int f, String what) throws PnkException {
        if (field.length - f < 8) {
            throw new PnkException("zip", "corrupt ZIP64 extra field: " + what + " missing");
        }
        return f + 8;
    }

    private static long crc32(byte[] bytes) {
        CRC32 crc = new CRC32();
        crc.update(bytes);
        return crc.getValue();
    }

    private static String decodeName(byte[] raw, int flags) throws PnkException {
        if ((flags & 0x800) != 0) {
            if (PnkUtf8.checkUtf8(raw) != null) {
                throw new PnkException("zip", "entry name is not valid UTF-8");
            }
            return new String(raw, StandardCharsets.UTF_8);
        }
        StringBuilder b = new StringBuilder(raw.length);
        for (byte x : raw) {
            int c = x & 0xFF;
            b.append(c < 0x80 ? (char) c : CP437_HIGH.charAt(c - 0x80));
        }
        return b.toString();
    }

    byte[] read(Entry e, long limit) throws PnkException {
        if ((e.flags & 0x1) != 0) {
            throw new PnkException("zip", e.name + ": encrypted entries are forbidden");
        }
        if ((e.flags & 0x20) != 0) {
            throw new PnkException("zip", e.name + ": compressed patched data (flag bit 5) is forbidden");
        }
        if ((e.flags & 0x40) != 0) {
            throw new PnkException("zip", e.name + ": strong encryption (flag bit 6) is forbidden");
        }
        if (e.method != 0 && e.method != 8) {
            throw new PnkException("zip", e.name + ": unsupported compression method " + e.method);
        }
        long h = e.headerOffset;
        if (h < 0 || h > data.length - LOCAL_SIZE) {
            throw new PnkException("zip", e.name + ": truncated local file header");
        }
        if (!signature(data, h, 3, 4)) {
            throw new PnkException("zip", e.name + ": bad magic number for local file header");
        }
        int localFlags = u16(data, h + 6);
        int localMethod = u16(data, h + 8);
        if ((localFlags & 0x61) != 0) {
            throw new PnkException("zip", e.name + ": encrypted or patched local header flag");
        }
        if (localMethod != e.method) {
            throw new PnkException("zip", e.name + ": local and central header compression methods differ");
        }
        int nameLength = u16(data, h + 26);
        int extraLength = u16(data, h + 28);
        if (h + LOCAL_SIZE + nameLength + extraLength > data.length) {
            throw new PnkException("zip", e.name + ": truncated local header fields");
        }
        byte[] rawName = slice(data, h + LOCAL_SIZE, nameLength);
        if (!decodeName(rawName, localFlags).equals(e.name)) {
            throw new PnkException("zip", e.name + ": file name in central directory and local header differ");
        }
        long start = h + LOCAL_SIZE + rawName.length + extraLength;
        boolean beyond = e.compressedSize < 0 || start + e.compressedSize > e.endOffset;
        if (beyond && e.endOffset != e.headerOffset) {
            throw new PnkException("zip", e.name + ": overlapping entry byte ranges");
        }
        if (e.compressedSize < 0 || start + e.compressedSize > data.length) {
            throw new PnkException("zip", e.name + ": entry data extends past archive end");
        }
        long size = e.size < 0 ? Long.MAX_VALUE : e.size;
        long cap = Math.min(size, limit);
        byte[] out;
        if (e.method == 0) {
            if (e.compressedSize != e.size) {
                throw new PnkException("zip", e.name + ": stored entry size mismatch");
            }
            out = Arrays.copyOfRange(data, (int) start, (int) (start + Math.min(e.compressedSize, cap)));
        } else {
            out = inflate(Arrays.copyOfRange(data, (int) start, (int) (start + e.compressedSize)), limit);
        }
        if (out.length <= limit && out.length == size && crc32(out) != e.crc) {
            throw new PnkException("zip", e.name + ": bad CRC-32 checksum");
        }
        return out;
    }

    private static byte[] inflate(byte[] compressed, long limit) throws PnkException {
        Inflater inflater = new Inflater(true);
        try {
            inflater.setInput(Arrays.copyOf(compressed, compressed.length + 1));
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            byte[] buffer = new byte[64 * 1024];
            long left = limit;
            while (left > 0 && !inflater.finished()) {
                int n = inflater.inflate(buffer, 0, (int) Math.min(buffer.length, left));
                if (n == 0 && (inflater.needsInput() || inflater.needsDictionary())) {
                    break;
                }
                out.write(buffer, 0, n);
                left -= n;
            }
            if (!inflater.finished() && left == 0) {
                byte[] probe = new byte[1];
                int extra = inflater.inflate(probe, 0, 1);
                if (extra > 0) {
                    out.write(probe, 0, extra);
                }
            }
            return out.toByteArray();
        } catch (DataFormatException ex) {
            throw new PnkException("zip", "corrupt deflate stream: " + ex.getMessage());
        } finally {
            inflater.end();
        }
    }
}
