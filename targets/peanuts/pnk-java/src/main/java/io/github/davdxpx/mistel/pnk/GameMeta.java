package io.github.davdxpx.mistel.pnk;

import java.util.Objects;

/** Target game metadata from {@code [game]} in {@code kit.toml}. Immutable. */
public final class GameMeta {

    /** Supported game engine classifications in {@code [game].engine}. */
    public enum Engine {
        NINTENDO("nintendo"),
        UE4("ue4"),
        UE5("ue5"),
        UNITY("unity"),
        CUSTOM("custom"),
        UNKNOWN("unknown");

        private final String wireName;

        Engine(String wireName) {
            this.wireName = wireName;
        }

        public String wireName() {
            return wireName;
        }

        public static Engine parse(String s) {
            for (Engine e : values()) {
                if (e.wireName.equals(s)) {
                    return e;
                }
            }
            return null;
        }
    }

    private final String programId;
    private final Engine engine;
    private final String category;
    private final String romfsMarker;

    public GameMeta(String programId, Engine engine, String category, String romfsMarker) {
        this.programId = Objects.requireNonNull(programId, "programId");
        this.engine = Objects.requireNonNull(engine, "engine");
        this.category = category;
        this.romfsMarker = romfsMarker;
    }

    public String programId() {
        return programId;
    }

    public Engine engine() {
        return engine;
    }

    public String category() {
        return category;
    }

    public String romfsMarker() {
        return romfsMarker;
    }

    @Override
    public boolean equals(Object o) {
        if (this == o) {
            return true;
        }
        if (!(o instanceof GameMeta)) {
            return false;
        }
        GameMeta that = (GameMeta) o;
        return programId.equals(that.programId)
                && engine == that.engine
                && Objects.equals(category, that.category)
                && Objects.equals(romfsMarker, that.romfsMarker);
    }

    @Override
    public int hashCode() {
        return Objects.hash(programId, engine, category, romfsMarker);
    }

    @Override
    public String toString() {
        return "GameMeta{programId=" + programId + ", engine=" + engine.wireName() + "}";
    }
}
