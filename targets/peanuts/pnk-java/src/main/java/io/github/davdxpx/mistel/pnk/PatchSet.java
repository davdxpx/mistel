package io.github.davdxpx.mistel.pnk;

import java.math.BigInteger;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Map;
import java.util.Objects;

/**
 * Parsed {@code profile/patches.toml} ({@code format = "patch-ops/1"}), holding typed patch
 * operations and gated {@code [[raw_cut]]} entries. Immutable.
 */
public final class PatchSet {

    private static final BigInteger MIN_I32 = BigInteger.valueOf(Integer.MIN_VALUE);
    private static final BigInteger MAX_I32 = BigInteger.valueOf(Integer.MAX_VALUE);

    private final List<PatchOp> ops;
    private final List<RawCut> rawCuts;

    public PatchSet(List<PatchOp> ops, List<RawCut> rawCuts) {
        this.ops = Collections.unmodifiableList(new ArrayList<>(ops));
        this.rawCuts = Collections.unmodifiableList(new ArrayList<>(rawCuts));
    }

    public static PatchSet parse(byte[] bytes) throws PnkException {
        Map<String, Object> doc = PnkUtf8.parseStrictToml(bytes, "patch-ops/1", "profile/patches.toml");
        List<PatchOp> ops = new ArrayList<>();
        for (String key : new String[] {"op", "patch"}) {
            List<Map<String, Object>> tables = collectTables(doc, key);
            for (int i = 0; i < tables.size(); i++) {
                ops.add(parseTypedOp(tables.get(i), key + "[" + i + "]"));
            }
        }
        List<RawCut> rawCuts = new ArrayList<>();
        List<Map<String, Object>> rawTables = collectTables(doc, "raw_cut");
        for (int i = 0; i < rawTables.size(); i++) {
            rawCuts.add(parseRawCut(rawTables.get(i), "raw_cut[" + i + "]"));
        }
        return new PatchSet(ops, rawCuts);
    }

    public static PatchSet parse(byte[] bytes, Capabilities capabilities) throws PnkException {
        PatchSet set = parse(bytes);
        if (!capabilities.typedPatches() && !set.ops.isEmpty()) {
            throw new PnkException("capability",
                    "profile/patches.toml contains typed patch ops but capabilities.typed_patches is false");
        }
        if (!capabilities.rawCodeCuts() && !set.rawCuts.isEmpty()) {
            throw new PnkException("capability",
                    "profile/patches.toml contains [[raw_cut]] but capabilities.raw_code_cuts is false");
        }
        return set;
    }

    @SuppressWarnings("unchecked")
    private static List<Map<String, Object>> collectTables(Map<String, Object> doc, String key)
            throws PnkException {
        if (!doc.containsKey(key)) {
            return Collections.emptyList();
        }
        Object v = doc.get(key);
        if (!(v instanceof List)) {
            throw new PnkException("schema:" + key, "`" + key + "` must be an array of tables");
        }
        List<?> arr = (List<?>) v;
        List<Map<String, Object>> out = new ArrayList<>(arr.size());
        for (Object item : arr) {
            if (!(item instanceof Map)) {
                throw new PnkException("schema:" + key, key + " entry must be a table");
            }
            out.add((Map<String, Object>) item);
        }
        return out;
    }

    private static List<String> parseBuildsFilter(Map<String, Object> t, String scope) throws PnkException {
        List<String> builds = new ArrayList<>(PnkUtf8.optStrList(t, "builds", scope));
        String single = PnkUtf8.optStr(t, "build", scope);
        if (single != null && !single.isEmpty() && !builds.contains(single)) {
            builds.add(single);
        }
        return builds;
    }

    private static int reqI32(Map<String, Object> t, String key, String scope) throws PnkException {
        BigInteger n = PatchSite.parseInteger(t.get(key));
        if (n != null && n.compareTo(MIN_I32) >= 0 && n.compareTo(MAX_I32) <= 0) {
            return n.intValue();
        }
        throw new PnkException("schema:" + scope + "." + key, scope + "." + key + " must be an i32");
    }

