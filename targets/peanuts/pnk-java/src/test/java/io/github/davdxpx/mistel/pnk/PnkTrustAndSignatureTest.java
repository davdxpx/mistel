package io.github.davdxpx.mistel.pnk;

import io.github.davdxpx.mistel.pnk.testing.Check;
import java.math.BigInteger;
import java.util.Arrays;
import java.util.Base64;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.Map;

/** Tests for 3-tier trust evaluation, Ed25519 verification, tampering, and revocation. */
public final class PnkTrustAndSignatureTest {

    private static final BigInteger L =
            BigInteger.ONE.shiftLeft(252).add(new BigInteger("27742317777372353535851937790883648493"));

    private PnkTrustAndSignatureTest() {
    }

    private static byte[] littleEndian32(BigInteger v) {
        byte[] big = v.toByteArray();
        byte[] out = new byte[32];
        for (int i = 0; i < big.length && i < 32; i++) {
            out[i] = big[big.length - 1 - i];
        }
        return out;
    }

    public static void testRfc8032VectorsAndSigningRoundtrip() {
        for (String[] v : PnkFixtures.RFC8032) {
            byte[] seed = PnkFixtures.hex(v[0]);
            byte[] pub = PnkFixtures.hex(v[1]);
            byte[] msg = PnkFixtures.hex(v[2]);
            byte[] sig = PnkFixtures.hex(v[3]);
            Check.bytesEqual(pub, PnkEd25519.publicKey(seed));
            Check.bytesEqual(sig, PnkEd25519.sign(seed, msg));
            Check.isTrue(PnkEd25519.verify(pub, msg, sig), "RFC 8032 vector must verify");
        }
    }

    public static void testEd25519RejectsNonCanonicalAndOffCurve() {
        String[] v = PnkFixtures.RFC8032[0];
        byte[] pub = PnkFixtures.hex(v[1]);
        byte[] msg = PnkFixtures.hex(v[2]);
        byte[] sig = PnkFixtures.hex(v[3]);

        byte[] sBytes = Arrays.copyOfRange(sig, 32, 64);
        byte[] rev = new byte[32];
        for (int i = 0; i < 32; i++) {
            rev[i] = sBytes[31 - i];
        }
        BigInteger highS = new BigInteger(1, rev).add(L);
        byte[] badS = new byte[64];
        System.arraycopy(sig, 0, badS, 0, 32);
        System.arraycopy(littleEndian32(highS), 0, badS, 32, 32);
        Check.isTrue(!PnkEd25519.verify(pub, msg, badS), "S >= L must fail");

        BigInteger p = BigInteger.ONE.shiftLeft(255).subtract(BigInteger.valueOf(19));
        byte[] badKey = littleEndian32(p.add(BigInteger.ONE));
        Check.isTrue(!PnkEd25519.verify(badKey, msg, sig), "y >= p key must fail");

        byte[] offCurve = littleEndian32(BigInteger.valueOf(2));
        Check.isTrue(!PnkEd25519.verify(offCurve, msg, sig), "off-curve key must fail");
    }

    public static void testTier1OfficialSignedKitWithDeflate() throws Exception {
        byte[] officialSeed = PnkFixtures.seedFromByte(0x11);
        byte[] creatorSeed = PnkFixtures.seedFromByte(0x22);
        TrustPolicy policy = PnkFixtures.makeTrustPolicy(officialSeed, creatorSeed, null);

        Map<String, byte[]> payload = PnkFixtures.samplePayloadFiles(true);
        String modulesToml = PnkFixtures.computeModulesToml(payload);
        byte[] kitToml = PnkFixtures.utf8(PnkFixtures.buildFullKitToml(true, true, modulesToml));
        byte[] kitSig = PnkFixtures.signKitToml(officialSeed, kitToml);
        byte[] archive = PnkFixtures.packArchive(kitToml, kitSig, payload, 8);

        PnkKit kit = PnkKit.load(archive, policy);
        Check.equal(TrustTier.OFFICIAL, kit.verification().tier());
        Check.equal(TrustEvaluator.STATUS_VERIFIED, kit.verification().signatureStatus());
        Check.equal(Collections.singletonList("Peanuts Official"), kit.verification().signers());
        Check.equal(TrustEvaluator.CapabilityGate.AUTO_ALLOWED, kit.capabilityPolicy().rawCodeCuts());
        Check.equal(TrustEvaluator.CapabilityGate.AUTO_ALLOWED, kit.capabilityPolicy().typedPatches());

        Check.isTrue(kit.compat() != null, "compat.toml should be parsed");
        Check.equal(CompatReport.Status.PLAYABLE, kit.compat().overall().status());
        Check.equal(CompatReport.Confidence.DEVICE_VERIFIED, kit.compat().overall().confidence());
        Check.equal("full", kit.compat().features().nativeScreenFill());
        Check.equal(1, kit.compat().deviceReports().size());
        Check.equal(1, kit.compat().knownIssues().size());
        Check.equal(CompatReport.Severity.MINOR, kit.compat().knownIssues().get(0).severity());

        Check.isTrue(kit.patches() != null, "patches should be parsed");
        Check.equal(11, kit.patches().ops().size());
        Check.equal(1, kit.patches().rawCuts().size());
        Check.equal(1, kit.anchors().anchors().size());
        Check.equal(4, kit.screen().modes().size());
        Check.equal(1, kit.contentRecipes().size());
    }

