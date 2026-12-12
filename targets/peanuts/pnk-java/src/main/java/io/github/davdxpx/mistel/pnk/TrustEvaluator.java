package io.github.davdxpx.mistel.pnk;

import java.util.ArrayList;
import java.util.Base64;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/**
 * 3-tier trust evaluator and {@code kit.sig} Ed25519 verifier (pnk/1 section 8).
 */
public final class TrustEvaluator {

    public static final String STATUS_VERIFIED = "verified";
    public static final String STATUS_UNSIGNED = "unsigned";
    public static final String STATUS_UNKNOWN_KEY = "unknown-key";

    private static final Pattern ED25519_LINE =
            Pattern.compile("# mncf-signature: ed25519 ([0-9a-f]{16}) ([A-Za-z0-9+/]{86}==)");
    private static final Pattern ANY_ALG_LINE =
            Pattern.compile("# mncf-signature: ([a-z0-9-]+) .*");

    public enum CapabilityGate {
        AUTO_ALLOWED,
        NOTICE_REQUIRED,
        OPT_IN_OFF_BY_DEFAULT,
        NOT_REQUESTED
    }

    public static final class CapabilityPolicy {
        private final CapabilityGate runtimeTuning;
        private final CapabilityGate typedPatches;
        private final CapabilityGate rawCodeCuts;
        private final CapabilityGate contentRecipes;
        private final CapabilityGate nativeScreenFill;
        private final CapabilityGate customReaders;
        private final CapabilityGate anchors;

        public CapabilityPolicy(CapabilityGate runtimeTuning, CapabilityGate typedPatches,
                CapabilityGate rawCodeCuts, CapabilityGate contentRecipes,
                CapabilityGate nativeScreenFill, CapabilityGate customReaders,
                CapabilityGate anchors) {
            this.runtimeTuning = runtimeTuning;
            this.typedPatches = typedPatches;
            this.rawCodeCuts = rawCodeCuts;
            this.contentRecipes = contentRecipes;
            this.nativeScreenFill = nativeScreenFill;
            this.customReaders = customReaders;
            this.anchors = anchors;
        }

        public CapabilityGate runtimeTuning() {
            return runtimeTuning;
        }

        public CapabilityGate typedPatches() {
            return typedPatches;
        }

        public CapabilityGate rawCodeCuts() {
            return rawCodeCuts;
        }

        public CapabilityGate contentRecipes() {
            return contentRecipes;
        }

        public CapabilityGate nativeScreenFill() {
            return nativeScreenFill;
        }

        public CapabilityGate customReaders() {
            return customReaders;
        }

        public CapabilityGate anchors() {
            return anchors;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) {
                return true;
            }
            if (!(o instanceof CapabilityPolicy)) {
                return false;
            }
            CapabilityPolicy that = (CapabilityPolicy) o;
            return runtimeTuning == that.runtimeTuning
                    && typedPatches == that.typedPatches
                    && rawCodeCuts == that.rawCodeCuts
                    && contentRecipes == that.contentRecipes
                    && nativeScreenFill == that.nativeScreenFill
                    && customReaders == that.customReaders
                    && anchors == that.anchors;
        }