    private static float reqF32(Map<String, Object> t, String key, String scope) throws PnkException {
        Object v = t.get(key);
        double d;
        if (v instanceof Long) {
            d = ((Long) v).doubleValue();
        } else if (v instanceof Double) {
            d = ((Double) v).doubleValue();
        } else {
            throw new PnkException("schema:" + scope + "." + key, scope + "." + key + " must be a float");
        }
        float f = (float) d;
        if (!Float.isFinite(f)) {
            throw new PnkException("schema:" + scope + "." + key, scope + "." + key + " must be a finite f32");
        }
        return f;
    }

    private static boolean isRegInRange(String r, char prefix, int maxIdx) {
        if (r == null || r.length() < 2 || r.charAt(0) != prefix) {
            return false;
        }
        for (int i = 1; i < r.length(); i++) {
            char c = r.charAt(i);
            if (c < '0' || c > '9') {
                return false;
            }
        }
        try {
            int idx = Integer.parseInt(r.substring(1));
            return idx >= 0 && idx <= maxIdx;
        } catch (NumberFormatException e) {
            return false;
        }
    }

    private static PatchSite reqSite(Map<String, Object> t, String scope) throws PnkException {
        if (!t.containsKey("site")) {
            throw new PnkException("schema:" + scope + ".site", "missing `site`");
        }
        return PatchSite.parse(t.get("site"), scope);
    }

    private static byte[] reqExpect(Map<String, Object> t, String scope) throws PnkException {
        String s = PnkUtf8.reqStr(t, "expect", scope);
        byte[] b = PatchSite.parseHexBytes(s);
        if (b == null) {
            throw new PnkException("schema:" + scope + ".expect", "invalid hex byte string in `expect`");
        }
        return b;
    }

    private static PatchSite optSite(Map<String, Object> t, String scope) throws PnkException {
        return t.containsKey("site") ? PatchSite.parse(t.get("site"), scope) : null;
    }

    private static byte[] optExpect(Map<String, Object> t, String scope) throws PnkException {
        String s = PnkUtf8.optStr(t, "expect", scope);
        if (s == null) {
            return null;
        }
        byte[] b = PatchSite.parseHexBytes(s);
        if (b == null) {
            throw new PnkException("schema:" + scope + ".expect", "invalid hex byte string in `expect`");
        }
        return b;
    }

