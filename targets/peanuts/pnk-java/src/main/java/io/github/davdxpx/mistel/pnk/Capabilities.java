package io.github.davdxpx.mistel.pnk;

import java.util.Objects;

/** Upfront capability declarations from {@code [capabilities]} in {@code kit.toml}. Immutable. */
public final class Capabilities {

    public static final Capabilities NONE = new Capabilities(false, false, false, false, false, false, false);

    private final boolean runtimeTuning;
    private final boolean typedPatches;
    private final boolean rawCodeCuts;
    private final boolean contentRecipes;
    private final boolean nativeScreenFill;
    private final boolean customReaders;
    private final boolean anchors;

    public Capabilities(boolean runtimeTuning, boolean typedPatches, boolean rawCodeCuts,
            boolean contentRecipes, boolean nativeScreenFill, boolean customReaders, boolean anchors) {
        this.runtimeTuning = runtimeTuning;
        this.typedPatches = typedPatches;
        this.rawCodeCuts = rawCodeCuts;
        this.contentRecipes = contentRecipes;
        this.nativeScreenFill = nativeScreenFill;
        this.customReaders = customReaders;
        this.anchors = anchors;
    }

    public boolean runtimeTuning() {
        return runtimeTuning;
    }

    public boolean typedPatches() {
        return typedPatches;
    }

    public boolean rawCodeCuts() {
        return rawCodeCuts;
    }

    public boolean contentRecipes() {
        return contentRecipes;
    }

    public boolean nativeScreenFill() {
        return nativeScreenFill;
    }

    public boolean customReaders() {
        return customReaders;
    }

    public boolean anchors() {
        return anchors;
    }

    @Override
    public boolean equals(Object o) {
        if (this == o) {
            return true;
        }
        if (!(o instanceof Capabilities)) {
            return false;
        }
        Capabilities that = (Capabilities) o;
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

    @Override
    public String toString() {
        return "Capabilities{runtimeTuning=" + runtimeTuning + ", typedPatches=" + typedPatches
                + ", rawCodeCuts=" + rawCodeCuts + ", contentRecipes=" + contentRecipes
                + ", nativeScreenFill=" + nativeScreenFill + ", customReaders=" + customReaders
                + ", anchors=" + anchors + "}";
    }
}
