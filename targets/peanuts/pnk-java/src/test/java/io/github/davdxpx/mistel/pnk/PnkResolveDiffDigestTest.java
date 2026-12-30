package io.github.davdxpx.mistel.pnk;

import io.github.davdxpx.mistel.pnk.testing.Check;
import java.util.Arrays;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.Map;

/** Tests for multi-version build resolution, granular update diff ordering, and Rust-identical digests. */
public final class PnkResolveDiffDigestTest {

    private PnkResolveDiffDigestTest() {
    }

    public static void testMultiVersionBuildResolutionAndFallback() throws Exception {
        Map<String, byte[]> payload = PnkFixtures.samplePayloadFiles(false);
        byte[] kitToml = PnkFixtures.utf8(
                PnkFixtures.buildFullKitToml(false, true, PnkFixtures.computeModulesToml(payload)));
        PnkKit kit = PnkKit.load(PnkFixtures.packArchive(kitToml, null, payload, 0));

        BuildResolver.ResolvedBuild r102 = kit.resolveBuild("a1b2c3d4e5f6071899aabbccddeeff00");
        Check.equal("1.0.2", r102.version());
        Check.equal(BuildEntry.Status.VERIFIED, r102.status());
        Check.equal(BuildResolver.MatchKind.EXACT, r102.matchKind());
        Check.equal(ShaderSpec.basePlus("builds/A1B2C3D4E5F6071899AABBCCDDEEFF00"), r102.shaderSpec());
        Check.equal(BuildResolver.ShaderPlan.Kind.LAYERED, r102.shaderPlan().kind());
        Check.equal("shaders/base", r102.shaderPlan().baseDir());
        Check.equal("shaders/builds/A1B2C3D4E5F6071899AABBCCDDEEFF00", r102.shaderPlan().deltaDir());
        Check.equal(Collections.singletonList("shaders/base/shader_map.tsv"), r102.shaderPlan().baseFiles());
        Check.equal(
                Collections.singletonList("shaders/builds/A1B2C3D4E5F6071899AABBCCDDEEFF00/vk_delta.tsv"),
                r102.shaderPlan().deltaFiles());
        Check.equal(
                Arrays.asList(
                        "shaders/base/shader_map.tsv",
                        "shaders/builds/A1B2C3D4E5F6071899AABBCCDDEEFF00/vk_delta.tsv"),
                r102.shaderPlan().allFiles());
        Check.equal("seeds/index.toml", r102.seedsIndex());

        BuildResolver.ResolvedBuild r101 = kit.resolveBuild("00ffeeddccbbaa99");
        Check.equal("1.0.1", r101.version());
        Check.equal(BuildResolver.MatchKind.PREFIX, r101.matchKind());
        Check.equal(BuildResolver.ShaderPlan.Kind.BASE_ONLY, r101.shaderPlan().kind());
        Check.equal(Collections.singletonList("shaders/base/shader_map.tsv"), r101.shaderPlan().allFiles());

        BuildResolver.ResolvedBuild r100 = kit.resolveBuild("99887766554433221100FFEEDDCCBBAA");
        Check.equal("1.0.0", r100.version());
        Check.equal(BuildResolver.ShaderPlan.Kind.STANDALONE, r100.shaderPlan().kind());
        Check.equal("shaders/builds/99887766554433221100FFEEDDCCBBAA", r100.shaderPlan().baseDir());
        Check.equal(
                Collections.singletonList("shaders/builds/99887766554433221100FFEEDDCCBBAA/shader_map.tsv"),
                r100.shaderPlan().allFiles());

        BuildResolver.ResolvedBuild unlisted = kit.resolveBuild("DEADBEEFCAFEBABE0000111122223333");
        Check.equal(null, unlisted.version());
        Check.equal(BuildEntry.Status.UNTESTED, unlisted.status());
        Check.equal(BuildResolver.MatchKind.UNLISTED_FALLBACK, unlisted.matchKind());
        Check.equal(Collections.singletonList("shaders/base/shader_map.tsv"), unlisted.shaderPlan().allFiles());
    }

