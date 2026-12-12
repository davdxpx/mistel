package io.github.davdxpx.mistel.pnk;

import io.github.davdxpx.mistel.pnk.testing.Check;
import java.util.LinkedHashMap;
import java.util.Map;

/** Tests for patch-ops/1 typed operations, raw cuts, capability enforcement, and bounds checks. */
public final class PnkPatchesAndCapabilitiesTest {

    private PnkPatchesAndCapabilitiesTest() {
    }

    public static void testAll11TypedOpsAndRawCutParsed() throws Exception {
        byte[] bytes = PnkFixtures.utf8(PnkFixtures.fullPatchesToml(true));
        Capabilities caps = new Capabilities(true, true, true, false, false, false, false);
        PatchSet set = PatchSet.parse(bytes, caps);

        Check.equal(11, set.ops().size());
        Check.equal(1, set.rawCuts().size());

        Check.equal(PatchOp.Kind.NOP, set.ops().get(0).kind());
        Check.equal(2, set.ops().get(0).count());
        Check.equal(PatchSite.Kind.OFFSET, set.ops().get(0).site().kind());
        Check.equal(0x1000L, set.ops().get(0).site().offset());

        Check.equal(PatchOp.Kind.RET_CONST, set.ops().get(1).kind());
        Check.equal(1, set.ops().get(1).intValue());

        Check.equal(PatchOp.Kind.MOV_IMM, set.ops().get(2).kind());
        Check.equal("w8", set.ops().get(2).reg());
        Check.equal(60, set.ops().get(2).intValue());

        Check.equal(PatchOp.Kind.FMOV_CONST, set.ops().get(3).kind());
        Check.equal("s0", set.ops().get(3).reg());
        Check.equal(1.5f, set.ops().get(3).floatValue());

        Check.equal(PatchOp.Kind.BRANCH_SKIP, set.ops().get(4).kind());
        Check.equal(4, set.ops().get(4).deltaInsns());

        Check.equal(PatchOp.Kind.FPS_INTERVAL, set.ops().get(5).kind());
        Check.equal("from_target_fps", set.ops().get(5).mode());
        Check.equal(PatchSite.Kind.PATTERN, set.ops().get(5).site().kind());
        Check.equal(4L, set.ops().get(5).site().offset());
        Check.equal("code", set.ops().get(5).site().section());

        Check.equal(PatchOp.Kind.FPS_STEP, set.ops().get(6).kind());
        Check.equal("step_word", set.ops().get(6).stepKind());
        Check.equal(Integer.valueOf(60), set.ops().get(6).targetFps());
        Check.equal(1, set.ops().get(6).steps().size());

        Check.equal(PatchOp.Kind.ASPECT_FLOAT, set.ops().get(7).kind());
        Check.equal(PatchOp.AspectFormula.RATIO, set.ops().get(7).aspectFormula());

        Check.equal(PatchOp.Kind.DRS_BOUND, set.ops().get(8).kind());
        Check.equal(0.75f, set.ops().get(8).minScale());
        Check.equal(1.0f, set.ops().get(8).maxScale());

        Check.equal(PatchOp.Kind.OBS_ANCHOR, set.ops().get(9).kind());
        Check.equal("game.frame.present", set.ops().get(9).anchorName());

        Check.equal(PatchOp.Kind.ENGINE_RULE, set.ops().get(10).kind());
        Check.equal("ue_malloc", set.ops().get(10).ruleName());
        Check.equal(2L, set.ops().get(10).expectedCount());

        RawCut cut = set.rawCuts().get(0);
        Check.equal("custom-dolly", cut.id());
        Check.equal(0xA000L, cut.site().offset());
        Check.bytesEqual(new byte[] {0x00, 0x00, (byte) 0x80, 0x52}, cut.bytes());
    }

