package io.github.davdxpx.mistel.pnk;

import java.util.Objects;

/** Declared canonical SHA-256 digest and update impact for one module in {@code [modules]}. Immutable. */
public final class ModuleDigest {

    private final String sha256;
    private final UpdateImpact impact;

    public ModuleDigest(String sha256, UpdateImpact impact) {
        this.sha256 = Objects.requireNonNull(sha256, "sha256");
        this.impact = Objects.requireNonNull(impact, "impact");
    }

    public String sha256() {
        return sha256;
    }

    public UpdateImpact impact() {
        return impact;
    }

    @Override
    public boolean equals(Object o) {
        if (this == o) {
            return true;
        }
        if (!(o instanceof ModuleDigest)) {
            return false;
        }
        ModuleDigest that = (ModuleDigest) o;
        return sha256.equals(that.sha256) && impact == that.impact;
    }

    @Override
    public int hashCode() {
        return Objects.hash(sha256, impact);
    }

    @Override
    public String toString() {
        return "ModuleDigest{sha256=" + sha256 + ", impact=" + impact.wireName() + "}";
    }
}
