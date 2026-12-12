package io.github.davdxpx.mistel.pnk;

/**
 * Trust policy pairing built-in official release keys (Tier 1) and local trusted creator keys
 * (Tier 2).
 */
public final class TrustPolicy {

    private static final TrustPolicy EMPTY = new TrustPolicy(new TrustList(), new TrustList());

    private final TrustList official;
    private final TrustList trusted;

    public TrustPolicy(TrustList official, TrustList trusted) {
        this.official = official == null ? new TrustList() : official;
        this.trusted = trusted == null ? new TrustList() : trusted;
    }

    public static TrustPolicy empty() {
        return EMPTY;
    }

    public static TrustPolicy of(TrustList official, TrustList trusted) {
        return new TrustPolicy(official, trusted);
    }

    public static TrustPolicy withOfficialKey(String officialName, byte[] officialPublicKey, TrustList trusted) {
        TrustList off = new TrustList().trust(officialName, officialPublicKey);
        return new TrustPolicy(off, trusted);
    }

    public TrustList official() {
        return official;
    }

    public TrustList trusted() {
        return trusted;
    }
}
