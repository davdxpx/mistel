package io.github.davdxpx.mistel.pnk;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Locale;
import java.util.Objects;

/** Multi-version game build and layered shader table resolver (pnk/1 section 5). */
public final class BuildResolver {

    public enum MatchKind {
        EXACT,
        PREFIX,
        UNLISTED_FALLBACK
    }

    public static final class ShaderPlan {

        public enum Kind {
            BASE_ONLY,
            LAYERED,
            STANDALONE
        }

        private final Kind kind;
        private final String baseDir;
        private final String deltaDir;
        private final List<String> baseFiles;
        private final List<String> deltaFiles;

        private ShaderPlan(Kind kind, String baseDir, String deltaDir,
                List<String> baseFiles, List<String> deltaFiles) {
            this.kind = kind;
            this.baseDir = baseDir;
            this.deltaDir = deltaDir;
            this.baseFiles = Collections.unmodifiableList(new ArrayList<>(baseFiles));
            this.deltaFiles = Collections.unmodifiableList(new ArrayList<>(deltaFiles));
        }

        public static ShaderPlan baseOnly(String baseDir, List<String> files) {
            return new ShaderPlan(Kind.BASE_ONLY, baseDir, null, files, Collections.<String>emptyList());
        }

        public static ShaderPlan layered(String baseDir, String deltaDir,
                List<String> baseFiles, List<String> deltaFiles) {
            return new ShaderPlan(Kind.LAYERED, baseDir, deltaDir, baseFiles, deltaFiles);
        }

        public static ShaderPlan standalone(String dir, List<String> files) {
            return new ShaderPlan(Kind.STANDALONE, dir, null, files, Collections.<String>emptyList());
        }

        public Kind kind() {
            return kind;
        }

        public String baseDir() {
            return baseDir;
        }

        public String deltaDir() {
            return deltaDir;
        }

        public List<String> baseFiles() {
            return baseFiles;
        }

        public List<String> deltaFiles() {
            return deltaFiles;
        }

        public List<String> allFiles() {
            if (deltaFiles.isEmpty()) {
                return baseFiles;
            }
            List<String> all = new ArrayList<>(baseFiles.size() + deltaFiles.size());
            all.addAll(baseFiles);
            all.addAll(deltaFiles);
            return Collections.unmodifiableList(all);
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) {
                return true;
            }
            if (!(o instanceof ShaderPlan)) {
                return false;
            }
            ShaderPlan that = (ShaderPlan) o;
            return kind == that.kind
                    && Objects.equals(baseDir, that.baseDir)
                    && Objects.equals(deltaDir, that.deltaDir)
                    && baseFiles.equals(that.baseFiles)
                    && deltaFiles.equals(that.deltaFiles);
        }