    public static void testTier2TrustedCreatorAndTier3LocalUnsigned() throws Exception {
        byte[] officialSeed = PnkFixtures.seedFromByte(0x11);
        byte[] creatorSeed = PnkFixtures.seedFromByte(0x22);
        byte[] unknownSeed = PnkFixtures.seedFromByte(0x33);
        TrustPolicy policy = PnkFixtures.makeTrustPolicy(officialSeed, creatorSeed, null);

        Map<String, byte[]> payload = PnkFixtures.samplePayloadFiles(true);
        String modulesToml = PnkFixtures.computeModulesToml(payload);
        byte[] kitToml = PnkFixtures.utf8(PnkFixtures.buildFullKitToml(true, true, modulesToml));

        byte[] creatorSig = PnkFixtures.signKitToml(creatorSeed, kitToml);
        PnkKit kit2 = PnkKit.load(PnkFixtures.packArchive(kitToml, creatorSig, payload, 0), policy);
        Check.equal(TrustTier.TRUSTED_CREATOR, kit2.verification().tier());
        Check.equal(TrustEvaluator.STATUS_VERIFIED, kit2.verification().signatureStatus());
        Check.equal(Collections.singletonList("Verified Creator"), kit2.verification().signers());
        Check.equal(TrustEvaluator.CapabilityGate.AUTO_ALLOWED, kit2.capabilityPolicy().typedPatches());
        Check.equal(TrustEvaluator.CapabilityGate.NOTICE_REQUIRED, kit2.capabilityPolicy().rawCodeCuts());

        PnkKit kit3a = PnkKit.load(PnkFixtures.packArchive(kitToml, null, payload, 0), policy);
        Check.equal(TrustTier.LOCAL_UNSIGNED, kit3a.verification().tier());
        Check.equal(TrustEvaluator.STATUS_UNSIGNED, kit3a.verification().signatureStatus());
        Check.equal(TrustEvaluator.CapabilityGate.AUTO_ALLOWED, kit3a.capabilityPolicy().contentRecipes());
        Check.equal(TrustEvaluator.CapabilityGate.AUTO_ALLOWED, kit3a.capabilityPolicy().nativeScreenFill());
        Check.equal(TrustEvaluator.CapabilityGate.NOTICE_REQUIRED, kit3a.capabilityPolicy().typedPatches());
        Check.equal(TrustEvaluator.CapabilityGate.NOTICE_REQUIRED, kit3a.capabilityPolicy().runtimeTuning());
        Check.equal(TrustEvaluator.CapabilityGate.NOTICE_REQUIRED, kit3a.capabilityPolicy().anchors());
        Check.equal(TrustEvaluator.CapabilityGate.OPT_IN_OFF_BY_DEFAULT, kit3a.capabilityPolicy().rawCodeCuts());

        byte[] unknownSig = PnkFixtures.signKitToml(unknownSeed, kitToml);
        PnkKit kit3b = PnkKit.load(PnkFixtures.packArchive(kitToml, unknownSig, payload, 0), policy);
        Check.equal(TrustTier.LOCAL_UNSIGNED, kit3b.verification().tier());
        Check.equal(TrustEvaluator.STATUS_UNKNOWN_KEY, kit3b.verification().signatureStatus());
    }

