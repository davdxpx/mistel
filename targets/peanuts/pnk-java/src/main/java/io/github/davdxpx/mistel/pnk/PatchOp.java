package io.github.davdxpx.mistel.pnk;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;
import java.util.Map;
import java.util.Objects;

/**
 * One typed patch operation from {@code profile/patches.toml} ({@code patch-ops/1}).
 * Covers the closed 14-operation vocabulary defined in pnk/1 section 7.1. Immutable.
 */
public final class PatchOp {

    public enum Kind {
        NOP("nop"),
        RET_CONST("ret_const"),
        MOV_IMM("mov_imm"),
        FMOV_CONST("fmov_const"),
        BRANCH_SKIP("branch_skip"),
        FPS_INTERVAL("fps_interval"),
        FPS_STEP("fps_step"),
        ASPECT_FLOAT("aspect_float"),
        DRS_BOUND("drs_bound"),
        OBS_ANCHOR("obs_anchor"),
        ENGINE_RULE("engine_rule"),
        FRAME_STEP("frame_step"),
        CODE_WORD("code_word"),
        OBS_ACTION("obs_action");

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

    public enum AspectFormula {
        RATIO("ratio"),
        INV_RATIO("inv_ratio"),
        WIDTH_PX("width_px"),
        HEIGHT_PX("height_px");

        private final String wireName;

        AspectFormula(String wireName) {
            this.wireName = wireName;
        }

        public String wireName() {
            return wireName;
        }

        public static AspectFormula parse(String s) {
            for (AspectFormula f : values()) {
                if (f.wireName.equals(s)) {
                    return f;
                }
            }
            return null;
        }
    }

    private final Kind kind;
    private final String id;
    private final String module;
    private final List<String> builds;
    private final PatchSite site;
    private final byte[] expect;
    private final String when;
    private final int count;
    private final int intValue;
    private final float floatValue;
    private final String reg;
    private final int deltaInsns;
    private final String mode;
    private final String stepKind;
    private final Integer targetFps;
    private final List<Map<String, Object>> steps;
    private final AspectFormula aspectFormula;
    private final float minScale;
    private final float maxScale;
    private final String anchorName;
    private final String ruleName;
    private final long expectedCount;

    PatchOp(Kind kind, String id, String module, List<String> builds, PatchSite site, byte[] expect,
            String when, int count, int intValue, float floatValue, String reg, int deltaInsns,
            String mode, String stepKind, Integer targetFps, List<Map<String, Object>> steps,
            AspectFormula aspectFormula, float minScale, float maxScale, String anchorName,
            String ruleName, long expectedCount) {
        this.kind = Objects.requireNonNull(kind, "kind");
        this.id = id;
        this.module = Objects.requireNonNull(module, "module");
        this.builds = Collections.unmodifiableList(new ArrayList<>(builds));
        this.site = site;
        this.expect = expect == null ? null : expect.clone();
        this.when = when;
        this.count = count;
        this.intValue = intValue;
        this.floatValue = floatValue;
        this.reg = reg;
        this.deltaInsns = deltaInsns;
        this.mode = mode;
        this.stepKind = stepKind;
        this.targetFps = targetFps;
        this.steps = steps == null ? Collections.<Map<String, Object>>emptyList()
                : Collections.unmodifiableList(new ArrayList<>(steps));
        this.aspectFormula = aspectFormula;
        this.minScale = minScale;
        this.maxScale = maxScale;
        this.anchorName = anchorName;
        this.ruleName = ruleName;
        this.expectedCount = expectedCount;
    }

    public Kind kind() {
        return kind;
    }

    public String id() {
        return id;
    }

    public String module() {
        return module;
    }

    public List<String> builds() {
        return builds;
    }

    public PatchSite site() {
        return site;
    }

    public byte[] expect() {
        return expect == null ? null : expect.clone();
    }

    public String when() {
        return when;
    }

    public int count() {
        return count;
    }

    public int intValue() {
        return intValue;
    }

    public float floatValue() {
        return floatValue;
    }

    public String reg() {
        return reg;
    }

    public int deltaInsns() {
        return deltaInsns;
    }

    public String mode() {
        return mode;
    }

    public String stepKind() {
        return stepKind;
    }

    public Integer targetFps() {
        return targetFps;
    }

    public List<Map<String, Object>> steps() {
        return steps;
    }

    public AspectFormula aspectFormula() {
        return aspectFormula;
    }

    public float minScale() {
        return minScale;
    }

    public float maxScale() {
        return maxScale;
    }

    public String anchorName() {
        return anchorName;
    }

    public String ruleName() {
        return ruleName;
    }

    public long expectedCount() {
        return expectedCount;
    }

    @Override
    public boolean equals(Object o) {
        if (this == o) {
            return true;
        }
        if (!(o instanceof PatchOp)) {
            return false;
        }
        PatchOp that = (PatchOp) o;
        return kind == that.kind
                && Objects.equals(id, that.id)
                && module.equals(that.module)
                && builds.equals(that.builds)
                && Objects.equals(site, that.site)
                && Arrays.equals(expect, that.expect)
                && Objects.equals(when, that.when)
                && count == that.count
                && intValue == that.intValue
                && Float.compare(that.floatValue, floatValue) == 0
                && Objects.equals(reg, that.reg)
                && deltaInsns == that.deltaInsns
                && Objects.equals(mode, that.mode)
                && Objects.equals(stepKind, that.stepKind)
                && Objects.equals(targetFps, that.targetFps)
                && steps.equals(that.steps)
                && aspectFormula == that.aspectFormula
                && Float.compare(that.minScale, minScale) == 0
                && Float.compare(that.maxScale, maxScale) == 0
                && Objects.equals(anchorName, that.anchorName)
                && Objects.equals(ruleName, that.ruleName)
                && expectedCount == that.expectedCount;
    }

    @Override
    public int hashCode() {
        int result = Objects.hash(kind, id, module, builds, site, when, count, intValue,
                floatValue, reg, deltaInsns, mode, stepKind, targetFps, steps, aspectFormula,
                minScale, maxScale, anchorName, ruleName, expectedCount);
        return 31 * result + Arrays.hashCode(expect);
    }
}