        @Override
        public int hashCode() {
            return Objects.hash(runtimeTuning, typedPatches, rawCodeCuts,
                    contentRecipes, nativeScreenFill, customReaders, anchors);
        }
    }

    public static final class VerificationResult {
        private final TrustTier tier;
        private final String signatureStatus;
        private final List<String> signers;
        private final List<String> keyIds;
        private final Map<String, byte[]> verifiedKeys;

        VerificationResult(TrustTier tier, String signatureStatus, List<String> signers,
                List<String> keyIds, Map<String, byte[]> verifiedKeys) {
            this.tier = tier;
            this.signatureStatus = signatureStatus;
            this.signers = Collections.unmodifiableList(new ArrayList<>(signers));
            this.keyIds = Collections.unmodifiableList(new ArrayList<>(keyIds));
            Map<String, byte[]> copied = new LinkedHashMap<>();
            for (Map.Entry<String, byte[]> e : verifiedKeys.entrySet()) {
                copied.put(e.getKey(), e.getValue().clone());
            }
            this.verifiedKeys = Collections.unmodifiableMap(copied);
        }

        public TrustTier tier() {
            return tier;
        }

        public String signatureStatus() {
            return signatureStatus;
        }

        public List<String> signers() {
            return signers;
        }

        public List<String> keyIds() {
            return keyIds;
        }

        public Map<String, byte[]> verifiedKeys() {
            Map<String, byte[]> out = new LinkedHashMap<>();
            for (Map.Entry<String, byte[]> e : verifiedKeys.entrySet()) {
                out.put(e.getKey(), e.getValue().clone());
            }
            return Collections.unmodifiableMap(out);
        }
    }

    private TrustEvaluator() {
    }

    public static byte[] kitTomlDigest(byte[] kitTomlBytes) {
        return PnkUtf8.sha256(kitTomlBytes);
    }

    public static CapabilityPolicy evaluateCapabilities(TrustTier tier, Capabilities caps) {
        return new CapabilityPolicy(
                gate(tier, caps.runtimeTuning(), CapabilityGate.AUTO_ALLOWED, CapabilityGate.NOTICE_REQUIRED),
                gate(tier, caps.typedPatches(), CapabilityGate.AUTO_ALLOWED, CapabilityGate.NOTICE_REQUIRED),
                gate(tier, caps.rawCodeCuts(), CapabilityGate.NOTICE_REQUIRED, CapabilityGate.OPT_IN_OFF_BY_DEFAULT),
                gate(tier, caps.contentRecipes(), CapabilityGate.AUTO_ALLOWED, CapabilityGate.AUTO_ALLOWED),
                gate(tier, caps.nativeScreenFill(), CapabilityGate.AUTO_ALLOWED, CapabilityGate.AUTO_ALLOWED),
                gate(tier, caps.customReaders(), CapabilityGate.NOTICE_REQUIRED, CapabilityGate.OPT_IN_OFF_BY_DEFAULT),
                gate(tier, caps.anchors(), CapabilityGate.AUTO_ALLOWED, CapabilityGate.NOTICE_REQUIRED));
    }

    private static CapabilityGate gate(TrustTier tier, boolean enabled,
            CapabilityGate tier2Gate, CapabilityGate tier3Gate) {
        if (!enabled) {
            return CapabilityGate.NOT_REQUESTED;
        }
        switch (tier) {
            case OFFICIAL:
                return CapabilityGate.AUTO_ALLOWED;
            case TRUSTED_CREATOR:
                return tier2Gate;
            default:
                return tier3Gate;
        }
    }

    public static VerificationResult verify(byte[] kitTomlBytes, byte[] kitSigBytes,
            List<byte[]> manifestSigners, TrustPolicy policy) throws PnkException {
        if (kitSigBytes == null) {
            return new VerificationResult(TrustTier.LOCAL_UNSIGNED, STATUS_UNSIGNED,
                    Collections.<String>emptyList(), Collections.<String>emptyList(),
                    Collections.<String, byte[]>emptyMap());
        }
        if (policy == null) {
            policy = TrustPolicy.empty();
        }
        String text;
        try {
            text = PnkUtf8.decodeStrict(kitSigBytes, "kit.sig");
        } catch (PnkException e) {
            throw new PnkException("signature", "kit.sig encoding error: " + e.detail());
        }
        String trimmed = text.endsWith("\n") ? text.substring(0, text.length() - 1) : text;
        if (trimmed.isEmpty()) {
            throw new PnkException("signature", "kit.sig is empty");
        }

        byte[] digest = kitTomlDigest(kitTomlBytes);
        Map<String, byte[]> own = new LinkedHashMap<>();
        if (manifestSigners != null) {
            for (byte[] key : manifestSigners) {
                if (key != null && key.length == 32) {
                    own.put(TrustList.keyId(key), key);
                }
            }
        }

        boolean sawInvalid = false;
        boolean sawRevoked = false;
        boolean sawOfficial = false;
        boolean sawTrusted = false;
        List<String> names = new ArrayList<>();
        List<String> kids = new ArrayList<>();
        Map<String, byte[]> verified = new LinkedHashMap<>();

        String[] lines = trimmed.split("\n", -1);
        for (String line : lines) {
            Matcher m = ED25519_LINE.matcher(line);
            if (!m.matches()) {
                Matcher other = ANY_ALG_LINE.matcher(line);
                if (other.matches() && !"ed25519".equals(other.group(1))) {
                    continue;
                }
                sawInvalid = true;
                continue;
            }
            String kid = m.group(1);
            String sig64 = m.group(2);
            kids.add(kid);

            byte[] sig;
            try {
                sig = Base64.getDecoder().decode(sig64);
            } catch (IllegalArgumentException e) {
                sawInvalid = true;
                continue;
            }
            if (sig.length != 64 || !Base64.getEncoder().encodeToString(sig).equals(sig64)) {
                sawInvalid = true;
                continue;
            }

            if (policy.official().isRevoked(kid) || policy.trusted().isRevoked(kid)) {
                sawRevoked = true;
                continue;
            }

            List<TrustList.KeyEntry> officialKeys = policy.official().keys(kid);
            List<TrustList.KeyEntry> trustedKeys = policy.trusted().keys(kid);

            if (!officialKeys.isEmpty()) {
                List<String> good = new ArrayList<>();
                byte[] matchedPub = null;
                for (TrustList.KeyEntry entry : officialKeys) {
                    if (PnkEd25519.verify(entry.rawPublicKey(), digest, sig)) {
                        good.add(entry.name());
                        if (matchedPub == null) {
                            matchedPub = entry.rawPublicKey();
                        }
                    }
                }
                if (good.isEmpty()) {
                    sawInvalid = true;
                } else {
                    sawOfficial = true;
                    names.addAll(good);
                    if (!verified.containsKey(kid)) {
                        verified.put(kid, matchedPub);
                    }
                }
            } else if (!trustedKeys.isEmpty()) {
                List<String> good = new ArrayList<>();
                byte[] matchedPub = null;
                for (TrustList.KeyEntry entry : trustedKeys) {
                    if (PnkEd25519.verify(entry.rawPublicKey(), digest, sig)) {
                        good.add(entry.name());
                        if (matchedPub == null) {
                            matchedPub = entry.rawPublicKey();
                        }
                    }
                }
                if (good.isEmpty()) {
                    sawInvalid = true;
                } else {
                    sawTrusted = true;
                    names.addAll(good);
                    if (!verified.containsKey(kid)) {
                        verified.put(kid, matchedPub);
                    }
                }
            } else if (own.containsKey(kid)) {
                byte[] pub = own.get(kid);
                if (PnkEd25519.verify(pub, digest, sig)) {
                    if (!verified.containsKey(kid)) {
                        verified.put(kid, pub);
                    }
                } else {
                    sawInvalid = true;
                }
            }
        }

        if (sawInvalid) {
            throw new PnkException("signature",
                    "kit.sig verification failed (modified kit.toml or invalid signature)");
        }
        if (sawRevoked) {
            throw new PnkException("revoked", "kit.sig was signed by a revoked key");
        }
        if (sawOfficial) {
            return new VerificationResult(TrustTier.OFFICIAL, STATUS_VERIFIED, names, kids, verified);
        }
        if (sawTrusted) {
            return new VerificationResult(TrustTier.TRUSTED_CREATOR, STATUS_VERIFIED, names, kids, verified);
        }
        return new VerificationResult(TrustTier.LOCAL_UNSIGNED, STATUS_UNKNOWN_KEY,
                Collections.<String>emptyList(), kids, verified);
    }
}