        @Override
        public int hashCode() {
            return Objects.hash(kind, baseDir, deltaDir, baseFiles, deltaFiles);
        }
    }

    public static final class ResolvedBuild {
        private final String version;
        private final String buildId;
        private final BuildEntry.Status status;
        private final MatchKind matchKind;
        private final ShaderSpec shaderSpec;
        private final ShaderPlan shaderPlan;
        private final String seedsIndex;

        public ResolvedBuild(String version, String buildId, BuildEntry.Status status,
                MatchKind matchKind, ShaderSpec shaderSpec, ShaderPlan shaderPlan, String seedsIndex) {
            this.version = version;
            this.buildId = Objects.requireNonNull(buildId, "buildId");
            this.status = Objects.requireNonNull(status, "status");
            this.matchKind = Objects.requireNonNull(matchKind, "matchKind");
            this.shaderSpec = Objects.requireNonNull(shaderSpec, "shaderSpec");
            this.shaderPlan = Objects.requireNonNull(shaderPlan, "shaderPlan");
            this.seedsIndex = seedsIndex;
        }

        public String version() {
            return version;
        }

        public String buildId() {
            return buildId;
        }

        public BuildEntry.Status status() {
            return status;
        }

        public MatchKind matchKind() {
            return matchKind;
        }

        public ShaderSpec shaderSpec() {
            return shaderSpec;
        }

        public ShaderPlan shaderPlan() {
            return shaderPlan;
        }

        public String seedsIndex() {
            return seedsIndex;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) {
                return true;
            }
            if (!(o instanceof ResolvedBuild)) {
                return false;
            }
            ResolvedBuild that = (ResolvedBuild) o;
            return Objects.equals(version, that.version)
                    && buildId.equals(that.buildId)
                    && status == that.status
                    && matchKind == that.matchKind
                    && shaderSpec.equals(that.shaderSpec)
                    && shaderPlan.equals(that.shaderPlan)
                    && Objects.equals(seedsIndex, that.seedsIndex);
        }

        @Override
        public int hashCode() {
            return Objects.hash(version, buildId, status, matchKind, shaderSpec, shaderPlan, seedsIndex);
        }
    }

    private BuildResolver() {
    }

    public static ResolvedBuild resolveBuild(KitManifest manifest, PnkArchive archive, String mainBuildId) {
        return resolveBuild(manifest, archive.entryPaths(), mainBuildId);
    }

    public static ResolvedBuild resolveBuild(KitManifest manifest, List<String> archivePaths, String mainBuildId) {
        String runtimeId = mainBuildId == null ? "" : mainBuildId;
        BuildEntry matched = null;
        MatchKind matchedKind = null;

        for (BuildEntry entry : manifest.builds().values()) {
            MatchKind kind = matchBuildId(entry.main(), runtimeId);
            if (kind == MatchKind.EXACT) {
                matched = entry;
                matchedKind = MatchKind.EXACT;
                break;
            }
            if (kind == MatchKind.PREFIX && matched == null) {
                matched = entry;
                matchedKind = MatchKind.PREFIX;
            }
        }

        if (matched != null) {
            ShaderPlan plan = buildShaderPlan(archivePaths, matched.shaders());
            return new ResolvedBuild(matched.version(), runtimeId, matched.status(), matchedKind,
                    matched.shaders(), plan, matched.seeds());
        }

        ShaderSpec fallback = ShaderSpec.base();
        return new ResolvedBuild(null, runtimeId, BuildEntry.Status.UNTESTED, MatchKind.UNLISTED_FALLBACK,
                fallback, buildShaderPlan(archivePaths, fallback), null);
    }

    private static MatchKind matchBuildId(String declared, String runtime) {
        String a = declared.toLowerCase(Locale.ROOT);
        String b = runtime.toLowerCase(Locale.ROOT);
        if (a.equals(b)) {
            return MatchKind.EXACT;
        }
        int minLen = Math.min(a.length(), b.length());
        if (minLen >= 16 && (a.startsWith(b) || b.startsWith(a))) {
            return MatchKind.PREFIX;
        }
        return null;
    }

    private static List<String> collectDirFiles(List<String> paths, String dir) {
        String prefix = dir.endsWith("/") ? dir : dir + "/";
        List<String> out = new ArrayList<>();
        for (String p : paths) {
            if (p.startsWith(prefix)) {
                out.add(p);
            }
        }
        return out;
    }

    private static ShaderPlan buildShaderPlan(List<String> paths, ShaderSpec spec) {
        String baseDir = "shaders/base";
        switch (spec.kind()) {
            case BASE:
                return ShaderPlan.baseOnly(baseDir, collectDirFiles(paths, baseDir));
            case BASE_PLUS: {
                String deltaDir = "shaders/" + spec.dir();
                return ShaderPlan.layered(baseDir, deltaDir,
                        collectDirFiles(paths, baseDir),
                        collectDirFiles(paths, deltaDir));
            }
            default: {
                String dir = "shaders/" + spec.dir();
                return ShaderPlan.standalone(dir, collectDirFiles(paths, dir));
            }
        }
    }
}
