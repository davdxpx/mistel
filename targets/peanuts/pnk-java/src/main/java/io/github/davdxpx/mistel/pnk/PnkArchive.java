package io.github.davdxpx.mistel.pnk;

import java.io.ByteArrayOutputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.Comparator;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import java.util.TreeMap;

/**
 * Strict untrusted reader for .pnk ZIP containers (pnk/1 section 3) and canonical per-module
 * SHA-256 digest calculator (section 4.5). Immutable.
 */
public final class PnkArchive {

    /** Maximum compressed .pnk archive size: 64 MiB. */
    public static final int MAX_ARCHIVE_BYTES = 64 * 1024 * 1024;
    /** Maximum total unpacked bytes across all entries: 256 MiB. */
    public static final long MAX_UNPACKED_BYTES = 256L * 1024L * 1024L;
    /** Maximum unpacked size for any single TOML file, {@code kit.sig}, or {@code kit.cert}: 1 MiB. */
    public static final int MAX_TOML_BYTES = 1024 * 1024;
    /** Maximum unpacked size for any single manifest or TSV entry outside {@code shaders/}: 16 MiB. */
    public static final int MAX_MANIFEST_BYTES = 16 * 1024 * 1024;
    /** Maximum unpacked size for any single shader table ({@code shaders/**.tsv}): 64 MiB. */
    public static final int MAX_TABLE_BYTES = 64 * 1024 * 1024;
    /** Maximum non-directory entries in a .pnk archive. */
    public static final int MAX_ENTRIES = 4096;
    /** Maximum UTF-8 byte length of any archive entry path. */
    public static final int MAX_PATH_BYTES = 512;

    /** Recognized top-level module names in a .pnk archive. */
    public static final List<String> KNOWN_MODULES = Collections.unmodifiableList(Arrays.asList(
            "profile", "shaders", "seeds", "display", "presets",
            "ux", "content", "compat", "mods", "readers"));

    private static final Set<String> KNOWN_MODULE_SET = new HashSet<>(KNOWN_MODULES);

    private static final String[] FORBIDDEN_EXTENSIONS = {
        ".nsp", ".nsz", ".xci", ".xcz", ".nca", ".ncz", ".nso", ".nro", ".nup",
        ".keys", ".key", ".pem", ".p12", ".minisign"
    };

    private static final Set<String> FORBIDDEN_BASENAMES = new HashSet<>(Arrays.asList(
            "prod.keys", "title.keys", "dev.keys", "main.npdm"));

    private final Map<String, byte[]> entries;

    private PnkArchive(Map<String, byte[]> entries) {
        this.entries = entries;
    }

