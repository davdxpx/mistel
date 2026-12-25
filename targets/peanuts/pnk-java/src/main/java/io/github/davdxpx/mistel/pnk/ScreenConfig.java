package io.github.davdxpx.mistel.pnk;

import java.util.ArrayList;
import java.util.Arrays;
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

    /** Replay-level quad cover/fit rule under {@code [[replay_rules]]}. */
    public static final class ReplayRule {
        private final String name;
        private final List<String> vsHashes;
        private final String action;

        public ReplayRule(String name, List<String> vsHashes, String action) {
            this.name = Objects.requireNonNull(name, "name");
            this.vsHashes = Collections.unmodifiableList(new ArrayList<>(vsHashes));
            this.action = Objects.requireNonNull(action, "action");
        }

        public String name() {
            return name;
        }

        public List<String> vsHashes() {
            return vsHashes;
        }

        public String action() {
            return action;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) {
                return true;
            }
            if (!(o instanceof ReplayRule)) {
                return false;
            }
            ReplayRule that = (ReplayRule) o;
            return name.equals(that.name) && vsHashes.equals(that.vsHashes) && action.equals(that.action);
        }

        @Override
        public int hashCode() {
            return Objects.hash(name, vsHashes, action);
        }
    }

    private final double minAspect;
    private final double maxAspect;
    private final List<String> modes;
    private final Grade grade;
    private final boolean respectSafeInsets;
    private final boolean halfAspect;
    private final String resolutionStrategy;
    private final int[] baseHandheld;
    private final int[] baseDocked;
    private final int align;
    private final String resolutionAnchor;
    private final String widerFovMode;
    private final String tallerFovMode;
    private final boolean unconstrainAspect;
    private final String movies;
    private final String uiMode;
    private final String engineRules;
    private final double safeAreaMarginPct;
    private final List<ReplayRule> replayRules;

    public ScreenConfig(double minAspect, double maxAspect, List<String> modes, Grade grade,
            boolean respectSafeInsets, String resolutionStrategy, String widerFovMode,
            String tallerFovMode, String uiMode, String engineRules) {
        this(minAspect, maxAspect, modes, grade, respectSafeInsets, resolutionStrategy,
                new int[] {1280, 720}, new int[] {1920, 1080}, 8, null,
                widerFovMode, tallerFovMode, true, null, uiMode, engineRules, 0.0,
                Collections.<ReplayRule>emptyList());
    }

    public ScreenConfig(double minAspect, double maxAspect, List<String> modes, Grade grade,
            boolean respectSafeInsets, String resolutionStrategy, int[] baseHandheld, int[] baseDocked,
            int align, String resolutionAnchor, String widerFovMode, String tallerFovMode,
            boolean unconstrainAspect, String movies, String uiMode, String engineRules,
            double safeAreaMarginPct, List<ReplayRule> replayRules) {
        this(minAspect, maxAspect, modes, grade, respectSafeInsets, false, resolutionStrategy,
                baseHandheld, baseDocked, align, resolutionAnchor, widerFovMode, tallerFovMode,
                unconstrainAspect, movies, uiMode, engineRules, safeAreaMarginPct, replayRules);
    }

    public ScreenConfig(double minAspect, double maxAspect, List<String> modes, Grade grade,
            boolean respectSafeInsets, boolean halfAspect, String resolutionStrategy,
            int[] baseHandheld, int[] baseDocked, int align, String resolutionAnchor,
            String widerFovMode, String tallerFovMode, boolean unconstrainAspect, String movies,
            String uiMode, String engineRules, double safeAreaMarginPct,
            List<ReplayRule> replayRules) {
        this.minAspect = minAspect;
        this.maxAspect = maxAspect;
        this.modes = Collections.unmodifiableList(new ArrayList<>(modes));
        this.grade = Objects.requireNonNull(grade, "grade");
        this.respectSafeInsets = respectSafeInsets;
        this.halfAspect = halfAspect;
        this.resolutionStrategy = resolutionStrategy;
        this.baseHandheld = baseHandheld.clone();
        this.baseDocked = baseDocked.clone();
        this.align = align;
        this.resolutionAnchor = resolutionAnchor;
        this.widerFovMode = widerFovMode;
        this.tallerFovMode = tallerFovMode;
        this.unconstrainAspect = unconstrainAspect;
        this.movies = movies;
        this.uiMode = uiMode;
        this.engineRules = engineRules;
        this.safeAreaMarginPct = safeAreaMarginPct;
        this.replayRules = Collections.unmodifiableList(new ArrayList<>(replayRules));
    }

    private static int[] optResPair(Map<String, Object> t, String key, int[] def, String scope)
            throws PnkException {
        if (!t.containsKey(key)) {
            return def;
        }
        Object raw = t.get(key);
        if (!(raw instanceof List)) {
            throw new PnkException("schema:" + scope + "." + key,
                    scope + "." + key + " must be a 2-element integer array");
        }
        List<?> arr = (List<?>) raw;
        if (arr.size() != 2) {
            throw new PnkException("schema:" + scope + "." + key,
                    scope + "." + key + " must contain exactly [width, height]");
        }
        int[] out = new int[2];
        for (int i = 0; i < 2; i++) {
            Object item = arr.get(i);
            if (!(item instanceof Long)) {
                throw new PnkException("schema:" + scope + "." + key,
                        scope + "." + key + "[" + i + "] must be an integer in 1..16384");
            }
            long v = ((Long) item).longValue();
            if (v < 1 || v > 16384) {
                throw new PnkException("schema:" + scope + "." + key,
                        scope + "." + key + "[" + i + "] must be an integer in 1..16384");
            }
            out[i] = (int) v;
        }
        return out;
    }

    private static int optAlign(Map<String, Object> t, String key, int def, String scope) throws PnkException {
        if (!t.containsKey(key)) {
            return def;
        }
        Object raw = t.get(key);
        if (!(raw instanceof Long)) {
            throw new PnkException("schema:" + scope + "." + key,
                    scope + "." + key + " must be an integer in 1..256");
        }
        long v = ((Long) raw).longValue();
        if (v < 1 || v > 256) {
            throw new PnkException("schema:" + scope + "." + key,
                    scope + "." + key + " must be an integer in 1..256");
        }
        return (int) v;
    }

    @SuppressWarnings("unchecked")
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
        boolean halfAspect = PnkUtf8.optBool(sup, "half_aspect", false, "support");

        Map<String, Object> resTbl = PnkUtf8.optTable(doc, "resolution", "display");
        String resolutionStrategy = resTbl == null ? null : PnkUtf8.optStr(resTbl, "strategy", "resolution");
        int[] baseHandheld = resTbl == null ? new int[] {1280, 720}
                : optResPair(resTbl, "base_handheld", new int[] {1280, 720}, "resolution");
        int[] baseDocked = resTbl == null ? new int[] {1920, 1080}
                : optResPair(resTbl, "base_docked", new int[] {1920, 1080}, "resolution");
        int align = resTbl == null ? 8 : optAlign(resTbl, "align", 8, "resolution");
        String resolutionAnchor = resTbl == null ? null : PnkUtf8.optStr(resTbl, "anchor", "resolution");

        Map<String, Object> camTbl = PnkUtf8.optTable(doc, "camera", "display");
        String widerFovMode = camTbl == null ? null : PnkUtf8.optStr(camTbl, "wider_fov_mode", "camera");
        String tallerFovMode = camTbl == null ? null : PnkUtf8.optStr(camTbl, "taller_fov_mode", "camera");
        boolean unconstrainAspect = camTbl == null || PnkUtf8.optBool(camTbl, "unconstrain_aspect", true, "camera");
        String movies = camTbl == null ? null : PnkUtf8.optStr(camTbl, "movies", "camera");
        if (movies != null && !"aspect_fit".equals(movies) && !"cover".equals(movies)) {
            throw new PnkException("schema:camera.movies",
                    "unknown camera.movies mode \"" + movies + "\" (expected \"aspect_fit\" or \"cover\")");
        }

        Map<String, Object> uiTbl = PnkUtf8.optTable(doc, "ui", "display");
        String uiMode = uiTbl == null ? null : PnkUtf8.optStr(uiTbl, "mode", "ui");
        double safeAreaMarginPct = 0.0;
        String engineRules = null;
        if (uiTbl != null) {
            Double marginObj = PnkUtf8.optFiniteDouble(uiTbl, "safe_area_margin_pct", "ui");
            safeAreaMarginPct = marginObj == null ? 0.0 : marginObj.doubleValue();
            if (safeAreaMarginPct < 0.0 || safeAreaMarginPct > 25.0) {
                throw new PnkException("schema:ui.safe_area_margin_pct",
                        "ui.safe_area_margin_pct must be within 0.0..=25.0");
            }
            engineRules = PnkUtf8.optStr(uiTbl, "engine_rules", "ui");
            if (engineRules != null) {
                if (!PnkArchive.isValidEntryPath(engineRules, false)) {
                    throw new PnkException("schema:ui.engine_rules",
                            "invalid ui.engine_rules path: " + engineRules);
                }
                if (PnkArchive.isForbiddenExtension(engineRules)) {
                    throw new PnkException("forbidden",
                            "forbidden game or key file in ui.engine_rules: " + engineRules);
                }
            }
        }

        List<ReplayRule> replayRules = new ArrayList<>();
        if (doc.containsKey("replay_rules")) {
            Object raw = doc.get("replay_rules");
            if (!(raw instanceof List)) {
                throw new PnkException("schema:replay_rules", "`replay_rules` must be an array of tables");
            }
            List<?> items = (List<?>) raw;
            for (int i = 0; i < items.size(); i++) {
                Object item = items.get(i);
                if (!(item instanceof Map)) {
                    throw new PnkException("schema:replay_rules", "entry must be a table");
                }
                Map<String, Object> t = (Map<String, Object>) item;
                String scope = "replay_rules[" + i + "]";
                String name = PnkUtf8.reqStr(t, "name", scope);
                List<String> vsHashes = PnkUtf8.optStrList(t, "vs_hashes", scope);
                String action = PnkUtf8.reqStr(t, "action", scope);
                if (!"cover".equals(action) && !"center_16_9".equals(action)) {
                    throw new PnkException("schema:replay_rules.action",
                            scope + ": unknown replay action: " + action);
                }
                replayRules.add(new ReplayRule(name, vsHashes, action));
            }
        }

        return new ScreenConfig(minAspect, maxAspect, modes, grade, respectSafeInsets, halfAspect,
                resolutionStrategy, baseHandheld, baseDocked, align, resolutionAnchor,
                widerFovMode, tallerFovMode, unconstrainAspect, movies, uiMode, engineRules,
                safeAreaMarginPct, replayRules);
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

    public boolean halfAspect() {
        return halfAspect;
    }

    public String resolutionStrategy() {
        return resolutionStrategy;
    }

    public int[] baseHandheld() {
        return baseHandheld.clone();
    }

    public int[] baseDocked() {
        return baseDocked.clone();
    }

    public int align() {
        return align;
    }

    public String resolutionAnchor() {
        return resolutionAnchor;
    }

    public String widerFovMode() {
        return widerFovMode;
    }

    public String tallerFovMode() {
        return tallerFovMode;
    }

    public boolean unconstrainAspect() {
        return unconstrainAspect;
    }

    public String movies() {
        return movies;
    }

    public String uiMode() {
        return uiMode;
    }

    public String engineRules() {
        return engineRules;
    }

    public double safeAreaMarginPct() {
        return safeAreaMarginPct;
    }

    public List<ReplayRule> replayRules() {
        return replayRules;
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
                && halfAspect == that.halfAspect
                && Objects.equals(resolutionStrategy, that.resolutionStrategy)
                && Arrays.equals(baseHandheld, that.baseHandheld)
                && Arrays.equals(baseDocked, that.baseDocked)
                && align == that.align
                && Objects.equals(resolutionAnchor, that.resolutionAnchor)
                && Objects.equals(widerFovMode, that.widerFovMode)
                && Objects.equals(tallerFovMode, that.tallerFovMode)
                && unconstrainAspect == that.unconstrainAspect
                && Objects.equals(movies, that.movies)
                && Objects.equals(uiMode, that.uiMode)
                && Objects.equals(engineRules, that.engineRules)
                && Double.compare(that.safeAreaMarginPct, safeAreaMarginPct) == 0
                && replayRules.equals(that.replayRules);
    }

    @Override
    public int hashCode() {
        return Objects.hash(minAspect, maxAspect, modes, grade, respectSafeInsets, halfAspect,
                resolutionStrategy, Arrays.hashCode(baseHandheld), Arrays.hashCode(baseDocked),
                align, resolutionAnchor, widerFovMode, tallerFovMode, unconstrainAspect,
                movies, uiMode, engineRules, safeAreaMarginPct, replayRules);
    }
}
