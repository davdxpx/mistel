package io.github.davdxpx.mistel.pnk;

/**
 * Granular update impact class ordered strictly from lowest to highest rebuild cost:
 * {@code NONE < META < PLAY < CONTENT < SHADERS < CODE}.
 */
public enum UpdateImpact {
    NONE("none"),
    META("meta"),
    PLAY("play"),
    CONTENT("content"),
    SHADERS("shaders"),
    CODE("code");

    private final String wireName;

    UpdateImpact(String wireName) {
        this.wireName = wireName;
    }

    public String wireName() {
        return wireName;
    }

    public static UpdateImpact parse(String s) {
        if ("meta".equals(s)) {
            return META;
        }
        if ("play".equals(s)) {
            return PLAY;
        }
        if ("content".equals(s)) {
            return CONTENT;
        }
        if ("shaders".equals(s)) {
            return SHADERS;
        }
        if ("code".equals(s)) {
            return CODE;
        }
        return null;
    }

    public static UpdateImpact max(UpdateImpact a, UpdateImpact b) {
        return a.ordinal() >= b.ordinal() ? a : b;
    }

    public boolean isHigherThan(UpdateImpact other) {
        return this.ordinal() > other.ordinal();
    }

    public static UpdateImpact defaultForModule(String module) {
        if ("compat".equals(module)) {
            return META;
        }
        if ("seeds".equals(module) || "presets".equals(module) || "ux".equals(module)) {
            return PLAY;
        }
        if ("content".equals(module) || "display".equals(module)) {
            return CONTENT;
        }
        if ("shaders".equals(module)) {
            return SHADERS;
        }
        return CODE;
    }
}
