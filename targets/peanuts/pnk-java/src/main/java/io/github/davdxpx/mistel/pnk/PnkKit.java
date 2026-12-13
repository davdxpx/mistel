package io.github.davdxpx.mistel.pnk;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Map;

/**
 * Top-level .pnk loader enforcing container rules, Ed25519 signatures, canonical per-module
 * SHA-256 digests, and capability invariants before returning an immutable verified kit.
 */
public final class PnkKit {

    private final PnkArchive archive;
    private final KitManifest manifest;
    private final TrustEvaluator.VerificationResult verification;
    private final TrustEvaluator.CapabilityPolicy capabilityPolicy;
    private final CompatReport compat;
    private final RuntimeConfig runtime;
    private final PatchSet patches;
    private final AnchorsManifest anchors;
    private final ScreenConfig screen;
    private final List<ContentRecipe> contentRecipes;

    private PnkKit(PnkArchive archive, KitManifest manifest,
            TrustEvaluator.VerificationResult verification,
            TrustEvaluator.CapabilityPolicy capabilityPolicy,
            CompatReport compat, RuntimeConfig runtime, PatchSet patches, AnchorsManifest anchors,
            ScreenConfig screen, List<ContentRecipe> contentRecipes) {
        this.archive = archive;
        this.manifest = manifest;
        this.verification = verification;
        this.capabilityPolicy = capabilityPolicy;
        this.compat = compat;
        this.runtime = runtime;
        this.patches = patches;
        this.anchors = anchors;
        this.screen = screen;
        this.contentRecipes = Collections.unmodifiableList(new ArrayList<>(contentRecipes));
    }

    public static PnkKit load(byte[] archiveBytes) throws PnkException {
        return load(archiveBytes, TrustPolicy.empty());
    }

    public static PnkKit load(byte[] archiveBytes, TrustPolicy policy) throws PnkException {
        PnkArchive archive = PnkArchive.open(archiveBytes);
        byte[] kitToml = archive.internalEntries().get("kit.toml");
        byte[] kitSig = archive.internalEntries().get("kit.sig");

        KitManifest manifest = KitManifest.parse(kitToml);
        TrustEvaluator.VerificationResult verification =
                TrustEvaluator.verify(kitToml, kitSig, manifest.signers(), policy);

        verifyModules(archive, manifest);
        enforceModuleCapabilities(archive, manifest);

        byte[] compatBytes = archive.internalEntries().get("compat.toml");
        CompatReport compat = compatBytes == null ? null : CompatReport.parse(compatBytes);

        byte[] runtimeBytes = archive.internalEntries().get("profile/runtime.toml");
        RuntimeConfig runtime = null;
        if (runtimeBytes != null) {
            if (!manifest.capabilities().runtimeTuning()) {
                throw new PnkException("capability",
                        "archive contains profile/runtime.toml but capabilities.runtime_tuning is false");
            }
            runtime = RuntimeConfig.parse(runtimeBytes);
        }

        byte[] patchesBytes = archive.internalEntries().get("profile/patches.toml");
        PatchSet patches = patchesBytes == null ? null : PatchSet.parse(patchesBytes, manifest.capabilities());

        byte[] anchorsBytes = archive.internalEntries().get("profile/anchors.toml");
        AnchorsManifest anchors = anchorsBytes == null ? null
                : AnchorsManifest.parse(anchorsBytes, manifest.capabilities());

        byte[] screenBytes = archive.internalEntries().get("display/screen.toml");
        ScreenConfig screen = screenBytes == null ? null : ScreenConfig.parse(screenBytes);

        List<ContentRecipe> contentRecipes = new ArrayList<>();
        for (Map.Entry<String, byte[]> entry : archive.internalEntries().entrySet()) {
            String path = entry.getKey();
            if (path.startsWith("content/") && path.endsWith(".toml")) {
                contentRecipes.add(ContentRecipe.parse(path, entry.getValue()));
            }
        }

        TrustEvaluator.CapabilityPolicy capPolicy =
                TrustEvaluator.evaluateCapabilities(verification.tier(), manifest.capabilities());

        return new PnkKit(archive, manifest, verification, capPolicy,
                compat, runtime, patches, anchors, screen, contentRecipes);
    }

    private static void verifyModules(PnkArchive archive, KitManifest manifest) throws PnkException {
        Map<String, String> actual = archive.moduleDigests();
        for (Map.Entry<String, ModuleDigest> expected : manifest.modules().entrySet()) {
            String mod = expected.getKey();
            String got = actual.get(mod);
            if (got == null) {
                throw new PnkException("digest",
                        "module \"" + mod + "\" is declared in [modules] but has no files in the archive");
            }
            if (!got.equals(expected.getValue().sha256())) {
                throw new PnkException("digest",
                        "module \"" + mod + "\" SHA-256 mismatch (expected "
                                + expected.getValue().sha256() + ", got " + got + ")");
            }
        }
        for (String mod : actual.keySet()) {
            if (!manifest.modules().containsKey(mod)) {
                throw new PnkException("digest",
                        "archive contains files for module \"" + mod + "\" which is missing from [modules]");
            }
        }
    }

    private static void enforceModuleCapabilities(PnkArchive archive, KitManifest manifest) throws PnkException {
        Capabilities caps = manifest.capabilities();
        for (String path : archive.internalEntries().keySet()) {
            if (!caps.contentRecipes() && path.startsWith("content/")) {
                throw new PnkException("capability",
                        "archive contains content/ but capabilities.content_recipes is false");
            }
            if (!caps.nativeScreenFill() && path.startsWith("display/")) {
                throw new PnkException("capability",
                        "archive contains display/ but capabilities.native_screen_fill is false");
            }
            if (!caps.customReaders() && path.startsWith("readers/")) {
                throw new PnkException("capability",
                        "archive contains readers/ but capabilities.custom_readers is false");
            }
        }
    }

    public BuildResolver.ResolvedBuild resolveBuild(String mainBuildId) {
        return BuildResolver.resolveBuild(manifest, archive, mainBuildId);
    }

    public PnkArchive archive() {
        return archive;
    }

    public KitManifest manifest() {
        return manifest;
    }

    public TrustEvaluator.VerificationResult verification() {
        return verification;
    }

    public TrustEvaluator.CapabilityPolicy capabilityPolicy() {
        return capabilityPolicy;
    }

    public CompatReport compat() {
        return compat;
    }

    public RuntimeConfig runtime() {
        return runtime;
    }

    public PatchSet patches() {
        return patches;
    }

    public AnchorsManifest anchors() {
        return anchors;
    }

    public ScreenConfig screen() {
        return screen;
    }

    public List<ContentRecipe> contentRecipes() {
        return contentRecipes;
    }
}
