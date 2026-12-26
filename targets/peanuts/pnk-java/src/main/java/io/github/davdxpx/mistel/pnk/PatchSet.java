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
            case FRAME_STEP: {
                PatchSite site = reqSite(t, scope);
                byte[] expect = reqExpect(t, scope);
                if (expect.length == 0 || expect.length % 4 != 0) {
                    throw new PnkException("schema:op.expect",
                            "frame_step expect length must be a positive multiple of 4 bytes");
                }
                String mode = PnkUtf8.reqStr(t, "mode", scope);
                if (!("vsync_hold".equals(mode) || "elapsed_clock".equals(mode)
                        || "interval_floor".equals(mode) || "fixed_step".equals(mode))) {
                    throw new PnkException("schema:op.mode", "unsupported frame_step mode: " + mode);
                }
                Integer targetFps = null;
                if (t.containsKey("target_fps")) {
                    Object tv = t.get("target_fps");
                    if (!(tv instanceof Long) || ((Long) tv).longValue() < 1L || ((Long) tv).longValue() > 240L) {
                        throw new PnkException("schema:op.target_fps", "frame_step target_fps must be 1..=240");
                    }
                    targetFps = Integer.valueOf(((Long) tv).intValue());
                }
                if (t.containsKey("hold_vsyncs") && !(t.get("hold_vsyncs") instanceof Boolean)) {
                    throw new PnkException("schema:op.hold_vsyncs", "frame_step hold_vsyncs must be a boolean");
                }
                String stateSlot = PnkUtf8.optStr(t, "state_slot", scope);
                if (stateSlot != null && stateSlot.trim().isEmpty()) {
                    throw new PnkException("schema:op.state_slot", "frame_step state_slot must be non-empty");
                }
                return new PatchOp(kind, id, module, builds, site, expect, when,
                        0, 0, 0f, null, 0, mode, null, targetFps, null, null, 0f, 0f, stateSlot, null, 0L);
            }
            case CODE_WORD: {
                PatchSite site = reqSite(t, scope);
                if (site.kind() == PatchSite.Kind.OFFSET && (site.offset() % 4L) != 0L) {
                    throw new PnkException("schema:op.site", "code_word site offset must be 4-byte aligned");
                }
                byte[] expect = reqExpect(t, scope);
                if (expect.length < 4 || expect.length > 64 || expect.length % 4 != 0) {
                    throw new PnkException("schema:op.expect",
                            "code_word expect length must be 4..=64 bytes and a multiple of 4");
                }
                String replaceStr = PnkUtf8.reqStr(t, "replace", scope);
                byte[] replace = PatchSite.parseHexBytes(replaceStr);
                if (replace == null || replace.length % 4 != 0 || replace.length != expect.length) {
                    throw new PnkException("schema:op.replace",
                            "code_word replace must be hex bytes matching expect length (multiple of 4)");
                }
                return new PatchOp(kind, id, module, builds, site, expect, when,
                        0, 0, 0f, null, 0, null, null, null, null, null, 0f, 0f, null, null, 0L);
            }
            case OBS_ACTION: {
                PatchSite site = reqSite(t, scope);
                if (site.kind() == PatchSite.Kind.OFFSET && (site.offset() % 4L) != 0L) {
                    throw new PnkException("schema:op.site", "obs_action site offset must be 4-byte aligned");
                }
                byte[] expect = reqExpect(t, scope);
                if (expect.length == 0 || expect.length % 4 != 0) {
                    throw new PnkException("schema:op.expect",
                            "obs_action expect length must be a positive multiple of 4 bytes");
                }
                String action = PnkUtf8.reqStr(t, "action", scope);
                if (!("tls_float_scale".equals(action) || "array_clamp".equals(action)
                        || "reg_float_scale".equals(action) || "mem_float_clamp".equals(action))) {
                    throw new PnkException("schema:op.action", "unknown obs_action kind: " + action);
                }
                String reg = PnkUtf8.reqStr(t, "reg", scope);
                long offset = 0L;
                if (t.containsKey("offset")) {
                    BigInteger n = PatchSite.parseInteger(t.get("offset"));
                    if (n == null || n.signum() < 0 || n.compareTo(BigInteger.valueOf(0xFFFFFFFFL)) > 0) {
                        throw new PnkException("schema:op.offset", "obs_action offset must be a non-negative u32");
                    }
                    offset = n.longValue();
                }
                if ("reg_float_scale".equals(action)) {
                    if (!isRegInRange(reg, 's', 31)) {
                        throw new PnkException("schema:op.reg",
                                "obs_action reg_float_scale reg must be s0..s31, got: " + reg);
                    }
                    if (offset != 0L) {
                        throw new PnkException("schema:op.offset",
                                "obs_action reg_float_scale offset must be omitted or 0");
                    }
                } else if (!isRegInRange(reg, 'x', 28)) {
                    throw new PnkException("schema:op.reg",
                            "obs_action " + action + " reg must be x0..x28, got: " + reg);
                }
                if (t.containsKey("count")) {
                    Object cv = t.get("count");
                    if (!(cv instanceof Long) || ((Long) cv).longValue() < 1L || ((Long) cv).longValue() > 32L) {
                        throw new PnkException("schema:op.count", "obs_action count must be 1..=32");
                    }
                }
                if (t.containsKey("stride")) {
                    Object sv = t.get("stride");
                    if (!(sv instanceof Long) || ((Long) sv).longValue() < 4L || ((Long) sv).longValue() > 256L
                            || (((Long) sv).longValue() % 4L) != 0L) {
                        throw new PnkException("schema:op.stride",
                                "obs_action stride must be 4..=256 and a multiple of 4");
                    }
                }
                Float scale = t.containsKey("scale") ? Float.valueOf(reqF32(t, "scale", scope)) : null;
                if (scale != null && scale.floatValue() <= 0.0f) {
                    throw new PnkException("schema:op.scale", "obs_action scale must be > 0.0");
                }
                Float min = t.containsKey("min") ? Float.valueOf(reqF32(t, "min", scope)) : null;
                Float max = t.containsKey("max") ? Float.valueOf(reqF32(t, "max", scope)) : null;
                if (min != null && max != null && min.floatValue() > max.floatValue()) {
                    throw new PnkException("schema:op.max", "obs_action requires min <= max");
                }
                if (("tls_float_scale".equals(action) || "reg_float_scale".equals(action)) && scale == null) {
                    throw new PnkException("schema:op.scale", "obs_action " + action + " requires `scale`");
                }
                if (("array_clamp".equals(action) || "mem_float_clamp".equals(action))
                        && scale == null && min == null && max == null) {
                    throw new PnkException("schema:op.obs_action",
                            "obs_action " + action + " requires at least one of scale, min, or max");
                }
                String anchor = PnkUtf8.optStr(t, "anchor", scope);
                if (anchor != null && anchor.trim().isEmpty()) {
                    throw new PnkException("schema:op.anchor", "obs_action anchor must be non-empty");
                }
                if (t.containsKey("load_adaptive")) {
                    Object laObj = t.get("load_adaptive");
                    if (!(laObj instanceof Map)) {
                        throw new PnkException("schema:" + scope + ".load_adaptive",
                                "load_adaptive must be a table");
                    }
                    Map<String, Object> la = (Map<String, Object>) laObj;
                    String metric = PnkUtf8.reqStr(la, "metric", scope + ".load_adaptive");
                    if (!("gpu_ms".equals(metric) || "frame_ms".equals(metric) || "fps_ratio".equals(metric))) {
                        throw new PnkException("schema:" + scope + ".load_adaptive.metric",
                                "unknown load_adaptive metric: " + metric);
                    }
                    float low = reqF32(la, "low", scope + ".load_adaptive");
                    float high = reqF32(la, "high", scope + ".load_adaptive");
                    float minScale = reqF32(la, "min_scale", scope + ".load_adaptive");
                    if (low >= high) {
                        throw new PnkException("schema:" + scope + ".load_adaptive",
                                "load_adaptive requires low < high");
                    }
                    if (minScale <= 0.0f || minScale > 1.0f) {
                        throw new PnkException("schema:" + scope + ".load_adaptive.min_scale",
                                "load_adaptive min_scale must be in (0.0, 1.0]");
                    }
                }
                return new PatchOp(kind, id, module, builds, site, expect, when,
                        0, 0, 0f, reg, 0, action, null, null, null, null, 0f, 0f, anchor, null, offset);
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
