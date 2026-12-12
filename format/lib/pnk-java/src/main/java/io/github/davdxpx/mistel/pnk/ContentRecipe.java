package io.github.davdxpx.mistel.pnk;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Set;

/** Parsed {@code content/*.toml} declarative recipe file ({@code format = "mistel-content-patch/1"}). Immutable. */
public final class ContentRecipe {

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
    private final List<Patch> patches;

    public ContentRecipe(String path, List<Patch> patches) {
        this.path = Objects.requireNonNull(path, "path");
        this.patches = Collections.unmodifiableList(new ArrayList<>(patches));
    }

    @SuppressWarnings("unchecked")
    public static ContentRecipe parse(String path, byte[] bytes) throws PnkException {
        Map<String, Object> doc = PnkUtf8.parseStrictToml(bytes, "mistel-content-patch/1", path);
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
                String kind = PnkUtf8.reqStr(t, "kind", scope);
                if (!CONTENT_KINDS.contains(kind)) {
                    throw new PnkException("schema:patch.kind", "unknown content patch kind: " + kind);
                }
                String target = PnkUtf8.reqStr(t, "target", scope);
                String expectFormat = PnkUtf8.optStr(t, "expect_format", scope);
                String expectSha256 = PnkUtf8.optStr(t, "expect_sha256", scope);
                if (expectFormat == null && expectSha256 == null) {
                    throw new PnkException("schema:patch",
                            scope + ": content patch must specify `expect_format` or `expect_sha256`");
                }
                patches.add(new Patch(id, when, kind, target, expectFormat, expectSha256));
            }
        }
        return new ContentRecipe(path, patches);
    }

    public String path() {
        return path;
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
        return path.equals(that.path) && patches.equals(that.patches);
    }

    @Override
    public int hashCode() {
        return Objects.hash(path, patches);
    }
}