    public static void testGranularUpdateImpactOrdering() throws Exception {
        Check.isTrue(UpdateImpact.META.isHigherThan(UpdateImpact.NONE), "META > NONE");
        Check.isTrue(UpdateImpact.PLAY.isHigherThan(UpdateImpact.META), "PLAY > META");
        Check.isTrue(UpdateImpact.CONTENT.isHigherThan(UpdateImpact.PLAY), "CONTENT > PLAY");
        Check.isTrue(UpdateImpact.SHADERS.isHigherThan(UpdateImpact.CONTENT), "SHADERS > CONTENT");
        Check.isTrue(UpdateImpact.CODE.isHigherThan(UpdateImpact.SHADERS), "CODE > SHADERS");

        Map<String, byte[]> base = PnkFixtures.samplePayloadFiles(false);
        KitManifest old = KitManifest.parse(PnkFixtures.utf8(
                PnkFixtures.buildFullKitToml(false, true, PnkFixtures.computeModulesToml(base))));

        Check.equal(UpdateImpact.NONE, UpdateDiff.diffImpact(old, old));

        KitManifest versionOnly = KitManifest.parse(PnkFixtures.utf8(
                PnkFixtures.buildFullKitToml(false, true, PnkFixtures.computeModulesToml(base))
                        .replace("version = \"1.0.0\"", "version = \"1.0.1\"")));
        UpdateDiff.Result metaOnly = UpdateDiff.diff(old, versionOnly);
        Check.equal(UpdateImpact.META, metaOnly.impact());
        Check.isTrue(metaOnly.metadataChanged(), "metadataChanged should be true");
        Check.equal(0, metaOnly.changes().size());

        Map<String, byte[]> compatMap = new LinkedHashMap<>(base);
        compatMap.put("compat.toml", PnkFixtures.utf8(
                new String(PnkFixtures.sampleCompatToml(), java.nio.charset.StandardCharsets.UTF_8) + "\n# note\n"));
        KitManifest metaNew = KitManifest.parse(PnkFixtures.utf8(
                PnkFixtures.buildFullKitToml(false, true, PnkFixtures.computeModulesToml(compatMap))));
        Check.equal(UpdateImpact.META, UpdateDiff.diffImpact(old, metaNew));

        Map<String, byte[]> playMap = new LinkedHashMap<>(compatMap);
        playMap.put("seeds/index.toml", PnkFixtures.utf8("format = \"pnk-seeds/1\"\n# v2\n"));
        KitManifest playNew = KitManifest.parse(PnkFixtures.utf8(
                PnkFixtures.buildFullKitToml(false, true, PnkFixtures.computeModulesToml(playMap))));
        Check.equal(UpdateImpact.PLAY, UpdateDiff.diffImpact(old, playNew));

        Map<String, byte[]> contentMap = new LinkedHashMap<>(playMap);
        contentMap.put("content/labels.toml", PnkFixtures.utf8(
                new String(PnkFixtures.sampleContentToml(), java.nio.charset.StandardCharsets.UTF_8) + "\n# edit\n"));
        KitManifest contentNew = KitManifest.parse(PnkFixtures.utf8(
                PnkFixtures.buildFullKitToml(false, true, PnkFixtures.computeModulesToml(contentMap))));
        Check.equal(UpdateImpact.CONTENT, UpdateDiff.diffImpact(old, contentNew));

        Map<String, byte[]> shaderMap = new LinkedHashMap<>(contentMap);
        shaderMap.put("shaders/base/shader_map.tsv", PnkFixtures.utf8("hash\tname\n0001\tvs_main\n0002\tps_main\n"));
        KitManifest shaderNew = KitManifest.parse(PnkFixtures.utf8(
                PnkFixtures.buildFullKitToml(false, true, PnkFixtures.computeModulesToml(shaderMap))));
        Check.equal(UpdateImpact.SHADERS, UpdateDiff.diffImpact(old, shaderNew));

        Map<String, byte[]> codeMap = new LinkedHashMap<>(shaderMap);
        codeMap.put("profile/game.tsv", PnkFixtures.utf8("key\tval\nheap_mb\t1024\nextra\t1\n"));
        KitManifest codeNew = KitManifest.parse(PnkFixtures.utf8(
                PnkFixtures.buildFullKitToml(false, true, PnkFixtures.computeModulesToml(codeMap))));
        UpdateDiff.Result fullDiff = UpdateDiff.diff(old, codeNew);
        Check.equal(UpdateImpact.CODE, fullDiff.impact());
        boolean foundProfileMod = false;
        for (UpdateDiff.ModuleChange c : fullDiff.changes()) {
            if ("profile".equals(c.module()) && c.kind() == UpdateDiff.ChangeKind.MODIFIED) {
                foundProfileMod = true;
            }
        }
        Check.isTrue(foundProfileMod, "profile should be reported as MODIFIED");
    }

