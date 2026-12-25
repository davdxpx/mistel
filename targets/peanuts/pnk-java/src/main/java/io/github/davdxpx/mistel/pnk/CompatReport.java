package io.github.davdxpx.mistel.pnk;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Set;

/** Parsed {@code compat.toml} compatibility report ({@code format = "pnk-compat/1"}). Immutable. */
public final class CompatReport {

    public enum Status {
        PERFECT("perfect"),
        PLAYABLE("playable"),
        INGAME("ingame"),
        MENUS("menus"),
        BOOTS("boots"),
        BROKEN("broken");

        private final String wireName;

        Status(String wireName) {
            this.wireName = wireName;
        }

        public String wireName() {
            return wireName;
        }

        public static Status parse(String s) {
            for (Status st : values()) {
                if (st.wireName.equals(s)) {
                    return st;
                }
            }
            return null;
        }
    }

    public enum Confidence {
        DEVICE_VERIFIED("device-verified"),
        COMMUNITY_TESTED("community-tested"),
        EXPERIMENTAL("experimental");

        private final String wireName;

        Confidence(String wireName) {
            this.wireName = wireName;
        }

        public String wireName() {
            return wireName;
        }

        public static Confidence parse(String s) {
            for (Confidence c : values()) {
                if (c.wireName.equals(s)) {
                    return c;
                }
            }
            return null;
        }
    }

    public enum Severity {
        BLOCKER("blocker"),
        MAJOR("major"),
        MINOR("minor"),
        COSMETIC("cosmetic");

        private final String wireName;

        Severity(String wireName) {
            this.wireName = wireName;
        }

        public String wireName() {
            return wireName;
        }

        public static Severity parse(String s) {
            for (Severity sev : values()) {
                if (sev.wireName.equals(s)) {
                    return sev;
                }
            }
            return null;
        }
    }

    public static final class Overall {
        private final Status status;
        private final Confidence confidence;
        private final List<String> testedVersions;
        private final String recommendedVersion;
        private final String summary;

        public Overall(Status status, Confidence confidence, List<String> testedVersions,
                String recommendedVersion, String summary) {
            this.status = Objects.requireNonNull(status, "status");
            this.confidence = Objects.requireNonNull(confidence, "confidence");
            this.testedVersions = Collections.unmodifiableList(new ArrayList<>(testedVersions));
            this.recommendedVersion = recommendedVersion;
            this.summary = summary;
        }

        public Status status() {
            return status;
        }

        public Confidence confidence() {
            return confidence;
        }

        public List<String> testedVersions() {
            return testedVersions;
        }

        public String recommendedVersion() {
            return recommendedVersion;
        }

        public String summary() {
            return summary;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) {
                return true;
            }
            if (!(o instanceof Overall)) {
                return false;
            }
            Overall that = (Overall) o;
            return status == that.status
                    && confidence == that.confidence
                    && testedVersions.equals(that.testedVersions)
                    && Objects.equals(recommendedVersion, that.recommendedVersion)
                    && Objects.equals(summary, that.summary);
        }

