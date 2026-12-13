package io.github.davdxpx.mistel.pnk;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Objects;
import java.util.Set;
import java.util.TreeSet;

/** Granular update impact calculation between two {@link KitManifest} versions (pnk/1 section 9). */
public final class UpdateDiff {

    public enum ChangeKind {
        ADDED,
        REMOVED,
        MODIFIED
    }

    public static final class ModuleChange {
        private final String module;
        private final ChangeKind kind;
        private final UpdateImpact impact;

        public ModuleChange(String module, ChangeKind kind, UpdateImpact impact) {
            this.module = Objects.requireNonNull(module, "module");
            this.kind = Objects.requireNonNull(kind, "kind");
            this.impact = Objects.requireNonNull(impact, "impact");
        }

        public String module() {
            return module;
        }

        public ChangeKind kind() {
            return kind;
        }

        public UpdateImpact impact() {
            return impact;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) {
                return true;
            }
            if (!(o instanceof ModuleChange)) {
                return false;
            }
            ModuleChange that = (ModuleChange) o;
            return module.equals(that.module) && kind == that.kind && impact == that.impact;
        }

        @Override
        public int hashCode() {
            return Objects.hash(module, kind, impact);
        }
    }

    public static final class Result {
        private final UpdateImpact impact;
        private final List<ModuleChange> changes;
        private final boolean metadataChanged;

        public Result(UpdateImpact impact, List<ModuleChange> changes, boolean metadataChanged) {
            this.impact = Objects.requireNonNull(impact, "impact");
            this.changes = Collections.unmodifiableList(new ArrayList<>(changes));
            this.metadataChanged = metadataChanged;
        }

        public UpdateImpact impact() {
            return impact;
        }

        public List<ModuleChange> changes() {
            return changes;
        }

        public boolean metadataChanged() {
            return metadataChanged;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) {
                return true;
            }
            if (!(o instanceof Result)) {
                return false;
            }
            Result that = (Result) o;
            return impact == that.impact
                    && changes.equals(that.changes)
                    && metadataChanged == that.metadataChanged;
        }

        @Override
        public int hashCode() {
            return Objects.hash(impact, changes, metadataChanged);
        }
    }

    private UpdateDiff() {
    }

    public static UpdateImpact diffImpact(KitManifest oldManifest, KitManifest newManifest) {
        return diff(oldManifest, newManifest).impact();
    }

    public static Result diff(KitManifest oldManifest, KitManifest newManifest) {
        Set<String> names = new TreeSet<>();
        names.addAll(oldManifest.modules().keySet());
        names.addAll(newManifest.modules().keySet());

        List<ModuleChange> changes = new ArrayList<>();
        UpdateImpact maxImpact = UpdateImpact.NONE;

        for (String name : names) {
            ModuleDigest oldMod = oldManifest.modules().get(name);
            ModuleDigest newMod = newManifest.modules().get(name);
            if (oldMod == null && newMod != null) {
                UpdateImpact imp = newMod.codeSha256() != null
                        ? UpdateImpact.max(newMod.impact(), UpdateImpact.CODE) : newMod.impact();
                maxImpact = UpdateImpact.max(maxImpact, imp);
                changes.add(new ModuleChange(name, ChangeKind.ADDED, imp));
            } else if (oldMod != null && newMod == null) {
                UpdateImpact imp = UpdateImpact.max(oldMod.impact(), UpdateImpact.defaultForModule(name));
                maxImpact = UpdateImpact.max(maxImpact, imp);
                changes.add(new ModuleChange(name, ChangeKind.REMOVED, imp));
            } else if (oldMod != null && newMod != null && !oldMod.sha256().equals(newMod.sha256())) {
                UpdateImpact imp = modifiedImpact(oldMod, newMod);
                maxImpact = UpdateImpact.max(maxImpact, imp);
                changes.add(new ModuleChange(name, ChangeKind.MODIFIED, imp));
            }
        }

        boolean metadataChanged = !oldManifest.version().equals(newManifest.version())
                || !oldManifest.name().equals(newManifest.name())
                || !Objects.equals(oldManifest.released(), newManifest.released())
                || !Objects.equals(oldManifest.summary(), newManifest.summary())
                || !oldManifest.authors().equals(newManifest.authors())
                || !oldManifest.builds().equals(newManifest.builds());

        if (maxImpact == UpdateImpact.NONE && metadataChanged) {
            maxImpact = UpdateImpact.META;
        }

        return new Result(maxImpact, changes, metadataChanged);
    }

    /**
     * Impact of a module whose digest changed. A module that declares {@code code_sha256} rises to {@code code} only
     * when that part changed, or when only one side declares it; otherwise the declared impacts hold.
     */
    static UpdateImpact modifiedImpact(ModuleDigest oldMod, ModuleDigest newMod) {
        UpdateImpact declared = UpdateImpact.max(newMod.impact(), oldMod.impact());
        String a = oldMod.codeSha256();
        String b = newMod.codeSha256();
        if (a == null && b == null) {
            return declared;
        }
        if (a != null && a.equals(b)) {
            return declared;
        }
        return UpdateImpact.max(declared, UpdateImpact.CODE);
    }
}