    @SuppressWarnings("unchecked")
    private static PatchOp parseTypedOp(Map<String, Object> t, String scope) throws PnkException {
        String opName = PnkUtf8.reqStr(t, "op", scope);
        PatchOp.Kind kind = PatchOp.Kind.parse(opName);
        if (kind == null) {
            throw new PnkException("schema:op", "unknown patch-ops/1 operation: " + opName);
        }
        String id = PnkUtf8.optStr(t, "id", scope);
        String module = PnkUtf8.optStr(t, "module", scope);
        if (module == null) {
            module = "main";
        }
        List<String> builds = parseBuildsFilter(t, scope);
        String when = PnkUtf8.optStr(t, "when", scope);

        switch (kind) {
            case NOP: {
                PatchSite site = reqSite(t, scope);
                byte[] expect = reqExpect(t, scope);
                Object cv = t.get("count");
                if (!(cv instanceof Long) || ((Long) cv).longValue() < 1L || ((Long) cv).longValue() > 8L) {
                    throw new PnkException("schema:op.count", "nop count must be 1..=8");
                }
                int count = ((Long) cv).intValue();
                return new PatchOp(kind, id, module, builds, site, expect, when,
                        count, 0, 0f, null, 0, null, null, null, null, null, 0f, 0f, null, null, 0L);
            }
            case RET_CONST: {
                PatchSite site = reqSite(t, scope);
                byte[] expect = reqExpect(t, scope);
                int value = reqI32(t, "value", scope);
                return new PatchOp(kind, id, module, builds, site, expect, when,
                        0, value, 0f, null, 0, null, null, null, null, null, 0f, 0f, null, null, 0L);
            }
            case MOV_IMM: {
                PatchSite site = reqSite(t, scope);
                byte[] expect = reqExpect(t, scope);
                String reg = PnkUtf8.reqStr(t, "reg", scope);
                if (!isRegInRange(reg, 'w', 28)) {
                    throw new PnkException("schema:op.reg", "mov_imm reg must be w0..w28, got: " + reg);
                }
                int value = reqI32(t, "value", scope);
                return new PatchOp(kind, id, module, builds, site, expect, when,
                        0, value, 0f, reg, 0, null, null, null, null, null, 0f, 0f, null, null, 0L);
            }
            case FMOV_CONST: {
                PatchSite site = reqSite(t, scope);
                byte[] expect = reqExpect(t, scope);
                String reg = PnkUtf8.reqStr(t, "reg", scope);
                if (!isRegInRange(reg, 's', 31)) {
                    throw new PnkException("schema:op.reg", "fmov_const reg must be s0..s31, got: " + reg);
                }
                float value = reqF32(t, "value", scope);
                return new PatchOp(kind, id, module, builds, site, expect, when,
                        0, 0, value, reg, 0, null, null, null, null, null, 0f, 0f, null, null, 0L);
            }
            case BRANCH_SKIP: {
                PatchSite site = reqSite(t, scope);
                byte[] expect = reqExpect(t, scope);
                Object dv = t.get("delta_insns");
                if (!(dv instanceof Long)) {
                    throw new PnkException("schema:op.delta_insns",
                            "branch_skip delta_insns must be in -64..=64 and non-zero");
                }
                long d = ((Long) dv).longValue();
                if (d < -64L || d > 64L || d == 0L) {
                    throw new PnkException("schema:op.delta_insns",
                            "branch_skip delta_insns must be in -64..=64 and non-zero");
                }
                return new PatchOp(kind, id, module, builds, site, expect, when,
                        0, 0, 0f, null, (int) d, null, null, null, null, null, 0f, 0f, null, null, 0L);
            }
            case FPS_INTERVAL: {
                PatchSite site = reqSite(t, scope);
                byte[] expect = reqExpect(t, scope);
                String mode = PnkUtf8.reqStr(t, "mode", scope);
                if (!"from_target_fps".equals(mode)) {
                    throw new PnkException("schema:op.mode", "unsupported fps_interval mode: " + mode);
                }
                return new PatchOp(kind, id, module, builds, site, expect, when,
                        0, 0, 0f, null, 0, mode, null, null, null, null, 0f, 0f, null, null, 0L);
            }
            case FPS_STEP: {
                PatchSite site = optSite(t, scope);
                byte[] expect = optExpect(t, scope);
                String stepKind = PnkUtf8.optStr(t, "step_kind", scope);
                Integer targetFps = null;
                if (t.containsKey("target_fps")) {
                    Object tv = t.get("target_fps");
                    if (!(tv instanceof Long) || ((Long) tv).longValue() < 1L || ((Long) tv).longValue() > 1000L) {
                        throw new PnkException("schema:op.target_fps", "target_fps must be 1..=1000");
                    }
                    targetFps = Integer.valueOf(((Long) tv).intValue());
                }
                List<Map<String, Object>> steps = new ArrayList<>();
                if (t.containsKey("steps")) {
                    Object sv = t.get("steps");
                    if (!(sv instanceof List)) {
                        throw new PnkException("schema:op.steps", "fps_step.steps must be an array of tables");
                    }
                    for (Object item : (List<?>) sv) {
                        if (!(item instanceof Map)) {
                            throw new PnkException("schema:op.steps", "each fps_step entry must be a table");
                        }
                        steps.add((Map<String, Object>) PnkUtf8.freezeToml(item));
                    }
                }
                if (steps.isEmpty() && stepKind == null) {
                    throw new PnkException("schema:op.fps_step", "fps_step requires `steps` or `step_kind`");
                }
                return new PatchOp(kind, id, module, builds, site, expect, when,
                        0, 0, 0f, null, 0, null, stepKind, targetFps, steps, null, 0f, 0f, null, null, 0L);
            }
            case ASPECT_FLOAT: {
                PatchSite site = reqSite(t, scope);
                byte[] expect = reqExpect(t, scope);
                String formulaStr = PnkUtf8.reqStr(t, "formula", scope);
                PatchOp.AspectFormula formula = PatchOp.AspectFormula.parse(formulaStr);
                if (formula == null) {
                    throw new PnkException("schema:op.formula", "unknown aspect_float formula: " + formulaStr);
                }
                return new PatchOp(kind, id, module, builds, site, expect, when,
                        0, 0, 0f, null, 0, null, null, null, null, formula, 0f, 0f, null, null, 0L);
            }
            case DRS_BOUND: {
                PatchSite site = reqSite(t, scope);
                byte[] expect = reqExpect(t, scope);
                float minScale = reqF32(t, "min_scale", scope);
                float maxScale = reqF32(t, "max_scale", scope);
                if (minScale <= 0.0f || minScale > maxScale || maxScale > 4.0f) {
                    throw new PnkException("schema:op.drs_bound",
                            "drs_bound requires 0.0 < min_scale <= max_scale <= 4.0");
                }
                return new PatchOp(kind, id, module, builds, site, expect, when,
                        0, 0, 0f, null, 0, null, null, null, null, null, minScale, maxScale, null, null, 0L);
            }
            case OBS_ANCHOR: {
                PatchSite site = reqSite(t, scope);
                byte[] expect = reqExpect(t, scope);
                String name = PnkUtf8.reqStr(t, "name", scope);
                return new PatchOp(kind, id, module, builds, site, expect, when,
                        0, 0, 0f, null, 0, null, null, null, null, null, 0f, 0f, name, null, 0L);
            }
            case ENGINE_RULE: {
                PatchSite site = optSite(t, scope);
                byte[] expect = optExpect(t, scope);
                String ruleName = PnkUtf8.reqStr(t, "rule_name", scope);
                Object ev = t.get("expected_count");
                if (!(ev instanceof Long) || ((Long) ev).longValue() < 0L
                        || ((Long) ev).longValue() > 0xFFFFFFFFL) {
                    throw new PnkException("schema:op.expected_count",
                            "engine_rule requires non-negative expected_count");
                }
                long expectedCount = ((Long) ev).longValue();
                return new PatchOp(kind, id, module, builds, site, expect, when,
                        0, 0, 0f, null, 0, null, null, null, null, null, 0f, 0f, null, ruleName, expectedCount);
            }
            default:
                throw new PnkException("schema:op", "unknown patch-ops/1 operation: " + opName);
        }
    }

