package io.github.davdxpx.mistel.pnk;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.Base64;
import java.util.Collections;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.TreeMap;

/** Parsed {@code kit.toml} manifest ({@code format = "pnk/1"}). Immutable. */
public final class KitManifest {

    private final String id;
    private final String titleId;
    private final String name;
    private final String version;
    private final String released;
    private final List<String> authors;
    private final String license;
    private final String source;
    private final String summary;
    private final List<byte[]> signers;
    private final AbiSpec abi;
    private final GameMeta game;
    private final Map<String, BuildEntry> builds;
    private final Capabilities capabilities;
    private final Map<String, ModuleDigest> modules;

    private KitManifest(String id, String titleId, String name, String version, String released,
            List<String> authors, String license, String source, String summary, List<byte[]> signers,
            AbiSpec abi, GameMeta game, Map<String, BuildEntry> builds, Capabilities capabilities,
            Map<String, ModuleDigest> modules) {
        this.id = id;
        this.titleId = titleId;
        this.name = name;
        this.version = version;
        this.released = released;
        this.authors = Collections.unmodifiableList(new ArrayList<>(authors));
        this.license = license;
        this.source = source;
        this.summary = summary;
        List<byte[]> copiedSigners = new ArrayList<>(signers.size());
        for (byte[] k : signers) {
            copiedSigners.add(k.clone());
        }
        this.signers = Collections.unmodifiableList(copiedSigners);
        this.abi = abi;
        this.game = game;
        this.builds = Collections.unmodifiableMap(new TreeMap<>(builds));
        this.capabilities = capabilities;
        this.modules = Collections.unmodifiableMap(new TreeMap<>(modules));
    }

    /** Parses and validates {@code kit.toml} ({@code pnk/1}). */
    public static KitManifest parse(byte[] bytes) throws PnkException {
        Map<String, Object> doc = PnkUtf8.parseStrictToml(bytes, "pnk/1", "kit.toml");
        String id = PnkUtf8.reqStr(doc, "id", "kit");
        String titleId = PnkUtf8.reqStr(doc, "title_id", "kit");
        if (!PnkUtf8.isHex(titleId, 16, 16, false)) {
            throw new PnkException("schema:kit.title_id", "title_id must be 16 hexadecimal digits");
        }
        String name = PnkUtf8.reqStr(doc, "name", "kit");
        String version = PnkUtf8.reqStr(doc, "version", "kit");
        String released = PnkUtf8.optStr(doc, "released", "kit");
        List<String> authors = PnkUtf8.optStrList(doc, "authors", "kit");
        String license = PnkUtf8.optStr(doc, "license", "kit");
        String source = PnkUtf8.optStr(doc, "source", "kit");
        String summary = PnkUtf8.optStr(doc, "summary", "kit");
        List<byte[]> signers = parseSigners(doc);

        Map<String, Object> abiTbl = PnkUtf8.reqTable(doc, "abi", "kit");
        List<String> needs = PnkUtf8.optStrList(abiTbl, "needs", "abi");
        AbiSpec.checkNeeds(needs);
        AbiSpec abi = new AbiSpec(
                PnkUtf8.reqPosU32(abiTbl, "core_api", "abi"),
                PnkUtf8.reqStr(abiTbl, "min_app", "abi"),
                PnkUtf8.reqPosU32(abiTbl, "profile_schema", "abi"),
                PnkUtf8.reqPosU32(abiTbl, "shader_chain", "abi"),
                PnkUtf8.optPosU32(abiTbl, "engine_baseline", "abi"),
                parseEngineHolds(abiTbl),
                needs);

        Map<String, Object> gameTbl = PnkUtf8.reqTable(doc, "game", "kit");
        String programId = PnkUtf8.reqStr(gameTbl, "program_id", "game");
        if (!PnkUtf8.isHex(programId, 16, 16, false) || !programId.equalsIgnoreCase(titleId)) {
            throw new PnkException("schema:game.program_id",
                    "game.program_id must be 16 hex digits matching title_id");
        }
        String engineStr = PnkUtf8.reqStr(gameTbl, "engine", "game");
        GameMeta.Engine engine = GameMeta.Engine.parse(engineStr);
        if (engine == null) {
            engine = GameMeta.Engine.UNKNOWN;
        }
        GameMeta game = new GameMeta(
                programId,
                engine,
                PnkUtf8.optStr(gameTbl, "category", "game"),
                PnkUtf8.optStr(gameTbl, "romfs_marker", "game"));

        Map<String, Object> capTbl = PnkUtf8.reqTable(doc, "capabilities", "kit");
        Capabilities capabilities = new Capabilities(
                PnkUtf8.optBool(capTbl, "runtime_tuning", false, "capabilities"),
                PnkUtf8.optBool(capTbl, "typed_patches", false, "capabilities"),
                PnkUtf8.optBool(capTbl, "raw_code_cuts", false, "capabilities"),
                PnkUtf8.optBool(capTbl, "content_recipes", false, "capabilities"),
                PnkUtf8.optBool(capTbl, "native_screen_fill", false, "capabilities"),
                PnkUtf8.optBool(capTbl, "custom_readers", false, "capabilities"),
                PnkUtf8.optBool(capTbl, "anchors", false, "capabilities"));

        Map<String, BuildEntry> builds = parseBuilds(doc);
        Map<String, ModuleDigest> modules = parseModules(doc);

        return new KitManifest(id, titleId, name, version, released, authors, license, source, summary,
                signers, abi, game, builds, capabilities, modules);
    }

