package io.github.davdxpx.mistel.pnk;

import java.io.ByteArrayOutputStream;
import java.nio.charset.StandardCharsets;
import java.util.AbstractMap;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Base64;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;
import java.util.zip.CRC32;
import java.util.zip.Deflater;

/** Synthetic in-memory .pnk builders, Ed25519 test signing helpers, and sample TOML documents. */
final class PnkFixtures {

    static final String[][] RFC8032 = {
        {
            "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60",
            "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
            "",
            "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b"
        },
        {
            "4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb",
            "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c",
            "72",
            "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00"
        },
        {
            "c5aa8df43f9f837bedb7442f31dcb7b166d38535076f094b85ce3a2e0b4458f7",
            "fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025",
            "af82",
            "6291d657deec24024827e69c3abe01a30ce548a284743a445e3680d7db5ac3ac18ff9b538d16f290ae67f760984dc6594a7c15e9716ed28dc027beceea1ec40a"
        }
    };

    static final class ZipSpec {
        final String name;
        final byte[] data;
        final int method;
        final int flags;
        final boolean corruptCrc;

        ZipSpec(String name, byte[] data, int method, int flags) {
            this(name, data, method, flags, false);
        }

        ZipSpec(String name, byte[] data, int method, int flags, boolean corruptCrc) {
            this.name = name;
            this.data = data;
            this.method = method;
            this.flags = flags;
            this.corruptCrc = corruptCrc;
        }
    }

    private PnkFixtures() {
    }

    static byte[] utf8(String s) {
        return s.getBytes(StandardCharsets.UTF_8);
    }

    static byte[] hex(String s) {
        byte[] out = new byte[s.length() / 2];
        for (int i = 0; i < out.length; i++) {
            out[i] = (byte) Integer.parseInt(s.substring(i * 2, i * 2 + 2), 16);
        }
        return out;
    }

    static byte[] seedFromByte(int b) {
        byte[] seed = new byte[32];
        Arrays.fill(seed, (byte) b);
        return seed;
    }

    static byte[] signKitToml(byte[] seed, byte[] kitTomlBytes) {
        byte[] digest = TrustEvaluator.kitTomlDigest(kitTomlBytes);
        byte[] pub = PnkEd25519.publicKey(seed);
        byte[] sig = PnkEd25519.sign(seed, digest);
        String line = "# mncf-signature: ed25519 " + TrustList.keyId(pub) + " "
                + Base64.getEncoder().encodeToString(sig) + "\n";
        return utf8(line);
    }

    static TrustPolicy makeTrustPolicy(byte[] officialSeed, byte[] creatorSeed, String revokedKid)
            throws PnkException {
        byte[] officialPub = PnkEd25519.publicKey(officialSeed);
        byte[] creatorPub = PnkEd25519.publicKey(creatorSeed);

        String officialToml = "format = \"mncf-keys/1\"\n\n[[key]]\nname = \"Peanuts Official\"\npublic = \""
                + Base64.getEncoder().encodeToString(officialPub) + "\"\nid = \""
                + TrustList.keyId(officialPub) + "\"\n";

        StringBuilder trustedToml = new StringBuilder();
        trustedToml.append("format = \"mncf-keys/1\"\n\n[[key]]\nname = \"Verified Creator\"\npublic = \"")
                .append(Base64.getEncoder().encodeToString(creatorPub))
                .append("\"\nid = \"")
                .append(TrustList.keyId(creatorPub))
                .append("\"\n");
        if (revokedKid != null) {
            trustedToml.append("\n[[revoked]]\nid = \"").append(revokedKid).append("\"\n");
        }

        return TrustPolicy.of(TrustList.fromToml(officialToml), TrustList.fromToml(trustedToml.toString()));
    }

    static byte[] deflateRaw(byte[] data) {
        Deflater deflater = new Deflater(Deflater.DEFAULT_COMPRESSION, true);
        deflater.setInput(data);
        deflater.finish();
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        byte[] buf = new byte[8192];
        while (!deflater.finished()) {
            int n = deflater.deflate(buf);
            out.write(buf, 0, n);
        }
        deflater.end();
        return out.toByteArray();
    }

