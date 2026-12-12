package io.github.davdxpx.mistel.pnk;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;
import java.util.Map;
import java.util.Objects;

/** Parsed {@code profile/anchors.toml} ({@code format = "pnk-anchors/1"}). Immutable. */
public final class AnchorsManifest {

    public enum Kind {
        CODE_HOOK("code_hook"),
        DATA_PTR("data_ptr"),
        OBS_GATE("obs_gate");

        private final String wireName;

        Kind(String wireName) {
            this.wireName = wireName;
        }

        public String wireName() {
            return wireName;
        }

        public static Kind parse(String s) {
            for (Kind k : values()) {
                if (k.wireName.equals(s)) {
                    return k;
                }
            }
            return null;
        }
    }

    public static final class AnchorEntry {
        private final String name;
        private final Kind kind;
        private final String module;
        private final String build;
        private final PatchSite site;
        private final byte[] expect;
        private final int[] pattern;
        private final String abi;
        private final String summary;

        public AnchorEntry(String name, Kind kind, String module, String build, PatchSite site,
                byte[] expect, int[] pattern, String abi, String summary) {
            this.name = Objects.requireNonNull(name, "name");
            this.kind = Objects.requireNonNull(kind, "kind");
            this.module = Objects.requireNonNull(module, "module");
            this.build = build;
            this.site = Objects.requireNonNull(site, "site");
            this.expect = Objects.requireNonNull(expect, "expect").clone();
            this.pattern = pattern == null ? null : pattern.clone();
            this.abi = abi;
            this.summary = summary;
        }

        public String name() {
            return name;
        }

        public Kind kind() {
            return kind;
        }

        public String module() {
            return module;
        }

        public String build() {
            return build;
        }

        public PatchSite site() {
            return site;
        }

        public byte[] expect() {
            return expect.clone();
        }

        public int[] pattern() {
            return pattern == null ? null : pattern.clone();
        }

        public String abi() {
            return abi;
        }

        public String summary() {
            return summary;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) {
                return true;
            }
            if (!(o instanceof AnchorEntry)) {
                return false;
            }
            AnchorEntry that = (AnchorEntry) o;
            return name.equals(that.name)
                    && kind == that.kind
                    && module.equals(that.module)
                    && Objects.equals(build, that.build)
                    && site.equals(that.site)
                    && Arrays.equals(expect, that.expect)
                    && Arrays.equals(pattern, that.pattern)
                    && Objects.equals(abi, that.abi)
                    && Objects.equals(summary, that.summary);
        }

        @Override
        public int hashCode() {
            int result = Objects.hash(name, kind, module, build, site, abi, summary);
            result = 31 * result + Arrays.hashCode(expect);
            return 31 * result + Arrays.hashCode(pattern);
        }
    }

    private final List<AnchorEntry> anchors;

    public AnchorsManifest(List<AnchorEntry> anchors) {
        this.anchors = Collections.unmodifiableList(new ArrayList<>(anchors));
    }

    @SuppressWarnings("unchecked")
    public static AnchorsManifest parse(byte[] bytes, Capabilities capabilities) throws PnkException {
        Map<String, Object> doc = PnkUtf8.parseStrictToml(bytes, "pnk-anchors/1", "profile/anchors.toml");
        List<AnchorEntry> anchors = new ArrayList<>();
        if (doc.containsKey("anchor")) {
            Object arr = doc.get("anchor");
            if (!(arr instanceof List)) {
                throw new PnkException("schema:anchor", "`anchor` must be an array of tables");
            }
            List<?> items = (List<?>) arr;
            for (int i = 0; i < items.size(); i++) {
                Object item = items.get(i);
                if (!(item instanceof Map)) {
                    throw new PnkException("schema:anchor", "anchor entry must be a table");
                }
                Map<String, Object> t = (Map<String, Object>) item;
                String scope = "anchor[" + i + "]";
                String name = PnkUtf8.reqStr(t, "name", scope);
                String kindStr = PnkUtf8.reqStr(t, "kind", scope);
                Kind kind = Kind.parse(kindStr);
                if (kind == null) {
                    throw new PnkException("schema:anchor.kind", "unknown anchor kind: " + kindStr);
                }
                String module = PnkUtf8.optStr(t, "module", scope);
                if (module == null) {
                    module = "main";
                }
                String build = PnkUtf8.optStr(t, "build", scope);
                if (!t.containsKey("site")) {
                    throw new PnkException("schema:anchor.site", "missing `site`");
                }
                PatchSite site = PatchSite.parse(t.get("site"), scope);
                String expectStr = PnkUtf8.reqStr(t, "expect", scope);
                byte[] expect = PatchSite.parseHexBytes(expectStr);
                if (expect == null) {
                    throw new PnkException("schema:anchor.expect", "invalid hex bytes in `expect`");
                }
                int[] pattern = null;
                if (t.containsKey("pattern")) {
                    pattern = PatchSite.parsePattern(t.get("pattern"));
                    if (pattern == null) {
                        throw new PnkException("schema:anchor.pattern", "invalid byte pattern");
                    }
                }
                String abi = PnkUtf8.optStr(t, "abi", scope);
                String summary = PnkUtf8.optStr(t, "summary", scope);
                anchors.add(new AnchorEntry(name, kind, module, build, site, expect, pattern, abi, summary));
            }
        }
        if (capabilities != null && !capabilities.anchors() && !anchors.isEmpty()) {
            throw new PnkException("capability",
                    "profile/anchors.toml defines anchors but capabilities.anchors is false");
        }
        return new AnchorsManifest(anchors);
    }

    public List<AnchorEntry> anchors() {
        return anchors;
    }

    @Override
    public boolean equals(Object o) {
        if (this == o) {
            return true;
        }
        if (!(o instanceof AnchorsManifest)) {
            return false;
        }
        return anchors.equals(((AnchorsManifest) o).anchors);
    }

    @Override
    public int hashCode() {
        return anchors.hashCode();
    }
}
