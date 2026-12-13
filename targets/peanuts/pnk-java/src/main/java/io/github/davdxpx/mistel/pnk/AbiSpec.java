package io.github.davdxpx.mistel.pnk;

import java.util.Collections;
import java.util.List;
import java.util.Objects;

/**
 * Loader and unified shader chain ABI constraints from {@code [abi]} in {@code kit.toml}. Immutable.
 */
public final class AbiSpec {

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

    public AbiSpec(long coreApi, String minApp, long profileSchema, long shaderChain) {
        this(coreApi, minApp, profileSchema, shaderChain, null, Collections.<EngineHold>emptyList());
    }

    public AbiSpec(long coreApi, String minApp, long profileSchema, long shaderChain,
            Long engineBaseline, List<EngineHold> engineHolds) {
        this.coreApi = coreApi;
        this.minApp = Objects.requireNonNull(minApp, "minApp");
        this.profileSchema = profileSchema;
        this.shaderChain = shaderChain;
        this.engineBaseline = engineBaseline;
        this.engineHolds = engineHolds == null
                ? Collections.<EngineHold>emptyList()
                : Collections.unmodifiableList(new java.util.ArrayList<>(engineHolds));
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

    /** Returns true when {@code engineBaseline} lies inside {@code [floor, current]} (or is absent). */
    public boolean withinEpochWindow(long floor, long current) {
        if (engineBaseline == null) {
            return true;
        }
        long b = engineBaseline.longValue();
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
                && engineHolds.equals(that.engineHolds);
    }

    @Override
    public int hashCode() {
        return Objects.hash(coreApi, minApp, profileSchema, shaderChain, engineBaseline, engineHolds);
    }

    @Override
    public String toString() {
        return "AbiSpec{coreApi=" + coreApi + ", minApp=" + minApp
                + ", profileSchema=" + profileSchema + ", shaderChain=" + shaderChain
                + ", engineBaseline=" + engineBaseline + ", holds=" + engineHolds.size() + "}";
    }
}