    @SuppressWarnings("unchecked")
    private static List<AbiSpec.EngineHold> parseEngineHolds(Map<String, Object> abiTbl) throws PnkException {
        if (!abiTbl.containsKey("engine_holds")) {
            return Collections.emptyList();
        }
        Object raw = abiTbl.get("engine_holds");
        if (!(raw instanceof List)) {
            throw new PnkException("schema:abi.engine_holds",
                    "abi.engine_holds must be an array of tables");
        }
        List<?> arr = (List<?>) raw;
        List<AbiSpec.EngineHold> holds = new ArrayList<>(arr.size());
        for (int i = 0; i < arr.size(); i++) {
            Object item = arr.get(i);
            if (!(item instanceof Map)) {
                throw new PnkException("schema:abi.engine_holds",
                        "abi.engine_holds[" + i + "] must be a table");
            }
            Map<String, Object> t = (Map<String, Object>) item;
            Object gateVal = t.get("gate");
            if (!(gateVal instanceof String) || ((String) gateVal).isEmpty()) {
                throw new PnkException("schema:abi.engine_holds",
                        "abi.engine_holds[" + i + "].gate must be a non-empty string");
            }
            Object reasonVal = t.get("reason");
            if (!(reasonVal instanceof String) || ((String) reasonVal).isEmpty()) {
                throw new PnkException("schema:abi.engine_holds",
                        "abi.engine_holds[" + i + "].reason must be a non-empty string");
            }
            holds.add(new AbiSpec.EngineHold((String) gateVal, (String) reasonVal));
        }
        return holds;
    }

    private static List<byte[]> parseSigners(Map<String, Object> doc) throws PnkException {
        List<String> rawList = PnkUtf8.optStrList(doc, "signers", "kit");
        List<byte[]> out = new ArrayList<>(rawList.size());
        for (String raw : rawList) {
            byte[] decoded;
            try {
                decoded = Base64.getDecoder().decode(raw);
            } catch (IllegalArgumentException e) {
                throw new PnkException("schema:kit.signers",
                        "each signer must be a 32-byte canonical base64 Ed25519 key");
            }
            if (decoded.length != 32 || !Base64.getEncoder().encodeToString(decoded).equals(raw)) {
                throw new PnkException("schema:kit.signers",
                        "each signer must be a 32-byte canonical base64 Ed25519 key");
            }
            out.add(decoded);
        }
        return out;
    }

    @SuppressWarnings("unchecked")
    private static Map<String, BuildEntry> parseBuilds(Map<String, Object> doc) throws PnkException {
        Map<String, BuildEntry> builds = new TreeMap<>();
        Map<String, Object> tbl = PnkUtf8.optTable(doc, "builds", "kit");
        if (tbl == null) {
            return builds;
        }
        for (Map.Entry<String, Object> entry : tbl.entrySet()) {
            String ver = entry.getKey();
            if (ver.isEmpty()) {
                throw new PnkException("schema:builds", "build version key cannot be empty");
            }
            if (!(entry.getValue() instanceof Map)) {
                throw new PnkException("schema:builds", "builds." + ver + " must be a table");
            }
            Map<String, Object> b = (Map<String, Object>) entry.getValue();
            String scope = "builds." + ver;
            String main = PnkUtf8.reqStr(b, "main", scope);
            if (!PnkUtf8.isHex(main, 1, 64, false)) {
                throw new PnkException("schema:builds.main", ver + ": main must be 1..64 hex digits");
            }
            String sdk = PnkUtf8.optStr(b, "sdk", scope);
            if (sdk != null && !PnkUtf8.isHex(sdk, 1, 64, false)) {
                throw new PnkException("schema:builds.sdk", ver + ": sdk must be 1..64 hex digits");
            }
            String statusStr = PnkUtf8.reqStr(b, "status", scope);
            BuildEntry.Status status = BuildEntry.Status.parse(statusStr);
            if (status == null) {
                status = BuildEntry.Status.UNTESTED;
            }
            String shadersStr = PnkUtf8.optStr(b, "shaders", scope);
            ShaderSpec shaders = shadersStr == null ? ShaderSpec.base() : ShaderSpec.parse(shadersStr);
            String seeds = PnkUtf8.optStr(b, "seeds", scope);
            if (seeds != null && !PnkArchive.isValidEntryPath(seeds, false)) {
                throw new PnkException("schema:builds.seeds", ver + ": invalid seeds path: " + seeds);
            }
            builds.put(ver, new BuildEntry(ver, main, sdk, status, shaders, seeds));
        }
        return builds;
    }

