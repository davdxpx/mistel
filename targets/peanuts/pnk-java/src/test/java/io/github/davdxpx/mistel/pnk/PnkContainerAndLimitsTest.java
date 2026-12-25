package io.github.davdxpx.mistel.pnk;

import io.github.davdxpx.mistel.pnk.testing.Check;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/** Tests for strict untrusted ZIP container rules, path validation, forbidden extensions, and limits. */
public final class PnkContainerAndLimitsTest {

    private PnkContainerAndLimitsTest() {
    }

    private static byte[] minimalKitToml(byte[] gameTsv) {
        Map<String, byte[]> files = new LinkedHashMap<>();
        files.put("profile/game.tsv", gameTsv);
        return PnkFixtures.utf8(PnkFixtures.buildFullKitToml(false, false, PnkFixtures.computeModulesToml(files)));
    }

    public static void testRejectsNonOffset0ReorderedAndCompressedKitToml() {
        byte[] gameTsv = PnkFixtures.utf8("key\tval\n");
        byte[] kitToml = minimalKitToml(gameTsv);

        byte[] prefixed = PnkFixtures.buildZip(Arrays.asList(
                new PnkFixtures.ZipSpec("kit.toml", kitToml, 0, 0),
                new PnkFixtures.ZipSpec("profile/game.tsv", gameTsv, 0, 0)),
                PnkFixtures.utf8("JUNK"));
        Check.pnkError("zip", new Check.Action() {
            @Override
            public void run() throws Exception {
                PnkKit.load(prefixed);
            }
        });

        byte[] reordered = PnkFixtures.buildZip(Arrays.asList(
                new PnkFixtures.ZipSpec("profile/game.tsv", gameTsv, 0, 0),
                new PnkFixtures.ZipSpec("kit.toml", kitToml, 0, 0)), null);
        Check.pnkError("zip", new Check.Action() {
            @Override
            public void run() throws Exception {
                PnkKit.load(reordered);
            }
        });

        byte[] deflated = PnkFixtures.buildZip(Arrays.asList(
                new PnkFixtures.ZipSpec("kit.toml", kitToml, 8, 0),
                new PnkFixtures.ZipSpec("profile/game.tsv", gameTsv, 0, 0)), null);
        Check.pnkError("zip", new Check.Action() {
            @Override
            public void run() throws Exception {
                PnkKit.load(deflated);
            }
        });
    }

    public static void testRejectsMisplacedOrCompressedKitSig() {
        byte[] gameTsv = PnkFixtures.utf8("key\tval\n");
        byte[] kitToml = minimalKitToml(gameTsv);
        byte[] kitSig = PnkFixtures.signKitToml(PnkFixtures.seedFromByte(0x11), kitToml);

        byte[] sigThird = PnkFixtures.buildZip(Arrays.asList(
                new PnkFixtures.ZipSpec("kit.toml", kitToml, 0, 0),
                new PnkFixtures.ZipSpec("profile/game.tsv", gameTsv, 0, 0),
                new PnkFixtures.ZipSpec("kit.sig", kitSig, 0, 0)), null);
        Check.pnkError("zip", new Check.Action() {
            @Override
            public void run() throws Exception {
                PnkKit.load(sigThird);
            }
        });

        byte[] sigDeflated = PnkFixtures.buildZip(Arrays.asList(
                new PnkFixtures.ZipSpec("kit.toml", kitToml, 0, 0),
                new PnkFixtures.ZipSpec("kit.sig", kitSig, 8, 0),
                new PnkFixtures.ZipSpec("profile/game.tsv", gameTsv, 0, 0)), null);
        Check.pnkError("zip", new Check.Action() {
            @Override
            public void run() throws Exception {
                PnkKit.load(sigDeflated);
            }
        });
    }

    public static void testRejectsEncryptedUnsupportedMethodDuplicateAndBadCrc() {
        byte[] gameTsv = PnkFixtures.utf8("key\tval\n");
        byte[] kitToml = minimalKitToml(gameTsv);

        for (final int flag : new int[] {0x01, 0x20, 0x40}) {
            byte[] z = PnkFixtures.buildZip(Arrays.asList(
                    new PnkFixtures.ZipSpec("kit.toml", kitToml, 0, 0),
                    new PnkFixtures.ZipSpec("profile/game.tsv", gameTsv, 0, flag)), null);
            Check.pnkError("zip", new Check.Action() {
                @Override
                public void run() throws Exception {
                    PnkKit.load(z);
                }
            });
        }

        byte[] zstd = PnkFixtures.buildZip(Arrays.asList(
                new PnkFixtures.ZipSpec("kit.toml", kitToml, 0, 0),
                new PnkFixtures.ZipSpec("profile/game.tsv", gameTsv, 93, 0)), null);
        Check.pnkError("zip", new Check.Action() {
            @Override
            public void run() throws Exception {
                PnkKit.load(zstd);
            }
        });

        byte[] dup = PnkFixtures.buildZip(Arrays.asList(
                new PnkFixtures.ZipSpec("kit.toml", kitToml, 0, 0),
                new PnkFixtures.ZipSpec("profile/game.tsv", gameTsv, 0, 0),
                new PnkFixtures.ZipSpec("profile/game.tsv", gameTsv, 0, 0)), null);
        Check.pnkError("zip", new Check.Action() {
            @Override
            public void run() throws Exception {
                PnkKit.load(dup);
            }
        });

        byte[] badCrc = PnkFixtures.buildZip(Arrays.asList(
                new PnkFixtures.ZipSpec("kit.toml", kitToml, 0, 0),
                new PnkFixtures.ZipSpec("profile/game.tsv", gameTsv, 0, 0, true)), null);
        Check.pnkError("zip", new Check.Action() {
            @Override
            public void run() throws Exception {
                PnkKit.load(badCrc);
            }
        });
    }