    static byte[] buildZip(List<ZipSpec> entries, byte[] prefixPadding) {
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        ByteArrayOutputStream central = new ByteArrayOutputStream();
        if (prefixPadding != null && prefixPadding.length > 0) {
            out.write(prefixPadding, 0, prefixPadding.length);
        }
        for (ZipSpec entry : entries) {
            int offset = out.size();
            byte[] nameBytes = utf8(entry.name);
            CRC32 crc32 = new CRC32();
            crc32.update(entry.data);
            long crc = entry.corruptCrc ? (crc32.getValue() ^ 0xFFFFFFFFL) : crc32.getValue();
            byte[] payload = entry.method == 8 ? deflateRaw(entry.data) : entry.data;
            int utf8Flags = entry.flags | 0x0800;

            le(out, 0x04034B50L, 4);
            le(out, 20, 2);
            le(out, utf8Flags, 2);
            le(out, entry.method, 2);
            le(out, 0, 2);
            le(out, 0x0021, 2);
            le(out, crc, 4);
            le(out, payload.length, 4);
            le(out, entry.data.length, 4);
            le(out, nameBytes.length, 2);
            le(out, 0, 2);
            out.write(nameBytes, 0, nameBytes.length);
            out.write(payload, 0, payload.length);

            le(central, 0x02014B50L, 4);
            le(central, 20, 2);
            le(central, 20, 2);
            le(central, utf8Flags, 2);
            le(central, entry.method, 2);
            le(central, 0, 2);
            le(central, 0x0021, 2);
            le(central, crc, 4);
            le(central, payload.length, 4);
            le(central, entry.data.length, 4);
            le(central, nameBytes.length, 2);
            le(central, 0, 2);
            le(central, 0, 2);
            le(central, 0, 2);
            le(central, 0, 2);
            le(central, 0, 4);
            le(central, offset, 4);
            central.write(nameBytes, 0, nameBytes.length);
        }
        int cdOffset = out.size();
        byte[] cdBytes = central.toByteArray();
        out.write(cdBytes, 0, cdBytes.length);
        le(out, 0x06054B50L, 4);
        le(out, 0, 2);
        le(out, 0, 2);
        le(out, entries.size(), 2);
        le(out, entries.size(), 2);
        le(out, cdBytes.length, 4);
        le(out, cdOffset, 4);
        le(out, 0, 2);
        return out.toByteArray();
    }

    private static void le(ByteArrayOutputStream out, long v, int size) {
        for (int i = 0; i < size; i++) {
            out.write((int) ((v >>> (8 * i)) & 0xFF));
        }
    }

    static String computeModulesToml(Map<String, byte[]> files) {
        Map<String, List<Map.Entry<String, byte[]>>> grouped = new TreeMap<>();
        for (Map.Entry<String, byte[]> entry : files.entrySet()) {
            String module = PnkArchive.moduleForPath(entry.getKey());
            if (module == null) {
                throw new IllegalArgumentException("unrecognized module path: " + entry.getKey());
            }
            List<Map.Entry<String, byte[]>> list = grouped.get(module);
            if (list == null) {
                list = new ArrayList<>();
                grouped.put(module, list);
            }
            list.add(new AbstractMap.SimpleImmutableEntry<>(entry.getKey(), entry.getValue()));
        }
        StringBuilder sb = new StringBuilder("[modules]\n");
        for (Map.Entry<String, List<Map.Entry<String, byte[]>>> group : grouped.entrySet()) {
            String mod = group.getKey();
            String digest = PnkArchive.canonicalModuleDigest(group.getValue());
            String impact = UpdateImpact.defaultForModule(mod).wireName();
            sb.append(mod).append(" = { sha256 = \"").append(digest)
                    .append("\", impact = \"").append(impact).append("\" }\n");
        }
        return sb.toString();
    }