    public static void testDisplayCodePartDecidesItsImpact() throws Exception {
        String a = repeat('a', 64);
        String b = repeat('b', 64);
        String c = repeat('c', 64);
        String e = repeat('e', 64);
        ModuleDigest uiOnlyOld = new ModuleDigest(a, UpdateImpact.CONTENT, c);
        ModuleDigest uiOnlyNew = new ModuleDigest(b, UpdateImpact.CONTENT, c);
        Check.equal(UpdateImpact.CONTENT, UpdateDiff.modifiedImpact(uiOnlyOld, uiOnlyNew));
        Check.equal(UpdateImpact.CODE, UpdateDiff.modifiedImpact(uiOnlyOld, new ModuleDigest(b, UpdateImpact.CONTENT, e)));
        Check.equal(UpdateImpact.CODE, UpdateDiff.modifiedImpact(new ModuleDigest(a, UpdateImpact.CONTENT), uiOnlyNew));
        Check.equal(UpdateImpact.CONTENT,
                UpdateDiff.modifiedImpact(new ModuleDigest(a, UpdateImpact.CONTENT), new ModuleDigest(b, UpdateImpact.CONTENT)));

        Map<String, byte[]> base = PnkFixtures.samplePayloadFiles(false);
        String toml = PnkFixtures.buildFullKitToml(false, true, PnkFixtures.computeModulesToml(base));
        String line = null;
        for (String l : toml.split("\n")) {
            if (l.startsWith("display")) {
                line = l;
            }
        }
        Check.isTrue(line != null, "fixture has a display module");
        String good = toml.replace(line, line.replace(" }", ", code_sha256 = \"" + repeat('d', 64) + "\" }"));
        Check.equal(repeat('d', 64), KitManifest.parse(PnkFixtures.utf8(good)).modules().get("display").codeSha256());
        final String bad = toml.replace(line, line.replace(" }", ", code_sha256 = \"XYZ\" }"));
        Check.pnkError("schema:modules.code_sha256", () -> KitManifest.parse(PnkFixtures.utf8(bad)));
    }

    private static String repeat(char ch, int n) {
        StringBuilder sb = new StringBuilder(n);
        for (int i = 0; i < n; i++) {
            sb.append(ch);
        }
        return sb.toString();
    }

    public static void testCanonicalModuleDigestMatchesRustByteForByte() {
        Map<String, byte[]> files = new LinkedHashMap<>();
        files.put("profile/game.tsv", PnkFixtures.utf8("key\tval\nheap_mb\t1024\n"));
        files.put("profile/anchors.toml", PnkFixtures.utf8("format = \"pnk-anchors/1\"\n"));
        String got = PnkArchive.canonicalModuleDigest(files);
        Check.equal("df479822f92b2875ff22261d9c8d2275245fea69e3af0b0c485f883ee5f5290b", got);

        Map<String, byte[]> utf8Order = new LinkedHashMap<>();
        utf8Order.put("content/\uD800\uDC00.toml", PnkFixtures.utf8("a"));
        utf8Order.put("content/\uE000.toml", PnkFixtures.utf8("b"));
        String gotUtf8 = PnkArchive.canonicalModuleDigest(utf8Order);
        Check.equal("0757c3ebf435ccf884f6239b9a584448b10acae1615e609a2ed230c5e6c85d81", gotUtf8);
    }