    private static RawCut parseRawCut(Map<String, Object> t, String scope) throws PnkException {
        String id = PnkUtf8.optStr(t, "id", scope);
        String module = PnkUtf8.optStr(t, "module", scope);
        if (module == null) {
            module = "main";
        }
        List<String> builds = parseBuildsFilter(t, scope);
        PatchSite site = reqSite(t, scope);
        byte[] expect = reqExpect(t, scope);
        String bytesStr = PnkUtf8.reqStr(t, "bytes", scope);
        byte[] bytes = PatchSite.parseHexBytes(bytesStr);
        if (bytes == null) {
            throw new PnkException("schema:" + scope + ".bytes", "invalid hex byte string in `bytes`");
        }
        if (bytes.length % 4 != 0) {
            throw new PnkException("schema:" + scope + ".bytes",
                    "raw_cut `bytes` length must be a multiple of 4 bytes");
        }
        if (bytes.length != expect.length) {
            throw new PnkException("schema:" + scope + ".bytes",
                    "raw_cut `bytes` length must match `expect` length");
        }
        String reason = PnkUtf8.reqStr(t, "reason", scope);
        String when = PnkUtf8.optStr(t, "when", scope);
        return new RawCut(id, module, builds, site, expect, bytes, reason, when);
    }

    public List<PatchOp> ops() {
        return ops;
    }

    public List<RawCut> rawCuts() {
        return rawCuts;
    }

    @Override
    public boolean equals(Object o) {
        if (this == o) {
            return true;
        }
        if (!(o instanceof PatchSet)) {
            return false;
        }
        PatchSet that = (PatchSet) o;
        return ops.equals(that.ops) && rawCuts.equals(that.rawCuts);
    }

    @Override
    public int hashCode() {
        return Objects.hash(ops, rawCuts);
    }
}
