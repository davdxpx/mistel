package io.github.davdxpx.mistel.pnk;

import java.util.Objects;

/** Loader and unified shader chain ABI constraints from {@code [abi]} in {@code kit.toml}. Immutable. */
public final class AbiSpec {

    private final long coreApi;
    private final String minApp;
    private final long profileSchema;
    private final long shaderChain;

    public AbiSpec(long coreApi, String minApp, long profileSchema, long shaderChain) {
        this.coreApi = coreApi;
        this.minApp = Objects.requireNonNull(minApp, "minApp");
        this.profileSchema = profileSchema;
        this.shaderChain = shaderChain;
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
                && minApp.equals(that.minApp);
    }

    @Override
    public int hashCode() {
        return Objects.hash(coreApi, minApp, profileSchema, shaderChain);
    }

    @Override
    public String toString() {
        return "AbiSpec{coreApi=" + coreApi + ", minApp=" + minApp
                + ", profileSchema=" + profileSchema + ", shaderChain=" + shaderChain + "}";
    }
}