        @Override
        public int hashCode() {
            return Objects.hash(status, confidence, testedVersions, recommendedVersion, summary);
        }
    }

    public static final class Features {
        public static final Features EMPTY = new Features(null, null, null, null, null, null);

        private final String nativeScreenFill;
        private final String fps60;
        private final String audio;
        private final String saves;
        private final String dualScreenCompanion;
        private final String onlineLocal;

        public Features(String nativeScreenFill, String fps60, String audio, String saves,
                String dualScreenCompanion, String onlineLocal) {
            this.nativeScreenFill = nativeScreenFill;
            this.fps60 = fps60;
            this.audio = audio;
            this.saves = saves;
            this.dualScreenCompanion = dualScreenCompanion;
            this.onlineLocal = onlineLocal;
        }

        public String nativeScreenFill() {
            return nativeScreenFill;
        }

        public String fps60() {
            return fps60;
        }

        public String audio() {
            return audio;
        }

        public String saves() {
            return saves;
        }

        public String dualScreenCompanion() {
            return dualScreenCompanion;
        }

        public String onlineLocal() {
            return onlineLocal;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) {
                return true;
            }
            if (!(o instanceof Features)) {
                return false;
            }
            Features that = (Features) o;
            return Objects.equals(nativeScreenFill, that.nativeScreenFill)
                    && Objects.equals(fps60, that.fps60)
                    && Objects.equals(audio, that.audio)
                    && Objects.equals(saves, that.saves)
                    && Objects.equals(dualScreenCompanion, that.dualScreenCompanion)
                    && Objects.equals(onlineLocal, that.onlineLocal);
        }

        @Override
        public int hashCode() {
            return Objects.hash(nativeScreenFill, fps60, audio, saves, dualScreenCompanion, onlineLocal);
        }
    }

    public static final class DeviceReport {
        private final String device;
        private final String soc;
        private final String gpu;
        private final String driver;
        private final String gameVersion;
        private final String kitVersion;
        private final String appVersion;
        private final Status status;
        private final Double fpsAvg;
        private final Double fpsP1;
        private final Double tempCAvg;
        private final Double tempCPeak;
        private final Double powerWAvg;
        private final Double cpuFrameMs;
        private final Double gpuFrameMs;
        private final Double ramPeakMb;
        private final Double ramDriftMbPerMin;
        private final Double renderPassesAvg;
        private final String screenShape;
        private final String testedOn;
        private final String notes;

        public DeviceReport(String device, String soc, String gpu, String driver, String gameVersion,
                String kitVersion, String appVersion, Status status, Double fpsAvg, Double fpsP1,
                String screenShape, String testedOn, String notes) {
            this(device, soc, gpu, driver, gameVersion, kitVersion, appVersion, status,
                    fpsAvg, fpsP1, null, null, null, null, null, null, null, null,
                    screenShape, testedOn, notes);
        }

        public DeviceReport(String device, String soc, String gpu, String driver, String gameVersion,
                String kitVersion, String appVersion, Status status, Double fpsAvg, Double fpsP1,
                Double tempCAvg, Double tempCPeak, Double powerWAvg, Double cpuFrameMs,
                Double gpuFrameMs, Double ramPeakMb, Double ramDriftMbPerMin, Double renderPassesAvg,
                String screenShape, String testedOn, String notes) {
            this.device = Objects.requireNonNull(device, "device");
            this.soc = soc;
            this.gpu = gpu;
            this.driver = driver;
            this.gameVersion = Objects.requireNonNull(gameVersion, "gameVersion");
            this.kitVersion = kitVersion;
            this.appVersion = appVersion;
            this.status = Objects.requireNonNull(status, "status");
            this.fpsAvg = fpsAvg;
            this.fpsP1 = fpsP1;
            this.tempCAvg = tempCAvg;
            this.tempCPeak = tempCPeak;
            this.powerWAvg = powerWAvg;
            this.cpuFrameMs = cpuFrameMs;
            this.gpuFrameMs = gpuFrameMs;
            this.ramPeakMb = ramPeakMb;
            this.ramDriftMbPerMin = ramDriftMbPerMin;
            this.renderPassesAvg = renderPassesAvg;
            this.screenShape = screenShape;
            this.testedOn = testedOn;
            this.notes = notes;
        }

        public String device() {
            return device;
        }

        public String soc() {
            return soc;
        }

        public String gpu() {
            return gpu;
        }

        public String driver() {
            return driver;
        }

        public String gameVersion() {
            return gameVersion;
        }

        public String kitVersion() {
            return kitVersion;
        }

        public String appVersion() {
            return appVersion;
        }

        public Status status() {
            return status;
        }

        public Double fpsAvg() {
            return fpsAvg;
        }

        public Double fpsP1() {
            return fpsP1;
        }

        public Double tempCAvg() {
            return tempCAvg;
        }

        public Double tempCPeak() {
            return tempCPeak;
        }

        public Double powerWAvg() {
            return powerWAvg;
        }

        public Double cpuFrameMs() {
            return cpuFrameMs;
        }

        public Double gpuFrameMs() {
            return gpuFrameMs;
        }

        public Double ramPeakMb() {
            return ramPeakMb;
        }

        public Double ramDriftMbPerMin() {
            return ramDriftMbPerMin;
        }

        public Double renderPassesAvg() {
            return renderPassesAvg;
        }

        public String screenShape() {
            return screenShape;
        }

        public String testedOn() {
            return testedOn;
        }

        public String notes() {
            return notes;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) {
                return true;
            }
            if (!(o instanceof DeviceReport)) {
                return false;
            }
            DeviceReport that = (DeviceReport) o;
            return device.equals(that.device)
                    && Objects.equals(soc, that.soc)
                    && Objects.equals(gpu, that.gpu)
                    && Objects.equals(driver, that.driver)
                    && gameVersion.equals(that.gameVersion)
                    && Objects.equals(kitVersion, that.kitVersion)
                    && Objects.equals(appVersion, that.appVersion)
                    && status == that.status
                    && Objects.equals(fpsAvg, that.fpsAvg)
                    && Objects.equals(fpsP1, that.fpsP1)
                    && Objects.equals(tempCAvg, that.tempCAvg)
                    && Objects.equals(tempCPeak, that.tempCPeak)
                    && Objects.equals(powerWAvg, that.powerWAvg)
                    && Objects.equals(cpuFrameMs, that.cpuFrameMs)
                    && Objects.equals(gpuFrameMs, that.gpuFrameMs)
                    && Objects.equals(ramPeakMb, that.ramPeakMb)
                    && Objects.equals(ramDriftMbPerMin, that.ramDriftMbPerMin)
                    && Objects.equals(renderPassesAvg, that.renderPassesAvg)
                    && Objects.equals(screenShape, that.screenShape)
                    && Objects.equals(testedOn, that.testedOn)
                    && Objects.equals(notes, that.notes);
        }

        @Override
        public int hashCode() {
            return Objects.hash(device, soc, gpu, driver, gameVersion, kitVersion, appVersion,
                    status, fpsAvg, fpsP1, tempCAvg, tempCPeak, powerWAvg, cpuFrameMs, gpuFrameMs,
                    ramPeakMb, ramDriftMbPerMin, renderPassesAvg, screenShape, testedOn, notes);
        }
    }

    public static final class KnownIssue {
        private final String id;
        private final Severity severity;
        private final List<String> drivers;
        private final String summary;
        private final String workaround;

        public KnownIssue(String id, Severity severity, List<String> drivers, String summary, String workaround) {
            this.id = Objects.requireNonNull(id, "id");
            this.severity = Objects.requireNonNull(severity, "severity");
            this.drivers = Collections.unmodifiableList(new ArrayList<>(drivers));
            this.summary = Objects.requireNonNull(summary, "summary");
            this.workaround = workaround;
        }

        public String id() {
            return id;
        }

        public Severity severity() {
            return severity;
        }

        public List<String> drivers() {
            return drivers;
        }

        public String summary() {
            return summary;
        }

        public String workaround() {
            return workaround;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) {
                return true;
            }
            if (!(o instanceof KnownIssue)) {
                return false;
            }
            KnownIssue that = (KnownIssue) o;
            return id.equals(that.id)
                    && severity == that.severity
                    && drivers.equals(that.drivers)
                    && summary.equals(that.summary)
                    && Objects.equals(workaround, that.workaround);
        }

        @Override
        public int hashCode() {
            return Objects.hash(id, severity, drivers, summary, workaround);
        }
    }

    private static final Set<String> VOCAB_SCREEN_FILL =
            new HashSet<>(Arrays.asList("full", "3d-only", "pillarbox-ui", "none"));
    private static final Set<String> VOCAB_FPS60 =
            new HashSet<>(Arrays.asList("native", "stable", "partial", "unsupported"));
    private static final Set<String> VOCAB_AUDIO =
            new HashSet<>(Arrays.asList("clean", "minor-glitches", "broken"));
    private static final Set<String> VOCAB_SAVES =
            new HashSet<>(Arrays.asList("working", "partial", "broken"));
    private static final Set<String> VOCAB_COMPANION =
            new HashSet<>(Arrays.asList("supported", "community", "none"));
    private static final Set<String> VOCAB_ONLINE =
            new HashSet<>(Arrays.asList("supported", "local-only", "none"));

    private final Overall overall;
    private final Features features;
    private final List<DeviceReport> deviceReports;
    private final List<KnownIssue> knownIssues;

    public CompatReport(Overall overall, Features features, List<DeviceReport> deviceReports,
            List<KnownIssue> knownIssues) {
        this.overall = Objects.requireNonNull(overall, "overall");
        this.features = Objects.requireNonNull(features, "features");
        this.deviceReports = Collections.unmodifiableList(new ArrayList<>(deviceReports));
        this.knownIssues = Collections.unmodifiableList(new ArrayList<>(knownIssues));
    }

    @SuppressWarnings("unchecked")
    public static CompatReport parse(byte[] bytes) throws PnkException {
        Map<String, Object> doc = PnkUtf8.parseStrictToml(bytes, "pnk-compat/1", "compat.toml");
        Map<String, Object> ov = PnkUtf8.reqTable(doc, "overall", "compat");
        String statusStr = PnkUtf8.reqStr(ov, "status", "overall");
        Status status = Status.parse(statusStr);
        if (status == null) {
            throw new PnkException("schema:overall.status", "unknown compat status: " + statusStr);
        }
        String confStr = PnkUtf8.reqStr(ov, "confidence", "overall");
        Confidence confidence = Confidence.parse(confStr);
        if (confidence == null) {
            throw new PnkException("schema:overall.confidence", "unknown confidence: " + confStr);
        }
        Overall overall = new Overall(
                status,
                confidence,
                PnkUtf8.optStrList(ov, "tested_versions", "overall"),
                PnkUtf8.optStr(ov, "recommended_version", "overall"),
                PnkUtf8.optStr(ov, "summary", "overall"));

        Map<String, Object> ft = PnkUtf8.optTable(doc, "features", "compat");
        Features features;
        if (ft == null) {
            features = Features.EMPTY;
        } else {
            features = new Features(
                    checkVocab(PnkUtf8.optStr(ft, "native_screen_fill", "features"),
                            VOCAB_SCREEN_FILL, "native_screen_fill"),
                    checkVocab(PnkUtf8.optStr(ft, "fps_60", "features"), VOCAB_FPS60, "fps_60"),
                    checkVocab(PnkUtf8.optStr(ft, "audio", "features"), VOCAB_AUDIO, "audio"),
                    checkVocab(PnkUtf8.optStr(ft, "saves", "features"), VOCAB_SAVES, "saves"),
                    checkVocab(PnkUtf8.optStr(ft, "dual_screen_companion", "features"),
                            VOCAB_COMPANION, "dual_screen_companion"),
                    checkVocab(PnkUtf8.optStr(ft, "online_local", "features"), VOCAB_ONLINE, "online_local"));
        }

        List<DeviceReport> deviceReports = parseDeviceReportsList(doc, "compat.toml");

        List<KnownIssue> knownIssues = new ArrayList<>();
        if (doc.containsKey("known_issues")) {
            Object arr = doc.get("known_issues");
            if (!(arr instanceof List)) {
                throw new PnkException("schema:known_issues", "known_issues must be an array of tables");
            }
            for (Object item : (List<?>) arr) {
                if (!(item instanceof Map)) {
                    throw new PnkException("schema:known_issues", "known_issues entry must be a table");
                }
                Map<String, Object> t = (Map<String, Object>) item;
                String sevStr = PnkUtf8.reqStr(t, "severity", "known_issues");
                Severity sev = Severity.parse(sevStr);
                if (sev == null) {
                    throw new PnkException("schema:known_issues.severity", "unknown severity: " + sevStr);
                }
                knownIssues.add(new KnownIssue(
                        PnkUtf8.reqStr(t, "id", "known_issues"),
                        sev,
                        PnkUtf8.optStrList(t, "drivers", "known_issues"),
                        PnkUtf8.reqStr(t, "summary", "known_issues"),
                        PnkUtf8.optStr(t, "workaround", "known_issues")));
            }
        }

        return new CompatReport(overall, features, deviceReports, knownIssues);
    }

    /** Parses {@code tests.toml} ({@code format = "pnk-tests/1"}). */
    public static List<DeviceReport> parseTestReports(byte[] bytes) throws PnkException {
        Map<String, Object> doc = PnkUtf8.parseStrictToml(bytes, "pnk-tests/1", "tests.toml");
        return Collections.unmodifiableList(parseDeviceReportsList(doc, "tests.toml"));
    }

    @SuppressWarnings("unchecked")
    private static List<DeviceReport> parseDeviceReportsList(Map<String, Object> doc, String context)
            throws PnkException {
        List<DeviceReport> deviceReports = new ArrayList<>();
        if (!doc.containsKey("device_reports")) {
            return deviceReports;
        }
        Object arr = doc.get("device_reports");
        if (!(arr instanceof List)) {
            throw new PnkException("schema:device_reports", context + ": device_reports must be an array of tables");
        }
        for (Object item : (List<?>) arr) {
            if (!(item instanceof Map)) {
                throw new PnkException("schema:device_reports", context + ": device_reports entry must be a table");
            }
            Map<String, Object> t = (Map<String, Object>) item;
            String stStr = PnkUtf8.reqStr(t, "status", "device_reports");
            Status st = Status.parse(stStr);
            if (st == null) {
                st = Status.BROKEN;
            }
            deviceReports.add(new DeviceReport(
                    PnkUtf8.reqStr(t, "device", "device_reports"),
                    PnkUtf8.optStr(t, "soc", "device_reports"),
                    PnkUtf8.optStr(t, "gpu", "device_reports"),
                    PnkUtf8.optStr(t, "driver", "device_reports"),
                    PnkUtf8.reqStr(t, "game_version", "device_reports"),
                    PnkUtf8.optStr(t, "kit_version", "device_reports"),
                    PnkUtf8.optStr(t, "app_version", "device_reports"),
                    st,
                    PnkUtf8.optNonNegFiniteDouble(t, "fps_avg", "device_reports"),
                    PnkUtf8.optNonNegFiniteDouble(t, "fps_p1", "device_reports"),
                    PnkUtf8.optFiniteDouble(t, "temp_c_avg", "device_reports"),
                    PnkUtf8.optFiniteDouble(t, "temp_c_peak", "device_reports"),
                    PnkUtf8.optNonNegFiniteDouble(t, "power_w_avg", "device_reports"),
                    PnkUtf8.optNonNegFiniteDouble(t, "cpu_frame_ms", "device_reports"),
                    PnkUtf8.optNonNegFiniteDouble(t, "gpu_frame_ms", "device_reports"),
                    PnkUtf8.optNonNegFiniteDouble(t, "ram_peak_mb", "device_reports"),
                    PnkUtf8.optFiniteDouble(t, "ram_drift_mb_per_min", "device_reports"),
                    PnkUtf8.optNonNegFiniteDouble(t, "render_passes_avg", "device_reports"),
                    PnkUtf8.optStr(t, "screen_shape", "device_reports"),
                    PnkUtf8.optStr(t, "tested_on", "device_reports"),
                    PnkUtf8.optStr(t, "notes", "device_reports")));
        }
        return deviceReports;
    }

    /** Preserves unknown feature words for forward compatibility with {@code pnk-format} 1.0.0. */
    private static String checkVocab(String val, Set<String> allowed, String field) {
        return val;
    }

    /** Returns unknown feature vocabulary words encountered in {@code [features]}. */
    public List<String> unknownFeatureWords() {
        List<String> out = new ArrayList<>();
        if (features.nativeScreenFill != null && !VOCAB_SCREEN_FILL.contains(features.nativeScreenFill)) {
            out.add("features.native_screen_fill=" + features.nativeScreenFill);
        }
        if (features.fps60 != null && !VOCAB_FPS60.contains(features.fps60)) {
            out.add("features.fps_60=" + features.fps60);
        }
        if (features.audio != null && !VOCAB_AUDIO.contains(features.audio)) {
            out.add("features.audio=" + features.audio);
        }
        if (features.saves != null && !VOCAB_SAVES.contains(features.saves)) {
            out.add("features.saves=" + features.saves);
        }
        if (features.dualScreenCompanion != null && !VOCAB_COMPANION.contains(features.dualScreenCompanion)) {
            out.add("features.dual_screen_companion=" + features.dualScreenCompanion);
        }
        if (features.onlineLocal != null && !VOCAB_ONLINE.contains(features.onlineLocal)) {
            out.add("features.online_local=" + features.onlineLocal);
        }
        return Collections.unmodifiableList(out);
    }

    public Overall overall() {
        return overall;
    }

    public Features features() {
        return features;
    }

    public List<DeviceReport> deviceReports() {
        return deviceReports;
    }

    public List<KnownIssue> knownIssues() {
        return knownIssues;
    }

    @Override
    public boolean equals(Object o) {
        if (this == o) {
            return true;
        }
        if (!(o instanceof CompatReport)) {
            return false;
        }
        CompatReport that = (CompatReport) o;
        return overall.equals(that.overall)
                && features.equals(that.features)
                && deviceReports.equals(that.deviceReports)
                && knownIssues.equals(that.knownIssues);
    }

    @Override
    public int hashCode() {
        return Objects.hash(overall, features, deviceReports, knownIssues);
    }
}