    static String fullPatchesToml(boolean includeRawCut) {
        StringBuilder s = new StringBuilder();
        s.append("format = \"patch-ops/1\"\n\n")
                .append("[[op]]\n")
                .append("id = \"skip-intro\"\n")
                .append("op = \"nop\"\n")
                .append("module = \"main\"\n")
                .append("site = 0x1000\n")
                .append("expect = \"1F 20 03 D5\"\n")
                .append("count = 2\n\n")
                .append("[[op]]\n")
                .append("op = \"ret_const\"\n")
                .append("site = 0x2000\n")
                .append("expect = \"FD 7B BF A9\"\n")
                .append("value = 1\n\n")
                .append("[[op]]\n")
                .append("op = \"mov_imm\"\n")
                .append("site = 0x3000\n")
                .append("expect = \"08 00 80 52\"\n")
                .append("reg = \"w8\"\n")
                .append("value = 60\n\n")
                .append("[[op]]\n")
                .append("op = \"fmov_const\"\n")
                .append("site = 0x4000\n")
                .append("expect = \"00 10 2E 1E\"\n")
                .append("reg = \"s0\"\n")
                .append("value = 1.5\n\n")
                .append("[[op]]\n")
                .append("op = \"branch_skip\"\n")
                .append("site = 0x5000\n")
                .append("expect = \"05 00 00 54\"\n")
                .append("delta_insns = 4\n\n")
                .append("[[op]]\n")
                .append("op = \"fps_interval\"\n")
                .append("site = { find = \"E8 03 00 B9 ?? ?? ?? 94\", offset = 4, section = \"code\" }\n")
                .append("expect = \"08 00 80 52\"\n")
                .append("mode = \"from_target_fps\"\n")
                .append("when = \"fps:60\"\n\n")
                .append("[[op]]\n")
                .append("op = \"fps_step\"\n")
                .append("step_kind = \"step_word\"\n")
                .append("target_fps = 60\n")
                .append("steps = [{ kind = \"step_word\", offset = 0x6000 }]\n\n")
                .append("[[op]]\n")
                .append("op = \"aspect_float\"\n")
                .append("site = 0x7000\n")
                .append("expect = \"01 10 2E 1E\"\n")
                .append("formula = \"ratio\"\n")
                .append("when = \"screen_fill:active\"\n\n")
                .append("[[op]]\n")
                .append("op = \"drs_bound\"\n")
                .append("site = 0x8000\n")
                .append("expect = \"02 10 2E 1E\"\n")
                .append("min_scale = 0.75\n")
                .append("max_scale = 1.0\n\n")
                .append("[[op]]\n")
                .append("op = \"obs_anchor\"\n")
                .append("site = 0x9000\n")
                .append("expect = \"E0 03 1F AA\"\n")
                .append("name = \"game.frame.present\"\n\n")
                .append("[[patch]]\n")
                .append("op = \"engine_rule\"\n")
                .append("rule_name = \"ue_malloc\"\n")
                .append("expected_count = 2\n");
        if (includeRawCut) {
            s.append("\n[[raw_cut]]\n")
                    .append("id = \"custom-dolly\"\n")
                    .append("module = \"main\"\n")
                    .append("site = 0xA000\n")
                    .append("expect = \"1F 20 03 D5\"\n")
                    .append("bytes = \"00 00 80 52\"\n")
                    .append("reason = \"Adjusts camera dolly scale for non-16:9 menus.\"\n");
        }
        return s.toString();
    }

    static byte[] sampleCompatToml() {
        return utf8("format = \"pnk-compat/1\"\n\n"
                + "[overall]\n"
                + "status = \"playable\"\n"
                + "confidence = \"device-verified\"\n"
                + "tested_versions = [\"1.0.2\", \"1.0.1\"]\n"
                + "recommended_version = \"1.0.2\"\n"
                + "summary = \"Runs at 60 fps with native screen fill.\"\n\n"
                + "[features]\n"
                + "native_screen_fill = \"full\"\n"
                + "fps_60 = \"stable\"\n"
                + "audio = \"clean\"\n"
                + "saves = \"working\"\n"
                + "dual_screen_companion = \"supported\"\n"
                + "online_local = \"supported\"\n\n"
                + "[[device_reports]]\n"
                + "device = \"Handheld Device A\"\n"
                + "soc = \"SoC Example 1\"\n"
                + "gpu = \"Adreno 740\"\n"
                + "driver = \"Turnip 25.x\"\n"
                + "game_version = \"1.0.2\"\n"
                + "kit_version = \"1.0.0\"\n"
                + "app_version = \"0.3.0\"\n"
                + "status = \"playable\"\n"
                + "fps_avg = 59.8\n"
                + "fps_p1 = 55.1\n"
                + "screen_shape = \"20:9\"\n"
                + "tested_on = \"2026-12-14\"\n"
                + "notes = \"Smooth with prewarm seeds.\"\n\n"
                + "[[known_issues]]\n"
                + "id = \"shadow-flicker\"\n"
                + "severity = \"minor\"\n"
                + "drivers = [\"qualcomm\"]\n"
                + "summary = \"Minor water flicker on stock drivers.\"\n"
                + "workaround = \"Use Turnip driver.\"\n");
    }

    static byte[] sampleAnchorsToml() {
        return utf8("format = \"pnk-anchors/1\"\n\n"
                + "[[anchor]]\n"
                + "name = \"game.text.lookup\"\n"
                + "kind = \"code_hook\"\n"
                + "module = \"main\"\n"
                + "build = \"A1B2C3D4E5F6071899AABBCCDDEEFF00\"\n"
                + "site = \"0x1B4D0\"\n"
                + "expect = \"E0 03 1F AA\"\n"
                + "pattern = \"E0 03 1F AA ?? ?? ?? 94 60 02 00 34\"\n"
                + "abi = \"x0=table_ptr, w19=entry_id\"\n"
                + "summary = \"Lookup site for localized text tables.\"\n");
    }

    static byte[] sampleScreenToml() {
        return utf8("format = \"pnk-display/1\"\n\n"
                + "[support]\n"
                + "min_aspect = 1.0\n"
                + "max_aspect = 2.4\n"
                + "modes = [\"native_fill\", \"16:9\", \"20:9\", \"4:3\"]\n"
                + "grade = \"full\"\n"
                + "respect_safe_insets = true\n\n"
                + "[resolution]\n"
                + "strategy = \"hor_plus_vert_plus\"\n\n"
                + "[camera]\n"
                + "wider_fov_mode = \"maintain_y_fov\"\n"
                + "taller_fov_mode = \"maintain_x_fov\"\n\n"
                + "[ui]\n"
                + "mode = \"reanchor\"\n"
                + "engine_rules = \"display/ui_ue.toml\"\n");
    }

