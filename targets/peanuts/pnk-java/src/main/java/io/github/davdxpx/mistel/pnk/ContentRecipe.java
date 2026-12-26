package io.github.davdxpx.mistel.pnk;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.HashSet;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Objects;
import java.util.Set;

/** Parsed {@code content/*.toml} declarative recipe file ({@code format = "mistel-content-patch/1"}). Immutable. */
public final class ContentRecipe {

    /** Deterministic merge layer order matching {@code pnk-content}. */
    public enum Layer {
        DISPLAY("display"),
        KIT_CONTENT("kit_content"),
        MOD("mod");

        private final String wireName;

        Layer(String wireName) {
            this.wireName = wireName;
        }

        public String wireName() {
            return wireName;
        }

        public static Layer parse(String s) {
            if (s == null) {
                return null;
            }
            String norm = s.trim().toLowerCase(Locale.ROOT);
            if ("display".equals(norm)) {
                return DISPLAY;
            }
            if ("kit_content".equals(norm) || "content".equals(norm) || "kit".equals(norm)) {
                return KIT_CONTENT;
            }
            if ("mod".equals(norm) || "mnmf".equals(norm)) {
                return MOD;
            }
            return null;
        }
    }

    public static final class Patch {
        private final String id;
        private final String when;
        private final String kind;
        private final String target;
        private final String expectFormat;
        private final String expectSha256;

        public Patch(String id, String when, String kind, String target,
                String expectFormat, String expectSha256) {
            this.id = Objects.requireNonNull(id, "id");
            this.when = when;
            this.kind = Objects.requireNonNull(kind, "kind");
            this.target = Objects.requireNonNull(target, "target");
            this.expectFormat = expectFormat;
            this.expectSha256 = expectSha256;
        }

        public String id() {
            return id;
        }

        public String when() {
            return when;
        }

        public String kind() {
            return kind;
        }

        public String target() {
            return target;
        }

        public String expectFormat() {
            return expectFormat;
        }

        public String expectSha256() {
            return expectSha256;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) {
                return true;
            }
            if (!(o instanceof Patch)) {
                return false;
            }
            Patch that = (Patch) o;
            return id.equals(that.id)
                    && Objects.equals(when, that.when)
                    && kind.equals(that.kind)
                    && target.equals(that.target)
                    && Objects.equals(expectFormat, that.expectFormat)
                    && Objects.equals(expectSha256, that.expectSha256);
        }

