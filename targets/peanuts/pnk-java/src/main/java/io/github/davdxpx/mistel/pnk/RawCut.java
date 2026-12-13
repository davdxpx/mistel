package io.github.davdxpx.mistel.pnk;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;
import java.util.Objects;

/**
 * One gated arbitrary machine-code cut ({@code [[raw_cut]]}) from {@code profile/patches.toml}.
 * Permitted only when {@code capabilities.raw_code_cuts = true} and gated by the 3-tier trust
 * model. Immutable.
 */
public final class RawCut {

    private final String id;
    private final String module;
    private final List<String> builds;
    private final PatchSite site;
    private final byte[] expect;
    private final byte[] bytes;
    private final String reason;
    private final String when;

    public RawCut(String id, String module, List<String> builds, PatchSite site, byte[] expect,
            byte[] bytes, String reason, String when) {
        this.id = id;
        this.module = Objects.requireNonNull(module, "module");
        this.builds = Collections.unmodifiableList(new ArrayList<>(builds));
        this.site = Objects.requireNonNull(site, "site");
        this.expect = Objects.requireNonNull(expect, "expect").clone();
        this.bytes = Objects.requireNonNull(bytes, "bytes").clone();
        this.reason = Objects.requireNonNull(reason, "reason");
        this.when = when;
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
        return expect.clone();
    }

    public byte[] bytes() {
        return bytes.clone();
    }

    public String reason() {
        return reason;
    }

    public String when() {
        return when;
    }

    @Override
    public boolean equals(Object o) {
        if (this == o) {
            return true;
        }
        if (!(o instanceof RawCut)) {
            return false;
        }
        RawCut that = (RawCut) o;
        return Objects.equals(id, that.id)
                && module.equals(that.module)
                && builds.equals(that.builds)
                && site.equals(that.site)
                && Arrays.equals(expect, that.expect)
                && Arrays.equals(bytes, that.bytes)
                && reason.equals(that.reason)
                && Objects.equals(when, that.when);
    }

    @Override
    public int hashCode() {
        int result = Objects.hash(id, module, builds, site, reason, when);
        result = 31 * result + Arrays.hashCode(expect);
        return 31 * result + Arrays.hashCode(bytes);
    }
}