    public static void testTamperedModuleTamperedManifestAndRevokedKeyRejected() throws Exception {
        byte[] officialSeed = PnkFixtures.seedFromByte(0x11);
        byte[] creatorSeed = PnkFixtures.seedFromByte(0x22);
        String creatorKid = TrustList.keyId(PnkEd25519.publicKey(creatorSeed));
        TrustPolicy policy = PnkFixtures.makeTrustPolicy(officialSeed, creatorSeed, null);

        Map<String, byte[]> payload = PnkFixtures.samplePayloadFiles(false);
        String modulesToml = PnkFixtures.computeModulesToml(payload);
        byte[] kitToml = PnkFixtures.utf8(PnkFixtures.buildFullKitToml(false, true, modulesToml));
        byte[] officialSig = PnkFixtures.signKitToml(officialSeed, kitToml);

        Map<String, byte[]> tamperedPayload = new LinkedHashMap<>(payload);
        tamperedPayload.put("profile/game.tsv", PnkFixtures.utf8("key\tval\nheap_mb\t2048\n"));
        Check.pnkError("digest", new Check.Action() {
            @Override
            public void run() throws Exception {
                PnkKit.load(PnkFixtures.packArchive(kitToml, officialSig, tamperedPayload, 0), policy);
            }
        });

        byte[] modifiedKitToml = PnkFixtures.utf8(
                new String(kitToml, java.nio.charset.StandardCharsets.UTF_8)
                        .replace("Example Quest", "Tampered Quest"));
        Check.pnkError("signature", new Check.Action() {
            @Override
            public void run() throws Exception {
                PnkKit.load(PnkFixtures.packArchive(modifiedKitToml, officialSig, payload, 0), policy);
            }
        });

        TrustPolicy revokedPolicy = PnkFixtures.makeTrustPolicy(officialSeed, creatorSeed, creatorKid);
        byte[] creatorSig = PnkFixtures.signKitToml(creatorSeed, kitToml);
        Check.pnkError("revoked", new Check.Action() {
            @Override
            public void run() throws Exception {
                PnkKit.load(PnkFixtures.packArchive(kitToml, creatorSig, payload, 0), revokedPolicy);
            }
        });

        Check.pnkError("signature", new Check.Action() {
            @Override
            public void run() throws Exception {
                PnkKit.load(PnkFixtures.packArchive(kitToml, PnkFixtures.utf8("\n"), payload, 0), policy);
            }
        });
        Check.pnkError("signature", new Check.Action() {
            @Override
            public void run() throws Exception {
                PnkKit.load(PnkFixtures.packArchive(kitToml, PnkFixtures.utf8("garbage\n"), payload, 0), policy);
            }
        });
    }

    public static void testSelfDeclaredSignersAndTrustListValidation() throws Exception {
        byte[] selfSeed = PnkFixtures.seedFromByte(0x44);
        byte[] selfPub = PnkEd25519.publicKey(selfSeed);
        String selfPubB64 = Base64.getEncoder().encodeToString(selfPub);
        String selfKid = TrustList.keyId(selfPub);

        Map<String, byte[]> payload = new LinkedHashMap<>();
        payload.put("profile/game.tsv", PnkFixtures.utf8("key\tval\n"));
        String kitText = PnkFixtures.buildFullKitToml(false, false, PnkFixtures.computeModulesToml(payload))
                .replace("license = \"MIT\"\n", "license = \"MIT\"\nsigners = [\"" + selfPubB64 + "\"]\n");
        byte[] kitToml = PnkFixtures.utf8(kitText);
        byte[] goodSig = PnkFixtures.signKitToml(selfSeed, kitToml);

        PnkKit ok = PnkKit.load(PnkFixtures.packArchive(kitToml, goodSig, payload, 0), TrustPolicy.empty());
        Check.equal(TrustTier.LOCAL_UNSIGNED, ok.verification().tier());
        Check.equal(TrustEvaluator.STATUS_UNKNOWN_KEY, ok.verification().signatureStatus());
        Check.isTrue(ok.verification().verifiedKeys().containsKey(selfKid), "verifiedKeys should include self signer");

        byte[] badKitToml = PnkFixtures.utf8(kitText.replace("Example Quest", "Other Quest"));
        Check.pnkError("signature", new Check.Action() {
            @Override
            public void run() throws Exception {
                PnkKit.load(PnkFixtures.packArchive(badKitToml, goodSig, payload, 0), TrustPolicy.empty());
            }
        });

        Check.pnkError("schema:key", new Check.Action() {
            @Override
            public void run() throws Exception {
                TrustList.fromToml("format = \"mncf-keys/1\"\n[[key]]\nname = \"Bad\"\npublic = \""
                        + selfPubB64 + "\"\nid = \"0000000000000000\"\n");
            }
        });
    }
}
