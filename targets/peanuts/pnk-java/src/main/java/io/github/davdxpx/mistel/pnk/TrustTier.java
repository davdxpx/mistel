package io.github.davdxpx.mistel.pnk;

/** Three-tier trust classification for a loaded .pnk kit (pnk/1 section 8.2). */
public enum TrustTier {
    OFFICIAL("official"),
    TRUSTED_CREATOR("trusted_creator"),
    LOCAL_UNSIGNED("local_unsigned");

    private final String wireName;

    TrustTier(String wireName) {
        this.wireName = wireName;
    }

    public String wireName() {
        return wireName;
    }
}
