package io.github.davdxpx.mistel.pnk;

import java.util.Objects;

/** Per-version build entry under {@code [builds."<ver>"]} in {@code kit.toml}. Immutable. */
public final class BuildEntry {

    public enum Status {
        VERIFIED("verified"),
        SUPPORTED("supported"),
        EXPERIMENTAL("experimental"),
        UNTESTED("untested"),
        BROKEN("broken");

        private final String wireName;

        Status(String wireName) {
            this.wireName = wireName;
        }

        public String wireName() {
            return wireName;
        }

        public static Status parse(String s) {
            for (Status st : values()) {
                if (st.wireName.equals(s)) {
                    return st;
                }
            }
            return null;
        }
    }

    private final String version;
    private final String main;
    private final String sdk;
    private final Status status;
    private final ShaderSpec shaders;
    private final String seeds;

    public BuildEntry(String version, String main, String sdk, Status status, ShaderSpec shaders, String seeds) {
        this.version = Objects.requireNonNull(version, "version");
        this.main = Objects.requireNonNull(main, "main");
        this.sdk = sdk;
        this.status = Objects.requireNonNull(status, "status");
        this.shaders = Objects.requireNonNull(shaders, "shaders");
        this.seeds = seeds;
    }

    public String version() {
        return version;
    }

    public String main() {
        return main;
    }

    public String sdk() {
        return sdk;
    }

    public Status status() {
        return status;
    }

    public ShaderSpec shaders() {
        return shaders;
    }

    public String seeds() {
        return seeds;
    }

    @Override
    public boolean equals(Object o) {
        if (this == o) {
            return true;
        }
        if (!(o instanceof BuildEntry)) {
            return false;
        }
        BuildEntry that = (BuildEntry) o;
        return version.equals(that.version)
                && main.equals(that.main)
                && Objects.equals(sdk, that.sdk)
                && status == that.status
                && shaders.equals(that.shaders)
                && Objects.equals(seeds, that.seeds);
    }

    @Override
    public int hashCode() {
        return Objects.hash(version, main, sdk, status, shaders, seeds);
    }

    @Override
    public String toString() {
        return "BuildEntry{version=" + version + ", main=" + main + ", status=" + status.wireName()
                + ", shaders=" + shaders + "}";
    }
}