    static byte[] sampleContentToml() {
        return utf8("format = \"mistel-content-patch/1\"\n\n"
                + "[[patch]]\n"
                + "id = \"online-labels\"\n"
                + "when = \"feature:peanuts_online\"\n"
                + "kind = \"msbt\"\n"
                + "target = \"romfs:UI/Message/*/Common.szs!Common.msbt\"\n"
                + "expect_format = \"msbt\"\n\n"
                + "[patch.entries]\n"
                + "\"1042\" = { en = \"Online Service\" }\n");
    }

    static Map<String, byte[]> samplePayloadFiles(boolean includeRawCut) {
        Map<String, byte[]> files = new LinkedHashMap<>();
        files.put("compat.toml", sampleCompatToml());
        files.put("profile/game.tsv", utf8("key\tval\nheap_mb\t1024\n"));
        files.put("profile/patches.toml", utf8(fullPatchesToml(includeRawCut)));
        files.put("profile/anchors.toml", sampleAnchorsToml());
        files.put("shaders/base/shader_map.tsv", utf8("hash\tname\n0001\tvs_main\n"));
        files.put("shaders/builds/A1B2C3D4E5F6071899AABBCCDDEEFF00/vk_delta.tsv", utf8("idx\tstage\n1\tfrag\n"));
        files.put("shaders/builds/99887766554433221100FFEEDDCCBBAA/shader_map.tsv", utf8("hash\tname\n9999\tvs_old\n"));
        files.put("seeds/index.toml", utf8("format = \"pnk-seeds/1\"\n"));
        files.put("display/screen.toml", sampleScreenToml());
        files.put("content/labels.toml", sampleContentToml());
        return files;
    }

    static String buildFullKitToml(boolean rawCodeCuts, boolean typedPatches, String modulesSection) {
        return "format = \"pnk/1\"\n"
                + "id = \"peanuts/0100000000abc000\"\n"
                + "title_id = \"0100000000ABC000\"\n"
                + "name = \"Example Quest\"\n"
                + "version = \"1.0.0\"\n"
                + "released = \"2026-12-15\"\n"
                + "authors = [\"someone\"]\n"
                + "license = \"MIT\"\n"
                + "summary = \"Synthetic test kit.\"\n\n"
                + "[abi]\n"
                + "core_api = 2\n"
                + "min_app = \"0.3.0\"\n"
                + "profile_schema = 7\n"
                + "shader_chain = 1\n\n"
                + "[game]\n"
                + "program_id = \"0100000000ABC000\"\n"
                + "engine = \"ue4\"\n"
                + "category = \"action\"\n\n"
                + "[builds.\"1.0.2\"]\n"
                + "main = \"A1B2C3D4E5F6071899AABBCCDDEEFF00\"\n"
                + "status = \"verified\"\n"
                + "shaders = \"base+builds/A1B2C3D4E5F6071899AABBCCDDEEFF00\"\n"
                + "seeds = \"seeds/index.toml\"\n\n"
                + "[builds.\"1.0.1\"]\n"
                + "main = \"00FFEEDDCCBBAA998877665544332211\"\n"
                + "status = \"supported\"\n"
                + "shaders = \"base\"\n\n"
                + "[builds.\"1.0.0\"]\n"
                + "main = \"99887766554433221100FFEEDDCCBBAA\"\n"
                + "status = \"supported\"\n"
                + "shaders = \"standalone:builds/99887766554433221100FFEEDDCCBBAA\"\n\n"
                + "[capabilities]\n"
                + "runtime_tuning = true\n"
                + "typed_patches = " + typedPatches + "\n"
                + "raw_code_cuts = " + rawCodeCuts + "\n"
                + "content_recipes = true\n"
                + "native_screen_fill = true\n"
                + "custom_readers = false\n"
                + "anchors = true\n\n"
                + modulesSection;
    }

    static byte[] packArchive(byte[] kitToml, byte[] kitSig, Map<String, byte[]> payload, int payloadMethod) {
        List<ZipSpec> entries = new ArrayList<>();
        entries.add(new ZipSpec("kit.toml", kitToml, 0, 0));
        if (kitSig != null) {
            entries.add(new ZipSpec("kit.sig", kitSig, 0, 0));
        }
        for (Map.Entry<String, byte[]> entry : payload.entrySet()) {
            entries.add(new ZipSpec(entry.getKey(), entry.getValue(), payloadMethod, 0));
        }
        return buildZip(entries, null);
    }
}
