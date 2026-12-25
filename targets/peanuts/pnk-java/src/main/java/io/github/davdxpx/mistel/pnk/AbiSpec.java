package io.github.davdxpx.mistel.pnk;

import java.util.ArrayList;
import java.util.Collections;
import java.util.HashSet;
import java.util.List;
import java.util.Objects;
import java.util.Set;

/**
 * Loader and unified shader chain ABI constraints from {@code [abi]} in {@code kit.toml}. Immutable.
 */
public final class AbiSpec {

    /** Maximum number of feature names allowed in {@code [abi].needs}. */
    public static final int MAX_NEEDS = 32;

    /** Explicit hold on a specific Core behavior epoch gate under {@code [abi].engine_holds}. */
    public static final class EngineHold {
        private final String gate;
        private final String reason;

        public EngineHold(String gate, String reason) {
            this.gate = Objects.requireNonNull(gate, "gate");
            this.reason = Objects.requireNonNull(reason, "reason");
        }

        public String gate() {
            return gate;
        }

        public String reason() {
            return reason;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) {
                return true;
            }
            if (!(o instanceof EngineHold)) {
                return false;
            }
            EngineHold that = (EngineHold) o;
            return gate.equals(that.gate) && reason.equals(that.reason);
        }

        @Override
        public int hashCode() {
            return Objects.hash(gate, reason);
        }

        @Override
        public String toString() {
            return "EngineHold{gate=" + gate + ", reason=" + reason + "}";
        }
    }

    private final long coreApi;
    private final String minApp;
    private final long profileSchema;
    private final long shaderChain;
    private final Long engineBaseline;
    private final List<EngineHold> engineHolds;
    private final List<String> needs;

    public AbiSpec(long coreApi, String minApp, long profileSchema, long shaderChain) {
        this(coreApi, minApp, profileSchema, shaderChain, null,
                Collections.<EngineHold>emptyList(), Collections.<String>emptyList());
    }

    public AbiSpec(long coreApi, String minApp, long profileSchema, long shaderChain,
            Long engineBaseline, List<EngineHold> engineHolds) {
        this(coreApi, minApp, profileSchema, shaderChain, engineBaseline, engineHolds,
                Collections.<String>emptyList());
    }

    public AbiSpec(long coreApi, String minApp, long profileSchema, long shaderChain,
            Long engineBaseline, List<EngineHold> engineHolds, List<String> needs) {
        this.coreApi = coreApi;
        this.minApp = Objects.requireNonNull(minApp, "minApp");
        this.profileSchema = profileSchema;
        this.shaderChain = shaderChain;
        this.engineBaseline = engineBaseline;
        this.engineHolds = engineHolds == null
                ? Collections.<EngineHold>emptyList()
                : Collections.unmodifiableList(new ArrayList<>(engineHolds));
        this.needs = needs == null
                ? Collections.<String>emptyList()
                : Collections.unmodifiableList(new ArrayList<>(needs));
    }

    /** Returns true when {@code name} is a valid {@code [abi].needs} feature identifier. */
    public static boolean isFeatureName(String name) {
        if (name == null || name.isEmpty() || name.length() > 64) {
            return false;
        }
        String[] parts = name.split("[.\\-_]", -1);
        for (String part : parts) {
            if (part.isEmpty()) {
                return false;
            }
            for (int i = 0; i < part.length(); i++) {
                char c = part.charAt(i);
                boolean ok = (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9');
                if (!ok) {
                    return false;
                }
            }
        }
        return true;
    }

    /** Validates {@code [abi].needs} bounds, identifiers, and uniqueness. */
    public static void checkNeeds(List<String> needs) throws PnkException {
        if (needs.size() > MAX_NEEDS) {
            throw new PnkException("schema:abi.needs",
                    "abi.needs exceeds maximum of " + MAX_NEEDS + " entries");
        }
        Set<String> seen = new HashSet<>();
        for (String name : needs) {
            if (!isFeatureName(name)) {
                throw new PnkException("schema:abi.needs",
                        "invalid feature name in abi.needs: " + name);
            }
            if (!seen.add(name)) {
                throw new PnkException("schema:abi.needs",
                        "duplicate feature name in abi.needs: " + name);
            }
        }
    }

    public long coreApi() {
        return coreApi;
    }

    public String minApp() {
        return minApp;
    }

    public long profileSchema() {
        return profileSchema;
    }

    public long shaderChain() {
        return shaderChain;
    }

    public Long engineBaseline() {
        return engineBaseline;
    }

    public List<EngineHold> engineHolds() {
        return engineHolds;
    }

    public List<String> needs() {
        return needs;
    }

    /**
     * Returns true when {@code engineBaseline} lies inside {@code [floor, current]}.
     * An omitted baseline behaves as {@code 0}, matching {@code pnk-format}.
     */
    public boolean withinEpochWindow(long floor, long current) {
        long b = engineBaseline == null ? 0L : engineBaseline.longValue();
        return b >= floor && b <= current;
    }

    @Override
    public boolean equals(Object o) {
        if (this == o) {
            return true;
        }
        if (!(o instanceof AbiSpec)) {
            return false;
        }
        AbiSpec that = (AbiSpec) o;
        return coreApi == that.coreApi
                && profileSchema == that.profileSchema
                && shaderChain == that.shaderChain
                && minApp.equals(that.minApp)
                && Objects.equals(engineBaseline, that.engineBaseline)
                && engineHolds.equals(that.engineHolds)
                && needs.equals(that.needs);
    }

    @Override
    public int hashCode() {
        return Objects.hash(coreApi, minApp, profileSchema, shaderChain, engineBaseline, engineHolds, needs);
    }

    @Override
    public String toString() {
        return "AbiSpec{coreApi=" + coreApi + ", minApp=" + minApp
                + ", profileSchema=" + profileSchema + ", shaderChain=" + shaderChain
                + ", engineBaseline=" + engineBaseline + ", holds=" + engineHolds.size()
                + ", needs=" + needs.size() + "}";
    }
}