    /**
     * Opens and structurally validates an untrusted .pnk ZIP archive in memory.
     *
     * @param data raw archive bytes
     * @return immutable validated archive
     * @throws PnkException with code "size", "zip", or "path" on any container rule violation
     */
    public static PnkArchive open(byte[] data) throws PnkException {
        if (data == null) {
            throw new PnkException("zip", "archive data is null");
        }
        if (data.length > MAX_ARCHIVE_BYTES) {
            throw new PnkException("size", "archive exceeds " + MAX_ARCHIVE_BYTES + " bytes");
        }
        if (data.length < 4 || data[0] != 'P' || data[1] != 'K' || data[2] != 3 || data[3] != 4) {
            throw new PnkException("zip", "archive must begin with local file header for kit.toml at offset 0");
        }
        PnkZip zip = PnkZip.open(data);
        List<PnkZip.Entry> list = zip.entries();
        if (list.isEmpty()) {
            throw new PnkException("zip", "archive is empty");
        }

        PnkZip.Entry first = list.get(0);
        if (!"kit.toml".equals(first.name)) {
            throw new PnkException("zip", "kit.toml must be the first ZIP entry");
        }
        if (first.headerOffset != 0L) {
            throw new PnkException("zip", "kit.toml local header must start at offset 0");
        }
        if (first.method != 0 || (first.flags & 0x61) != 0) {
            throw new PnkException("zip", "kit.toml must be stored uncompressed (method 0) and unencrypted");
        }

        for (int i = 0; i < list.size(); i++) {
            PnkZip.Entry e = list.get(i);
            if ("kit.sig".equals(e.name)) {
                if (i != 1) {
                    throw new PnkException("zip", "kit.sig must be the second ZIP entry when present");
                }
                if (e.method != 0 || (e.flags & 0x61) != 0) {
                    throw new PnkException("zip", "kit.sig must be stored uncompressed (method 0) and unencrypted");
                }
                break;
            }
        }

        Map<String, byte[]> unpacked = new TreeMap<>(new Comparator<String>() {
            @Override
            public int compare(String a, String b) {
                return PnkUtf8.compareUtf8Bytes(a, b);
            }
        });
        Set<String> seenDirs = new HashSet<>();
        long totalUnpacked = 0L;
        int fileCount = 0;

        for (PnkZip.Entry e : list) {
            if (e.name.endsWith("/")) {
                if (!isValidEntryPath(e.name, true)) {
                    throw new PnkException("path", "invalid directory path: " + e.name);
                }
                if (!seenDirs.add(e.name)) {
                    throw new PnkException("zip", "duplicate directory entry: " + e.name);
                }
                continue;
            }
            if (!isValidEntryPath(e.name, false)) {
                throw new PnkException("path", "invalid entry path: " + e.name);
            }
            if (isForbiddenExtension(e.name)) {
                throw new PnkException("forbidden", "forbidden game or key file: " + e.name);
            }
            fileCount++;
            if (fileCount > MAX_ENTRIES) {
                throw new PnkException("size", "archive exceeds " + MAX_ENTRIES + " entries");
            }
            if (unpacked.containsKey(e.name)) {
                throw new PnkException("zip", "duplicate entry: " + e.name);
            }
            byte[] bytes = readCheckedEntry(zip, e, totalUnpacked);
            totalUnpacked += bytes.length;
            if (totalUnpacked > MAX_UNPACKED_BYTES) {
                throw new PnkException("size", "archive unpacked size exceeds " + MAX_UNPACKED_BYTES + " bytes");
            }
            unpacked.put(e.name, bytes);
        }

        return new PnkArchive(unpacked);
    }

    private static byte[] readCheckedEntry(PnkZip zip, PnkZip.Entry e, long currentTotal) throws PnkException {
        if (!e.readable()) {
            throw new PnkException("zip", e.name + ": unsupported compression method or encrypted entry");
        }
        if (e.method == 0 && e.compressedSize != e.size) {
            throw new PnkException("zip", e.name + ": stored entry size mismatch");
        }
        long singleLimit = maxEntryBytes(e.name);
        if (e.size < 0 || e.size > singleLimit) {
            throw new PnkException("size", e.name + ": exceeds unpacked limit of " + singleLimit + " bytes");
        }
        if (currentTotal + e.size > MAX_UNPACKED_BYTES) {
            throw new PnkException("size", "archive unpacked size exceeds " + MAX_UNPACKED_BYTES + " bytes");
        }
        byte[] bytes = zip.read(e, singleLimit + 1L);
        if (bytes.length > singleLimit) {
            throw new PnkException("size", e.name + ": exceeds unpacked limit of " + singleLimit + " bytes");
        }
        if ((long) bytes.length != e.size) {
            throw new PnkException("zip", e.name + ": unpacked size differs from central directory");
        }
        return bytes;
    }

    /** Returns the per-entry unpacked byte limit matching {@code pnk-format}. */
    public static long maxEntryBytes(String path) {
        if ("kit.sig".equals(path) || "kit.cert".equals(path) || path.endsWith(".toml")) {
            return MAX_TOML_BYTES;
        }
        if (isShaderTable(path)) {
            return MAX_TABLE_BYTES;
        }
        if (path.endsWith(".tsv")) {
            return MAX_MANIFEST_BYTES;
        }
        return MAX_UNPACKED_BYTES;
    }