    @SuppressWarnings("unchecked")
    private static Map<String, ModuleDigest> parseModules(Map<String, Object> doc) throws PnkException {
        Map<String, Object> tbl = PnkUtf8.reqTable(doc, "modules", "kit");
        Map<String, ModuleDigest> modules = new TreeMap<>();
        for (Map.Entry<String, Object> entry : tbl.entrySet()) {
            String modName = entry.getKey();
            if (!PnkArchive.KNOWN_MODULES.contains(modName)) {
                throw new PnkException("schema:modules", "unknown module in [modules]: " + modName);
            }
            if (!(entry.getValue() instanceof Map)) {
                throw new PnkException("schema:modules", "modules." + modName + " must be a table");
            }
            Map<String, Object> m = (Map<String, Object>) entry.getValue();
            String scope = "modules." + modName;
            String sha256 = PnkUtf8.reqStr(m, "sha256", scope);
            if (!PnkUtf8.isHex(sha256, 64, 64, true)) {
                throw new PnkException("schema:modules.sha256",
                        modName + ": sha256 must be 64 lower-case hex digits");
            }
            String impactStr = PnkUtf8.reqStr(m, "impact", scope);
            UpdateImpact impact = UpdateImpact.parse(impactStr);
            if (impact == null) {
                throw new PnkException("schema:modules.impact", modName + ": unknown impact: " + impactStr);
            }
            String codeSha256 = PnkUtf8.optStr(m, "code_sha256", scope);
            if (codeSha256 != null && !PnkUtf8.isHex(codeSha256, 64, 64, true)) {
                throw new PnkException("schema:modules.code_sha256",
                        modName + ": code_sha256 must be 64 lower-case hex digits");
            }
            modules.put(modName, new ModuleDigest(sha256, impact, codeSha256));
        }
        if (!modules.containsKey("profile")) {
            throw new PnkException("schema:modules", "[modules] must include `profile`");
        }
        return modules;
    }

    public String id() {
        return id;
    }

    public String titleId() {
        return titleId;
    }

    public String name() {
        return name;
    }

    public String version() {
        return version;
    }

    public String released() {
        return released;
    }

    public List<String> authors() {
        return authors;
    }

    public String license() {
        return license;
    }

    public String source() {
        return source;
    }

    public String summary() {
        return summary;
    }

    public List<byte[]> signers() {
        List<byte[]> out = new ArrayList<>(signers.size());
        for (byte[] k : signers) {
            out.add(k.clone());
        }
        return Collections.unmodifiableList(out);
    }

    public AbiSpec abi() {
        return abi;
    }

    public GameMeta game() {
        return game;
    }

    public Map<String, BuildEntry> builds() {
        return builds;
    }

    public Capabilities capabilities() {
        return capabilities;
    }

    public Map<String, ModuleDigest> modules() {
        return modules;
    }

    @Override
    public boolean equals(Object o) {
        if (this == o) {
            return true;
        }
        if (!(o instanceof KitManifest)) {
            return false;
        }
        KitManifest that = (KitManifest) o;
        if (signers.size() != that.signers.size()) {
            return false;
        }
        for (int i = 0; i < signers.size(); i++) {
            if (!Arrays.equals(signers.get(i), that.signers.get(i))) {
                return false;
            }
        }
        return id.equals(that.id)
                && titleId.equals(that.titleId)
                && name.equals(that.name)
                && version.equals(that.version)
                && Objects.equals(released, that.released)
                && authors.equals(that.authors)
                && Objects.equals(license, that.license)
                && Objects.equals(source, that.source)
                && Objects.equals(summary, that.summary)
                && abi.equals(that.abi)
                && game.equals(that.game)
                && builds.equals(that.builds)
                && capabilities.equals(that.capabilities)
                && modules.equals(that.modules);
    }

    @Override
    public int hashCode() {
        int result = Objects.hash(id, titleId, name, version, released, authors, license, source,
                summary, abi, game, builds, capabilities, modules);
        for (byte[] k : signers) {
            result = 31 * result + Arrays.hashCode(k);
        }
        return result;
    }
}