    public static void testCoreV2BaselineRuntimeAndTelemetry() throws Exception {
        byte[] runtimeToml = PnkFixtures.utf8(
                "format = \"pnk-runtime/1\"\n\n"
                + "[engine]\nfamily = \"sead\"\npreset = \"sead_lean_v1\"\n\n"
                + "[policies.host]\nthread_pacing = \"power_save\"\nspin_budget_us = 25\n\n"
                + "[driver_overrides.mali_stock]\ntex_residency = \"aggressive_evict\"\n");
        byte[] compatToml = PnkFixtures.utf8(
                "format = \"pnk-compat/1\"\n\n[overall]\nstatus = \"playable\"\n"
                + "confidence = \"device-verified\"\ntested_versions = [\"1.0.2\"]\n\n"
                + "[[device_reports]]\ndevice = \"AYN Thor\"\ngame_version = \"1.0.2\"\n"
                + "status = \"playable\"\nfps_avg = 59.8\ntemp_c_avg = 45.2\npower_w_avg = 3.8\n"
                + "ram_peak_mb = 2840.0\nram_drift_mb_per_min = 0.0\nrender_passes_avg = 18.0\n");
        Map<String, byte[]> payload = new LinkedHashMap<>();
        payload.put("compat.toml", compatToml);
        payload.put("profile/runtime.toml", runtimeToml);
        String mods = PnkFixtures.computeModulesToml(payload);
        String kitToml = "format = \"pnk/1\"\n"
                + "id = \"peanuts/0100000000abc000\"\n"
                + "title_id = \"0100000000ABC000\"\n"
                + "name = \"Core v2 Demo\"\n"
                + "version = \"1.0.0\"\n\n"
                + "[abi]\ncore_api = 2\nmin_app = \"0.3.0\"\nprofile_schema = 8\nshader_chain = 2\n"
                + "engine_baseline = 14\n"
                + "engine_holds = [{ gate = \"gpu.tex_dead_sweep_v2\", reason = \"Flicker on area transition\" }]\n\n"
                + "[game]\nprogram_id = \"0100000000ABC000\"\nengine = \"nintendo\"\n\n"
                + "[capabilities]\nruntime_tuning = true\n\n" + mods;
        byte[] zip = PnkFixtures.packArchive(PnkFixtures.utf8(kitToml), null, payload, 0);
        PnkKit kit = PnkKit.load(zip);
        Check.equal(Long.valueOf(14L), kit.manifest().abi().engineBaseline());
        Check.equal(1, kit.manifest().abi().engineHolds().size());
        Check.isTrue(kit.manifest().abi().withinEpochWindow(12, 16), "within epoch window");
        Check.isTrue(!kit.manifest().abi().withinEpochWindow(15, 16), "outside epoch window");
        Check.equal("sead", kit.runtime().engineFamily());
        Check.equal(Long.valueOf(25L), kit.runtime().spinBudgetUs());
        Check.equal(Double.valueOf(45.2), kit.compat().deviceReports().get(0).tempCAvg());
        Check.equal(Double.valueOf(3.8), kit.compat().deviceReports().get(0).powerWAvg());

        Check.pnkError("schema:driver_overrides", () -> RuntimeConfig.parse(PnkFixtures.utf8(
                "format = \"pnk-runtime/1\"\n[engine]\nfamily = \"sead\"\n[driver_overrides.bad]\na = \"b\"\n")));
        Check.equal(64, kit.runtime().arch());
        RuntimeConfig rt32 = RuntimeConfig.parse(PnkFixtures.utf8(
                "format = \"pnk-runtime/1\"\n[engine]\nfamily = \"sead\"\n[metadata]\narch = 32\n"));
        Check.equal(32, rt32.arch());
        Check.pnkError("schema:metadata.arch", () -> RuntimeConfig.parse(PnkFixtures.utf8(
                "format = \"pnk-runtime/1\"\n[engine]\nfamily = \"sead\"\n[metadata]\narch = 128\n")));
        Check.pnkError("schema:device_reports.power_w_avg", () -> CompatReport.parse(PnkFixtures.utf8(
                "format = \"pnk-compat/1\"\n[overall]\nstatus = \"playable\"\nconfidence = \"device-verified\"\n"
                + "[[device_reports]]\ndevice = \"X\"\ngame_version = \"1.0\"\nstatus = \"playable\"\npower_w_avg = -1.0\n")));
    }
}
