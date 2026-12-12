package io.github.davdxpx.mistel.pnk;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Map;
import java.util.Objects;

/** Parsed {@code display/screen.toml} ({@code format = "pnk-display/1"}). Immutable. */
public final class ScreenConfig {

    public enum Grade {
        FULL("full"),
        PILLARBOX_UI("pillarbox-ui"),
        THREE_D_ONLY("3d-only");

        private final String wireName;

        Grade(String wireName) {
            this.wireName = wireName;
        }

        public String wireName() {
            return wireName;
        }

        public static Grade parse(String s) {
            for (Grade g : values()) {
                if (g.wireName.equals(s)) {
                    return g;
                }
            }
            return null;
        }
    }

    private final double minAspect;
    private final double maxAspect;
    private final List<String> modes;
    private final Grade grade;
    private final boolean respectSafeInsets;
    private final String resolutionStrategy;
    private final String widerFovMode;
    private final String tallerFovMode;
    private final String uiMode;
    private final String engineRules;

    public ScreenConfig(double minAspect, double maxAspect, List<String> modes, Grade grade,
            boolean respectSafeInsets, String resolutionStrategy, String widerFovMode,
            String tallerFovMode, String uiMode, String engineRules) {
        this.minAspect = minAspect;
        this.maxAspect = maxAspect;
        this.modes = Collections.unmodifiableList(new ArrayList<>(modes));
        this.grade = Objects.requireNonNull(grade, "grade");
        this.respectSafeInsets = respectSafeInsets;
        this.resolutionStrategy = resolutionStrategy;
        this.widerFovMode = widerFovMode;
        this.tallerFovMode = tallerFovMode;
        this.uiMode = uiMode;
        this.engineRules = engineRules;
    }

    public static ScreenConfig parse(byte[] bytes) throws PnkException {
        Map<String, Object> doc = PnkUtf8.parseStrictToml(bytes, "pnk-display/1", "display/screen.toml");
        Map<String, Object> sup = PnkUtf8.reqTable(doc, "support", "display");
        Double minObj = PnkUtf8.optFiniteDouble(sup, "min_aspect", "support");
        if (minObj == null) {
            throw new PnkException("schema:support.min_aspect", "support.min_aspect is required");
        }
        Double maxObj = PnkUtf8.optFiniteDouble(sup, "max_aspect", "support");
        if (maxObj == null) {
            throw new PnkException("schema:support.max_aspect", "support.max_aspect is required");
        }
        double minAspect = minObj.doubleValue();
        double maxAspect = maxObj.doubleValue();
        if (minAspect <= 0.0 || minAspect > maxAspect) {
            throw new PnkException("schema:support", "require 0.0 < min_aspect <= max_aspect");
        }
        List<String> modes = PnkUtf8.optStrList(sup, "modes", "support");
        String gradeStr = PnkUtf8.reqStr(sup, "grade", "support");
        Grade grade = Grade.parse(gradeStr);
        if (grade == null) {
            throw new PnkException("schema:support.grade", "unknown display grade: " + gradeStr);
        }
        boolean respectSafeInsets = PnkUtf8.optBool(sup, "respect_safe_insets", true, "support");

        Map<String, Object> resTbl = PnkUtf8.optTable(doc, "resolution", "display");
        String resolutionStrategy = resTbl == null ? null : PnkUtf8.optStr(resTbl, "strategy", "resolution");

        Map<String, Object> camTbl = PnkUtf8.optTable(doc, "camera", "display");
        String widerFovMode = camTbl == null ? null : PnkUtf8.optStr(camTbl, "wider_fov_mode", "camera");
        String tallerFovMode = camTbl == null ? null : PnkUtf8.optStr(camTbl, "taller_fov_mode", "camera");

        Map<String, Object> uiTbl = PnkUtf8.optTable(doc, "ui", "display");
        String uiMode = uiTbl == null ? null : PnkUtf8.optStr(uiTbl, "mode", "ui");
        String engineRules = uiTbl == null ? null : PnkUtf8.optStr(uiTbl, "engine_rules", "ui");

        return new ScreenConfig(minAspect, maxAspect, modes, grade, respectSafeInsets,
                resolutionStrategy, widerFovMode, tallerFovMode, uiMode, engineRules);
    }

    public double minAspect() {
        return minAspect;
    }

    public double maxAspect() {
        return maxAspect;
    }

    public List<String> modes() {
        return modes;
    }

    public Grade grade() {
        return grade;
    }

    public boolean respectSafeInsets() {
        return respectSafeInsets;
    }

    public String resolutionStrategy() {
        return resolutionStrategy;
    }

    public String widerFovMode() {
        return widerFovMode;
    }

    public String tallerFovMode() {
        return tallerFovMode;
    }

    public String uiMode() {
        return uiMode;
    }

    public String engineRules() {
        return engineRules;
    }

    @Override
    public boolean equals(Object o) {
        if (this == o) {
            return true;
        }
        if (!(o instanceof ScreenConfig)) {
            return false;
        }
        ScreenConfig that = (ScreenConfig) o;
        return Double.compare(that.minAspect, minAspect) == 0
                && Double.compare(that.maxAspect, maxAspect) == 0
                && modes.equals(that.modes)
                && grade == that.grade
                && respectSafeInsets == that.respectSafeInsets
                && Objects.equals(resolutionStrategy, that.resolutionStrategy)
                && Objects.equals(widerFovMode, that.widerFovMode)
                && Objects.equals(tallerFovMode, that.tallerFovMode)
                && Objects.equals(uiMode, that.uiMode)
                && Objects.equals(engineRules, that.engineRules);
    }

    @Override
    public int hashCode() {
        return Objects.hash(minAspect, maxAspect, modes, grade, respectSafeInsets,
                resolutionStrategy, widerFovMode, tallerFovMode, uiMode, engineRules);
    }
}