    public static void testUndeclaredRawCutAndTypedPatchesRejected() throws Exception {
        Map<String, byte[]> payloadRaw = PnkFixtures.samplePayloadFiles(true);
        byte[] kitNoRaw = PnkFixtures.utf8(
                PnkFixtures.buildFullKitToml(false, true, PnkFixtures.computeModulesToml(payloadRaw)));
        Check.pnkError("capability", new Check.Action() {
            @Override
            public void run() throws Exception {
                PnkKit.load(PnkFixtures.packArchive(kitNoRaw, null, payloadRaw, 0));
            }
        });

        Map<String, byte[]> payloadTyped = PnkFixtures.samplePayloadFiles(false);
        byte[] kitNoTyped = PnkFixtures.utf8(
                PnkFixtures.buildFullKitToml(false, false, PnkFixtures.computeModulesToml(payloadTyped)));
        Check.pnkError("capability", new Check.Action() {
            @Override
            public void run() throws Exception {
                PnkKit.load(PnkFixtures.packArchive(kitNoTyped, null, payloadTyped, 0));
            }
        });

        Map<String, byte[]> dispFiles = new LinkedHashMap<>();
        dispFiles.put("profile/game.tsv", PnkFixtures.utf8("key\tval\n"));
        dispFiles.put("display/screen.toml", PnkFixtures.sampleScreenToml());
        byte[] dispKit = PnkFixtures.utf8("format = \"pnk/1\"\n"
                + "id = \"peanuts/0100000000abc000\"\n"
                + "title_id = \"0100000000ABC000\"\n"
                + "name = \"Example Quest\"\n"
                + "version = \"1.0.0\"\n\n"
                + "[abi]\ncore_api = 2\nmin_app = \"0.3.0\"\nprofile_schema = 7\nshader_chain = 1\n\n"
                + "[game]\nprogram_id = \"0100000000ABC000\"\nengine = \"ue4\"\n\n"
                + "[capabilities]\nnative_screen_fill = false\n\n"
                + PnkFixtures.computeModulesToml(dispFiles));
        Check.pnkError("capability", new Check.Action() {
            @Override
            public void run() throws Exception {
                PnkKit.load(PnkFixtures.packArchive(dispKit, null, dispFiles, 0));
            }
        });

        Check.pnkError("capability", new Check.Action() {
            @Override
            public void run() throws Exception {
                AnchorsManifest.parse(PnkFixtures.sampleAnchorsToml(), Capabilities.NONE);
            }
        });
    }

    public static void testPatchOpBoundsRejected() {
        String[] badPatches = {
            "format = \"patch-ops/1\"\n[[op]]\nop = \"nop\"\nsite = 0x10\nexpect = \"1F 20 03 D5\"\ncount = 9\n",
            "format = \"patch-ops/1\"\n[[op]]\nop = \"nop\"\nsite = 0x10\nexpect = \"1F 20 03 D5\"\ncount = 0\n",
            "format = \"patch-ops/1\"\n[[op]]\nop = \"branch_skip\"\nsite = 0x10\nexpect = \"1F 20 03 D5\"\ndelta_insns = 0\n",
            "format = \"patch-ops/1\"\n[[op]]\nop = \"branch_skip\"\nsite = 0x10\nexpect = \"1F 20 03 D5\"\ndelta_insns = 65\n",
            "format = \"patch-ops/1\"\n[[op]]\nop = \"mov_imm\"\nsite = 0x10\nexpect = \"1F 20 03 D5\"\nreg = \"w29\"\nvalue = 1\n",
            "format = \"patch-ops/1\"\n[[op]]\nop = \"fmov_const\"\nsite = 0x10\nexpect = \"1F 20 03 D5\"\nreg = \"s32\"\nvalue = 1.0\n",
            "format = \"patch-ops/1\"\n[[op]]\nop = \"drs_bound\"\nsite = 0x10\nexpect = \"1F 20 03 D5\"\nmin_scale = 1.2\nmax_scale = 0.8\n",
            "format = \"patch-ops/1\"\n[[op]]\nop = \"drs_bound\"\nsite = 0x10\nexpect = \"1F 20 03 D5\"\nmin_scale = 0.0\nmax_scale = 1.0\n",
            "format = \"patch-ops/1\"\n[[op]]\nop = \"unknown_op\"\nsite = 0x10\nexpect = \"1F 20 03 D5\"\n"
        };
        for (final String bad : badPatches) {
            boolean threw = false;
            try {
                PatchSet.parse(PnkFixtures.utf8(bad));
            } catch (PnkException e) {
                Check.isTrue(e.code().startsWith("schema:"), "expected schema:* code, got " + e.code());
                threw = true;
            }
            Check.isTrue(threw, "expected bad patch to be rejected: " + bad);
        }
    }
}
