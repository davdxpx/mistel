package io.github.davdxpx.mistel.pnk;

/**
 * Thrown when a .pnk archive, manifest, signature, digest, capability, or sub-document fails
 * validation. Every failure carries a stable machine-readable error code matching pnk/1.
 */
public final class PnkException extends Exception {

    private static final long serialVersionUID = 1L;

    private final String code;
    private final String detail;

    /**
     * Creates a new validation error.
     *
     * @param code stable error code such as "zip", "size", "path", "encoding", "toml", "format",
     *     "schema:...", "signature", "revoked", "digest", or "capability"
     * @param detail human-readable diagnostic message
     */
    public PnkException(String code, String detail) {
        super(code + ": " + detail);
        this.code = code;
        this.detail = detail;
    }

    /** Returns the stable machine-readable error code. */
    public String code() {
        return code;
    }

    /** Returns the diagnostic message without the leading code prefix. */
    public String detail() {
        return detail;
    }
}