    public static void testRejectsPathTraversalAndForbiddenExtensions() {
        byte[] gameTsv = PnkFixtures.utf8("key\tval\n");
        byte[] kitToml = minimalKitToml(gameTsv);

        String[] badPaths = {
            "../evil.txt",
            "profile/../../evil.txt",
            "profile\\game.tsv",
            "/profile/game.tsv",
            "profile//game.tsv",
            "profile/./game.tsv",
            "profile/bad\nname.tsv"
        };
        for (final String bad : badPaths) {
            byte[] z = PnkFixtures.buildZip(Arrays.asList(
                    new PnkFixtures.ZipSpec("kit.toml", kitToml, 0, 0),
                    new PnkFixtures.ZipSpec(bad, PnkFixtures.utf8("x"), 0, 0)), null);
            Check.pnkError("path", new Check.Action() {
                @Override
                public void run() throws Exception {
                    PnkKit.load(z);
                }
            });
        }

        String[] forbidden = {
            "profile/game.nsp",
            "profile/rom.xci",
            "profile/main.nso",
            "profile/code.nca",
            "profile/prod.keys",
            "profile/main.npdm",
            "profile/secret.pem",
            "profile/sign.minisign"
        };
        for (final String f : forbidden) {
            byte[] z = PnkFixtures.buildZip(Arrays.asList(
                    new PnkFixtures.ZipSpec("kit.toml", kitToml, 0, 0),
                    new PnkFixtures.ZipSpec(f, PnkFixtures.utf8("x"), 0, 0)), null);
            Check.pnkError("forbidden", new Check.Action() {
                @Override
                public void run() throws Exception {
                    PnkKit.load(z);
                }
            });
        }
    }

    public static void testEnforcesSizeEntryCountDigestAndEncodingLimits() {
        byte[] gameTsv = PnkFixtures.utf8("key\tval\n");
        byte[] kitToml = minimalKitToml(gameTsv);

        byte[] bigTsv = new byte[PnkArchive.MAX_MANIFEST_BYTES + 1];
        Arrays.fill(bigTsv, (byte) 'a');
        Map<String, byte[]> bigMap = Collections.singletonMap("profile/game.tsv", bigTsv);
        byte[] bigKitToml = PnkFixtures.utf8(
                PnkFixtures.buildFullKitToml(false, false, PnkFixtures.computeModulesToml(bigMap)));
        byte[] bigZip = PnkFixtures.buildZip(Arrays.asList(
                new PnkFixtures.ZipSpec("kit.toml", bigKitToml, 0, 0),
                new PnkFixtures.ZipSpec("profile/game.tsv", bigTsv, 8, 0)), null);
        Check.pnkError("size", new Check.Action() {
            @Override
            public void run() throws Exception {
                PnkKit.load(bigZip);
            }
        });

        List<PnkFixtures.ZipSpec> tooMany = new ArrayList<>(PnkArchive.MAX_ENTRIES + 2);
        tooMany.add(new PnkFixtures.ZipSpec("kit.toml", kitToml, 0, 0));
        byte[] one = PnkFixtures.utf8("x");
        for (int i = 0; i < PnkArchive.MAX_ENTRIES; i++) {
            tooMany.add(new PnkFixtures.ZipSpec("profile/f" + i + ".txt", one, 0, 0));
        }
        byte[] manyZip = PnkFixtures.buildZip(tooMany, null);
        Check.pnkError("size", new Check.Action() {
            @Override
            public void run() throws Exception {
                PnkArchive.open(manyZip);
            }
        });

        byte[] unlisted = PnkFixtures.buildZip(Arrays.asList(
                new PnkFixtures.ZipSpec("kit.toml", kitToml, 0, 0),
                new PnkFixtures.ZipSpec("profile/game.tsv", gameTsv, 0, 0),
                new PnkFixtures.ZipSpec("seeds/extra.seed", PnkFixtures.utf8("abc"), 0, 0)), null);
        Check.pnkError("digest", new Check.Action() {
            @Override
            public void run() throws Exception {
                PnkKit.load(unlisted);
            }
        });

        byte[] bomToml = new byte[kitToml.length + 3];
        bomToml[0] = (byte) 0xEF;
        bomToml[1] = (byte) 0xBB;
        bomToml[2] = (byte) 0xBF;
        System.arraycopy(kitToml, 0, bomToml, 3, kitToml.length);
        Check.pnkError("encoding", new Check.Action() {
            @Override
            public void run() throws Exception {
                KitManifest.parse(bomToml);
            }
        });

        byte[] crlfToml = PnkFixtures.utf8("format = \"pnk/1\"\r\nid = \"a/b\"\r\n");
        Check.pnkError("encoding", new Check.Action() {
            @Override
            public void run() throws Exception {
                KitManifest.parse(crlfToml);
            }
        });

        byte[] dateToml = PnkFixtures.utf8("format = \"pnk/1\"\nreleased = 2026-12-15\n");
        Check.pnkError("toml", new Check.Action() {
            @Override
            public void run() throws Exception {
                KitManifest.parse(dateToml);
            }
        });

        byte[] badOrder = PnkFixtures.utf8("id = \"peanuts/0100000000abc000\"\nformat = \"pnk/1\"\n");
        Check.pnkError("format", new Check.Action() {
            @Override
            public void run() throws Exception {
                KitManifest.parse(badOrder);
            }
        });
    }
}