        @Override
        public int hashCode() {
            return Objects.hash(id, when, kind, target, expectFormat, expectSha256);
        }
    }

    private static final Set<String> CONTENT_KINDS = new HashSet<>(Arrays.asList(
            "msbt", "byml", "aamp", "bcsv", "ue_locres", "ue_ini",
            "ue_umg", "blyt", "bfan", "json", "toml", "yaml"));

    private final String path;
    private final Layer defaultLayer;
    private final List<Patch> patches;

    public ContentRecipe(String path, List<Patch> patches) {
        this(path, Layer.KIT_CONTENT, patches);
    }

    public ContentRecipe(String path, Layer defaultLayer, List<Patch> patches) {
        this.path = Objects.requireNonNull(path, "path");
        this.defaultLayer = Objects.requireNonNull(defaultLayer, "defaultLayer");
        this.patches = Collections.unmodifiableList(new ArrayList<>(patches));
    }

    private static boolean isValidPatternPath(String path) {
        if (path == null || path.isEmpty() || path.length() > PnkArchive.MAX_PATH_BYTES) {
            return false;
        }
        String[] parts = path.split("/", -1);
        for (String seg : parts) {
            if (seg.isEmpty() || seg.endsWith(".")) {
                return false;
            }
            for (int i = 0; i < seg.length(); i++) {
                char c = seg.charAt(i);
                boolean ok = (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z')
                        || (c >= '0' && c <= '9') || c == '.' || c == '_' || c == '-' || c == '*';
                if (!ok) {
                    return false;
                }
            }
        }
        return true;
    }

    private static void validateRecipeTarget(String target, String scope) throws PnkException {
        String trimmed = target.trim();
        if (trimmed.isEmpty()) {
            throw new PnkException("schema:patch.target", scope + ".target must be a non-empty string");
        }
        int bang = trimmed.indexOf('!');
        String outer = bang < 0 ? trimmed : trimmed.substring(0, bang);
        String inner = bang < 0 ? null : trimmed.substring(bang + 1);
        if (outer.startsWith("romfs:")) {
            outer = outer.substring("romfs:".length());
        } else if (outer.startsWith("exefs:")) {
            outer = outer.substring("exefs:".length());
        } else if (outer.startsWith("sdcard:")) {
            outer = outer.substring("sdcard:".length());
        }
        if (!isValidPatternPath(outer)) {
            throw new PnkException("path", scope + ": unsafe recipe target path: " + target);
        }
        if (PnkArchive.isForbiddenExtension(outer)) {
            throw new PnkException("forbidden", scope + ": forbidden file in recipe target: " + target);
        }
        if (inner != null) {
            if (!isValidPatternPath(inner)) {
                throw new PnkException("path", scope + ": unsafe inner target path: " + inner);
            }
            if (PnkArchive.isForbiddenExtension(inner)) {
                throw new PnkException("forbidden", scope + ": forbidden file in inner recipe target: " + inner);
            }
        }
    }

    private static Layer parseLayer(Map<String, Object> tbl, String scope) throws PnkException {
        String raw = PnkUtf8.optStr(tbl, "layer", scope);
        if (raw == null) {
            return null;
        }
        Layer layer = Layer.parse(raw);
        if (layer == null) {
            throw new PnkException("recipe.unknown_layer",
                    scope + ": unknown layer \"" + raw + "\" (expected display, kit_content, or mod)");
        }
        return layer;
    }

    @SuppressWarnings("unchecked")
    public static ContentRecipe parse(String path, byte[] bytes) throws PnkException {
        if (PnkArchive.isForbiddenExtension(path)) {
            throw new PnkException("forbidden", "forbidden file in content recipe path: " + path);
        }
        Map<String, Object> doc = PnkUtf8.parseStrictToml(bytes, "mistel-content-patch/1", path);
        Layer defaultLayer = parseLayer(doc, path);
        if (defaultLayer == null) {
            defaultLayer = Layer.KIT_CONTENT;
        }
        List<Patch> patches = new ArrayList<>();
        if (doc.containsKey("patch")) {
            Object arr = doc.get("patch");
            if (!(arr instanceof List)) {
                throw new PnkException("schema:patch", "`patch` must be an array of tables");
            }
            List<?> items = (List<?>) arr;
            for (int i = 0; i < items.size(); i++) {
                Object item = items.get(i);
                if (!(item instanceof Map)) {
                    throw new PnkException("schema:patch", "patch entry must be a table");
                }
                Map<String, Object> t = (Map<String, Object>) item;
                String scope = path + ":patch[" + i + "]";
                String id = PnkUtf8.reqStr(t, "id", scope);
                String when = PnkUtf8.optStr(t, "when", scope);
                parseLayer(t, scope);
                String kind = PnkUtf8.reqStr(t, "kind", scope);
                if (!CONTENT_KINDS.contains(kind)) {
                    throw new PnkException("schema:patch.kind", "unknown content patch kind: " + kind);
                }
                String target = PnkUtf8.reqStr(t, "target", scope);
                validateRecipeTarget(target, scope);
                String expectFormat = PnkUtf8.optStr(t, "expect_format", scope);
                String expectSha256 = PnkUtf8.optStr(t, "expect_sha256", scope);
                if (expectSha256 != null) {
                    String s = expectSha256.trim();
                    if (!PnkUtf8.isHex(s, 64, 64, false)) {
                        throw new PnkException("schema:patch.expect_sha256",
                                scope + ": expect_sha256 must be 64 hexadecimal digits");
                    }
                    expectSha256 = s.toLowerCase(Locale.ROOT);
                }
                if (expectFormat == null && expectSha256 == null) {
                    throw new PnkException("schema:patch",
                            scope + ": content patch must specify `expect_format` or `expect_sha256`");
                }
                if (t.containsKey("entries") && !(t.get("entries") instanceof Map)) {
                    throw new PnkException("schema:patch.entries", scope + ": `entries` must be a table");
                }
                if (t.containsKey("scale_float")) {
                    validateScaleFloat(t.get("scale_float"), kind, scope);
                }
                patches.add(new Patch(id, when, kind, target, expectFormat, expectSha256));
            }
        }
        return new ContentRecipe(path, defaultLayer, patches);
    }

    @SuppressWarnings("unchecked")
    private static void validateScaleFloat(Object raw, String kind, String scope) throws PnkException {
        if (!"byml".equals(kind)) {
            throw new PnkException("schema:patch.scale_float",
                    scope + ": `scale_float` is only supported for kind = \"byml\", got: " + kind);
        }
        if (!(raw instanceof List)) {
            throw new PnkException("schema:patch.scale_float", scope + ": `scale_float` must be an array");
        }
        List<?> arr = (List<?>) raw;
        for (int i = 0; i < arr.size(); i++) {
            String sScope = scope + ".scale_float[" + i + "]";
            Object item = arr.get(i);
            if (!(item instanceof Map)) {
                throw new PnkException("schema:patch.scale_float", sScope + ": entry must be a table");
            }
            Map<String, Object> st = (Map<String, Object>) item;
            PnkUtf8.reqStr(st, "key", sScope);
            Double factor = optFiniteDouble(st, "factor", sScope);
            if (factor == null) {
                throw new PnkException("schema:patch.scale_float.factor", sScope + ": missing required `factor`");
            }
            if (factor.doubleValue() < 0.0) {
                throw new PnkException("schema:patch.scale_float.factor", sScope + ": `factor` must be >= 0.0");
            }
            Double min = optFiniteDouble(st, "min", sScope);
            Double max = optFiniteDouble(st, "max", sScope);
            if (min != null && max != null && min.doubleValue() > max.doubleValue()) {
                throw new PnkException("schema:patch.scale_float", sScope + ": `min` must be <= `max`");
            }
            optFiniteDouble(st, "expect", sScope);
            Double expMin = optFiniteDouble(st, "expect_min", sScope);
            Double expMax = optFiniteDouble(st, "expect_max", sScope);
            if (expMin != null && expMax != null && expMin.doubleValue() > expMax.doubleValue()) {
                throw new PnkException("schema:patch.scale_float",
                        sScope + ": `expect_min` must be <= `expect_max`");
            }
            String innerFilter = PnkUtf8.optStr(st, "inner_filter", sScope);
            if (innerFilter != null) {
                String trimmed = innerFilter.trim();
                if (trimmed.isEmpty()) {
                    throw new PnkException("schema:patch.scale_float.inner_filter",
                            sScope + ": `inner_filter` must not be empty");
                }
                if (!isValidPatternPath(trimmed)) {
                    throw new PnkException("path", sScope + ": unsafe inner_filter path: " + trimmed);
                }
                if (PnkArchive.isForbiddenExtension(trimmed)) {
                    throw new PnkException("forbidden",
                            sScope + ": forbidden file in inner_filter: " + trimmed);
                }
            }
        }
    }

    private static Double optFiniteDouble(Map<String, Object> t, String key, String scope) throws PnkException {
        if (!t.containsKey(key)) {
            return null;
        }
        Object v = t.get(key);
        double d;
        if (v instanceof Long) {
            d = ((Long) v).doubleValue();
        } else if (v instanceof Double) {
            d = ((Double) v).doubleValue();
        } else {
            throw new PnkException("schema:patch.scale_float." + key,
                    scope + ": `" + key + "` must be a finite number");
        }
        if (!Double.isFinite(d)) {
            throw new PnkException("schema:patch.scale_float." + key,
                    scope + ": `" + key + "` must be finite");
        }
        return Double.valueOf(d);
    }

    public String path() {
        return path;
    }

    public Layer defaultLayer() {
        return defaultLayer;
    }

    public List<Patch> patches() {
        return patches;
    }

    @Override
    public boolean equals(Object o) {
        if (this == o) {
            return true;
        }
        if (!(o instanceof ContentRecipe)) {
            return false;
        }
        ContentRecipe that = (ContentRecipe) o;
        return path.equals(that.path) && defaultLayer == that.defaultLayer && patches.equals(that.patches);
    }

    @Override
    public int hashCode() {
        return Objects.hash(path, defaultLayer, patches);
    }
}