    /** Returns true when {@code path} is a shader table under {@code shaders/}. */
    public static boolean isShaderTable(String path) {
        return path.startsWith("shaders/") && path.endsWith(".tsv");
    }

    /** Returns true when {@code name} is a valid file inside {@code compat/}. */
    public static boolean isCompatFile(String name) {
        if ("compat.tsv".equals(name)) {
            return true;
        }
        if (!name.endsWith(".spv") || name.length() <= 4) {
            return false;
        }
        String stem = name.substring(0, name.length() - 4);
        for (int i = 0; i < stem.length(); i++) {
            char c = stem.charAt(i);
            boolean ok = (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z')
                    || (c >= '0' && c <= '9') || c == '.' || c == '_' || c == '-';
            if (!ok) {
                return false;
            }
        }
        return true;
    }

    /** Returns a copy of the raw bytes of {@code kit.cert}, or null when absent. */
    public byte[] kitCert() {
        byte[] b = entries.get("kit.cert");
        return b == null ? null : b.clone();
    }

    /** Returns a copy of the raw bytes of {@code kit.toml}. */
    public byte[] kitToml() {
        return entries.get("kit.toml").clone();
    }

    /** Returns a copy of the raw bytes of {@code kit.sig}, or null when absent. */
    public byte[] kitSig() {
        byte[] b = entries.get("kit.sig");
        return b == null ? null : b.clone();
    }

    /** Returns a copy of the raw bytes of {@code compat.toml}, or null when absent. */
    public byte[] compatToml() {
        byte[] b = entries.get("compat.toml");
        return b == null ? null : b.clone();
    }

    /** Returns a copy of the entry bytes for exact archive path, or null when absent. */
    public byte[] get(String path) {
        byte[] b = entries.get(path);
        return b == null ? null : b.clone();
    }

    /** Returns true if an entry with the exact path exists in the archive. */
    public boolean contains(String path) {
        return entries.containsKey(path);
    }

    /** Returns all non-directory entry paths sorted by unsigned UTF-8 byte order. */
    public List<String> entryPaths() {
        return Collections.unmodifiableList(new ArrayList<>(entries.keySet()));
    }

    /** Package-private read-only view of raw byte arrays (never mutated internally). */
    Map<String, byte[]> internalEntries() {
        return entries;
    }

    /**
     * Computes the canonical SHA-256 digest for each module present in the archive (excluding
     * {@code kit.toml} and {@code kit.sig}).
     *
     * @throws PnkException with code "path" if an entry does not belong to a recognized module
     */
    public Map<String, String> moduleDigests() throws PnkException {
        Map<String, List<Map.Entry<String, byte[]>>> grouped = new TreeMap<>(new Comparator<String>() {
            @Override
            public int compare(String a, String b) {
                return PnkUtf8.compareUtf8Bytes(a, b);
            }
        });
        for (Map.Entry<String, byte[]> entry : entries.entrySet()) {
            String path = entry.getKey();
            if ("kit.toml".equals(path) || "kit.sig".equals(path) || "kit.cert".equals(path)) {
                continue;
            }
            String module = moduleForPath(path);
            if (module == null) {
                throw new PnkException("path", "\"" + path + "\" does not belong to a recognized .pnk module");
            }
            List<Map.Entry<String, byte[]>> list = grouped.get(module);
            if (list == null) {
                list = new ArrayList<>();
                grouped.put(module, list);
            }
            list.add(entry);
        }
        Map<String, String> digests = new LinkedHashMap<>();
        for (Map.Entry<String, List<Map.Entry<String, byte[]>>> group : grouped.entrySet()) {
            digests.put(group.getKey(), canonicalModuleDigest(group.getValue()));
        }
        return Collections.unmodifiableMap(digests);
    }

    /**
     * Computes the canonical SHA-256 hex digest of a module's files (pnk/1 section 4.5).
     *
     * <p>Sorts entries by unsigned UTF-8 byte order of archive path, writes
     * {@code <file_sha256_lower_hex>  <path>\n} for each entry, and returns the lower-case
     * SHA-256 hex digest of the concatenated stream.
     */
    public static String canonicalModuleDigest(Map<String, byte[]> moduleFiles) {
        List<Map.Entry<String, byte[]>> list = new ArrayList<>(moduleFiles.entrySet());
        return canonicalModuleDigest(list);
    }

    /** Computes the canonical SHA-256 hex digest of a list of {@code (path, bytes)} pairs. */
    public static String canonicalModuleDigest(List<Map.Entry<String, byte[]>> moduleFiles) {
        List<Map.Entry<String, byte[]>> sorted = new ArrayList<>(moduleFiles);
        Collections.sort(sorted, new Comparator<Map.Entry<String, byte[]>>() {
            @Override
            public int compare(Map.Entry<String, byte[]> a, Map.Entry<String, byte[]> b) {
                return PnkUtf8.compareUtf8Bytes(a.getKey(), b.getKey());
            }
        });
        ByteArrayOutputStream manifest = new ByteArrayOutputStream();
        for (Map.Entry<String, byte[]> entry : sorted) {
            byte[] hex = PnkUtf8.sha256Hex(entry.getValue()).getBytes(StandardCharsets.US_ASCII);
            byte[] pathBytes = entry.getKey().getBytes(StandardCharsets.UTF_8);
            manifest.write(hex, 0, hex.length);
            manifest.write(' ');
            manifest.write(' ');
            manifest.write(pathBytes, 0, pathBytes.length);
            manifest.write('\n');
        }
        return PnkUtf8.sha256Hex(manifest.toByteArray());
    }

    /** Maps an archive file path (other than {@code kit.toml} and {@code kit.sig}) to its owning module. */
    public static String moduleForPath(String path) {
        if ("compat.toml".equals(path)) {
            return "compat";
        }
        int slash = path.indexOf('/');
        if (slash <= 0 || slash == path.length() - 1) {
            return null;
        }
        String head = path.substring(0, slash);
        String rest = path.substring(slash + 1);
        if ("compat".equals(head)) {
            return isCompatFile(rest) ? "compat" : null;
        }
        if (KNOWN_MODULE_SET.contains(head)) {
            return head;
        }
        return null;
    }

    /** Validates a .pnk archive entry path according to section 3 rule 7. */
    public static boolean isValidEntryPath(String path, boolean allowDirSlash) {
        if (path == null || path.isEmpty()) {
            return false;
        }
        byte[] utf8 = path.getBytes(StandardCharsets.UTF_8);
        if (utf8.length > MAX_PATH_BYTES) {
            return false;
        }
        if (path.indexOf('\\') >= 0 || path.charAt(0) == '/') {
            return false;
        }
        for (byte b : utf8) {
            int u = b & 0xFF;
            if (u < 0x20 || u == 0x7F) {
                return false;
            }
        }
        String trimmed = allowDirSlash && path.endsWith("/") ? path.substring(0, path.length() - 1) : path;
        if (trimmed.isEmpty() || trimmed.endsWith("/")) {
            return false;
        }
        int start = 0;
        while (start <= trimmed.length()) {
            int slash = trimmed.indexOf('/', start);
            String seg = slash < 0 ? trimmed.substring(start) : trimmed.substring(start, slash);
            if (seg.isEmpty() || ".".equals(seg) || "..".equals(seg)) {
                return false;
            }
            if (slash < 0) {
                break;
            }
            start = slash + 1;
        }
        return true;
    }

    /** Returns true if the path uses a forbidden copyrighted game, firmware, or key file extension. */
    public static boolean isForbiddenExtension(String path) {
        String lower = path.toLowerCase(Locale.ROOT);
        int slash = lower.lastIndexOf('/');
        String base = slash >= 0 ? lower.substring(slash + 1) : lower;
        if (FORBIDDEN_BASENAMES.contains(base)) {
            return true;
        }
        for (String ext : FORBIDDEN_EXTENSIONS) {
            if (base.endsWith(ext)) {
                return true;
            }
        }
        return false;
    }
}
