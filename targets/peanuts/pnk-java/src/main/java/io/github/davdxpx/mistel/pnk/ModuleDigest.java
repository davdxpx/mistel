package io.github.davdxpx.mistel.pnk;

import java.util.Objects;

/** Declared canonical SHA-256 digest and update impact for one module in {@code [modules]}. Immutable. */
public final class ModuleDigest {

    private final String sha256;
    private final UpdateImpact impact;
    private final String codeSha256;

    public ModuleDigest(String sha256, UpdateImpact impact) {
        this(sha256, impact, null);
    }

    /**
     * @param codeSha256 optional digest of the part of the module whose change needs the rewriter (for
     *     {@code display}: the {@code [resolution]} and {@code [camera]} tables); {@code null} when not declared
     */
    public ModuleDigest(String sha256, UpdateImpact impact, String codeSha256) {
        this.sha256 = Objects.requireNonNull(sha256, "sha256");
        this.impact = Objects.requireNonNull(impact, "impact");
        this.codeSha256 = codeSha256;
    }

    public String sha256() {
        return sha256;
    }

    public UpdateImpact impact() {
        return impact;
    }

    /** The optional {@code code_sha256}, or {@code null}. */
    public String codeSha256() {
        return codeSha256;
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
        return sha256.equals(that.sha256) && impact == that.impact && Objects.equals(codeSha256, that.codeSha256);
    }

    @Override
    public int hashCode() {
        return Objects.hash(sha256, impact, codeSha256);
    }

    @Override
    public String toString() {
        return "ModuleDigest{sha256=" + sha256 + ", impact=" + impact.wireName() + "}";
    }
}
