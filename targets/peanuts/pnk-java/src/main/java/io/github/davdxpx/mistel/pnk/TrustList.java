package io.github.davdxpx.mistel.pnk;

import java.util.ArrayList;
import java.util.Base64;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;

/**
 * Mistel trust list ({@code format = "mncf-keys/1"}) holding trusted Ed25519 public keys by
 * display name and revoked 16-hex key IDs.
 */
public final class TrustList {

    public static final class KeyEntry {
        private final String name;
        private final byte[] publicKey;

        KeyEntry(String name, byte[] publicKey) {
            this.name = name;
            this.publicKey = publicKey.clone();
        }

        public String name() {
            return name;
        }

        public byte[] publicKey() {
            return publicKey.clone();
        }

        byte[] rawPublicKey() {
            return publicKey;
        }
    }

    private final Map<String, List<KeyEntry>> keys = new LinkedHashMap<>();
    private final Set<String> revoked = new LinkedHashSet<>();

    public TrustList() {
    }

    public static String keyId(byte[] publicKey) {
        if (publicKey == null || publicKey.length != 32) {
            throw new IllegalArgumentException("Ed25519 public key must be 32 bytes");
        }
        return PnkUtf8.sha256Hex(publicKey).substring(0, 16);
    }

    public TrustList trust(String name, byte[] publicKey) {
        if (name == null || name.isEmpty()) {
            throw new IllegalArgumentException("key name must be non-empty");
        }
        if (publicKey == null || publicKey.length != 32) {
            throw new IllegalArgumentException("Ed25519 public key must be 32 bytes");
        }
        String kid = keyId(publicKey);
        List<KeyEntry> list = keys.get(kid);
        if (list == null) {
            list = new ArrayList<>();
            keys.put(kid, list);
        }
        list.add(new KeyEntry(name, publicKey));
        return this;
    }

    public TrustList revoke(String keyId) {
        if (keyId == null || !PnkUtf8.isHex(keyId, 16, 16, false)) {
            throw new IllegalArgumentException("revoked key id must be 16 hexadecimal digits");
        }
        revoked.add(keyId.toLowerCase(Locale.ROOT));
        return this;
    }

    public boolean isRevoked(String keyId) {
        return keyId != null && revoked.contains(keyId.toLowerCase(Locale.ROOT));
    }

    public Set<String> revoked() {
        return Collections.unmodifiableSet(new LinkedHashSet<>(revoked));
    }

    public List<KeyEntry> keys(String keyId) {
        List<KeyEntry> list = keys.get(keyId);
        return list == null ? Collections.<KeyEntry>emptyList()
                : Collections.unmodifiableList(new ArrayList<>(list));
    }

    @SuppressWarnings("unchecked")
    public static TrustList fromToml(String text) throws PnkException {
        Map<String, Object> doc = PnkUtf8.parseStrictTomlText(text, "mncf-keys/1", "mncf-keys");
        TrustList trust = new TrustList();

        if (doc.containsKey("key")) {
            Object rawKeys = doc.get("key");
            if (!(rawKeys instanceof List)) {
                throw new PnkException("schema:key", "`key` must be an array of tables");
            }
            for (Object item : (List<?>) rawKeys) {
                if (!(item instanceof Map)) {
                    throw new PnkException("schema:key", "`key` must be an array of tables");
                }
                Map<String, Object> k = (Map<String, Object>) item;
                Object name = k.get("name");
                Object pub = k.get("public");
                byte[] raw = new byte[0];
                if (pub instanceof String) {
                    try {
                        raw = Base64.getDecoder().decode((String) pub);
                    } catch (IllegalArgumentException e) {
                        raw = new byte[0];
                    }
                }
                if (!(name instanceof String) || ((String) name).isEmpty() || raw.length != 32
                        || !Base64.getEncoder().encodeToString(raw).equals(pub)) {
                    throw new PnkException("schema:key",
                            "a key needs a `name` and a `public` key of 32 bytes in canonical base64");
                }
                if (k.containsKey("id") && !keyId(raw).equals(k.get("id"))) {
                    throw new PnkException("schema:key",
                            "the key id of \"" + name + "\" is " + keyId(raw) + ", not " + k.get("id"));
                }
                trust.trust((String) name, raw);
            }
        }

        if (doc.containsKey("revoked")) {
            Object rawRevoked = doc.get("revoked");
            if (!(rawRevoked instanceof List)) {
                throw new PnkException("schema:revoked", "`revoked` must be an array of tables");
            }
            for (Object item : (List<?>) rawRevoked) {
                if (!(item instanceof Map)) {
                    throw new PnkException("schema:revoked", "`revoked` must be an array of tables");
                }
                Object kid = ((Map<String, Object>) item).get("id");
                if (!(kid instanceof String) || !PnkUtf8.isHex((String) kid, 16, 16, true)) {
                    throw new PnkException("schema:revoked",
                            "a revoked key needs an `id` of 16 lower-case hexadecimal digits");
                }
                trust.revoke((String) kid);
            }
        }

        return trust;
    }
}
