package io.github.davdxpx.mistel.pnk;

import java.util.Objects;

/**
 * Shader table resolution specification for a game build ({@code [builds."<ver>"].shaders}).
 * Supports {@code "base"}, {@code "base+<dir>"}, and {@code "standalone:<dir>"}. Immutable.
 */
public final class ShaderSpec {

    public enum Kind {
        BASE,
        BASE_PLUS,
        STANDALONE
    }

    private static final ShaderSpec BASE_INSTANCE = new ShaderSpec(Kind.BASE, null);

    private final Kind kind;
    private final String dir;

    private ShaderSpec(Kind kind, String dir) {
        this.kind = kind;
        this.dir = dir;
    }

    public static ShaderSpec base() {
        return BASE_INSTANCE;
    }

    public static ShaderSpec basePlus(String dir) throws PnkException {
        if (!PnkArchive.isValidEntryPath(dir, false) || "base".equals(dir)) {
            throw new PnkException("schema:builds.shaders", "invalid shader delta path: " + dir);
        }
        return new ShaderSpec(Kind.BASE_PLUS, dir);
    }

    public static ShaderSpec standalone(String dir) throws PnkException {
        if (!PnkArchive.isValidEntryPath(dir, false)) {
            throw new PnkException("schema:builds.shaders", "invalid standalone shader path: " + dir);
        }
        return new ShaderSpec(Kind.STANDALONE, dir);
    }

    public static ShaderSpec parse(String raw) throws PnkException {
        if ("base".equals(raw)) {
            return BASE_INSTANCE;
        }
        if (raw != null && raw.startsWith("base+")) {
            return basePlus(raw.substring("base+".length()));
        }
        if (raw != null && raw.startsWith("standalone:")) {
            return standalone(raw.substring("standalone:".length()));
        }
        throw new PnkException("schema:builds.shaders",
                "shaders must be \"base\", \"base+<dir>\", or \"standalone:<dir>\", got: " + raw);
    }

    public Kind kind() {
        return kind;
    }

    public String dir() {
        return dir;
    }

    @Override
    public boolean equals(Object o) {
        if (this == o) {
            return true;
        }
        if (!(o instanceof ShaderSpec)) {
            return false;
        }
        ShaderSpec that = (ShaderSpec) o;
        return kind == that.kind && Objects.equals(dir, that.dir);
    }

    @Override
    public int hashCode() {
        return Objects.hash(kind, dir);
    }

    @Override
    public String toString() {
        switch (kind) {
            case BASE:
                return "base";
            case BASE_PLUS:
                return "base+" + dir;
            default:
                return "standalone:" + dir;
        }
    }
}
