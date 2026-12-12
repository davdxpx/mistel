package io.github.davdxpx.mistel.pnk.testing;

import io.github.davdxpx.mistel.pnk.PnkException;
import java.util.Arrays;
import java.util.Objects;

/** Minimal assertions for tests executed by {@link RunTests}. */
public final class Check {

    public interface Action {
        void run() throws Exception;
    }

    private Check() {
    }

    public static void equal(Object expected, Object actual) {
        if (!Objects.equals(expected, actual)) {
            throw new AssertionError("expected " + show(expected) + ", got " + show(actual));
        }
    }

    public static void bytesEqual(byte[] expected, byte[] actual) {
        if (!Arrays.equals(expected, actual)) {
            throw new AssertionError("byte arrays differ: expected " + Arrays.toString(expected)
                    + ", got " + Arrays.toString(actual));
        }
    }

    public static void isTrue(boolean condition, String message) {
        if (!condition) {
            throw new AssertionError(message);
        }
    }

    public static void fail(String message) {
        throw new AssertionError(message);
    }

    public static PnkException pnkError(String expectedCode, Action action) {
        try {
            action.run();
        } catch (PnkException e) {
            if (!expectedCode.equals(e.code())) {
                throw new AssertionError("expected PnkException code \"" + expectedCode
                        + "\", got \"" + e.code() + "\" (" + e.detail() + ")", e);
            }
            return e;
        } catch (Throwable t) {
            throw new AssertionError("expected PnkException(" + expectedCode + "), got " + t, t);
        }
        throw new AssertionError("expected PnkException(" + expectedCode + "), but nothing was thrown");
    }

    private static String show(Object value) {
        if (value == null) {
            return "null";
        }
        if (value instanceof String) {
            return "\"" + value + "\"";
        }
        return value + " (" + value.getClass().getSimpleName() + ")";
    }
}
