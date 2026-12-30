package io.github.davdxpx.mistel.pnk;

import java.util.Arrays;
import java.util.Collections;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.Objects;
import java.util.Set;

/**
 * Typed runtime policy configuration parsed from {@code profile/runtime.toml} ({@code format = "pnk-runtime/1"}).
 */
public final class RuntimeConfig {

    private static final Set<String> ENGINE_FAMILIES = Collections.unmodifiableSet(new HashSet<>(Arrays.asList(
            "sead", "nintendo_sead", "unity_2018", "unity_2020", "unity_modern",
            "ue3", "ue4", "ue5", "monolith", "re_engine", "ktgl",
            "game_freak", "platinum", "dotnet_monogame", "guest_vk_spirv", "custom")));

    private static final Set<String> MEM_MODES = Collections.unmodifiableSet(new HashSet<>(Arrays.asList(
            "standard", "large_pool", "sparse_heavy")));

    private static final Set<String> DRIVER_BACKENDS = Collections.unmodifiableSet(new HashSet<>(Arrays.asList(
            "turnip", "qualcomm_stock", "mali_stock", "mali_panvk", "xclipse")));

    public static final class RuntimeMemory {
        public static final RuntimeMemory EMPTY = new RuntimeMemory(null, null, null, null);

        private final Long memReserve;
        private final Long memAlias;
        private final Long sysResource;
        private final Long appPoolBytes;
        private final Long heapSizeBytes;
        private final Long stackSizeKb;
        private final String memMode;

        public RuntimeMemory(Long appPoolBytes, Long heapSizeBytes, Long stackSizeKb, String memMode) {
            this(null, null, null, appPoolBytes, heapSizeBytes, stackSizeKb, memMode);
        }

        public RuntimeMemory(Long memReserve, Long memAlias, Long sysResource,
                Long appPoolBytes, Long heapSizeBytes, Long stackSizeKb, String memMode) {
            this.memReserve = memReserve;
            this.memAlias = memAlias;
            this.sysResource = sysResource;
            this.appPoolBytes = appPoolBytes;
            this.heapSizeBytes = heapSizeBytes;
            this.stackSizeKb = stackSizeKb;
            this.memMode = memMode;
        }

        public Long memReserve() {
            return memReserve;
        }

        public Long memAlias() {
            return memAlias;
        }

        public Long sysResource() {
            return sysResource;
        }

        public Long appPoolBytes() {
            return appPoolBytes;
        }

        public Long heapSizeBytes() {
            return heapSizeBytes;
        }

        public Long stackSizeKb() {
            return stackSizeKb;
        }

        public String memMode() {
            return memMode;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) {
                return true;
            }
            if (!(o instanceof RuntimeMemory)) {
                return false;
            }
            RuntimeMemory that = (RuntimeMemory) o;
            return Objects.equals(memReserve, that.memReserve)
                    && Objects.equals(memAlias, that.memAlias)
                    && Objects.equals(sysResource, that.sysResource)
                    && Objects.equals(appPoolBytes, that.appPoolBytes)
                    && Objects.equals(heapSizeBytes, that.heapSizeBytes)
                    && Objects.equals(stackSizeKb, that.stackSizeKb)
                    && Objects.equals(memMode, that.memMode);
        }

        @Override
        public int hashCode() {
            return Objects.hash(memReserve, memAlias, sysResource, appPoolBytes, heapSizeBytes, stackSizeKb, memMode);
        }
    }

    private final String engineFamily;
    private final String enginePreset;
    private final RuntimeMemory memory;
    private final Map<String, String> policiesGpu;
    private final Map<String, String> policiesNvn;
    private final Map<String, String> policiesHost;
    private final Long spinBudgetUs;
    private final Map<String, String> policiesPower;
    private final Map<String, Map<String, String>> driverOverrides;
    private final Map<String, String> legacyEnv;
    private final int arch;

    public RuntimeConfig(String engineFamily, String enginePreset, RuntimeMemory memory,
            Map<String, String> policiesGpu, Map<String, String> policiesNvn,
            Map<String, String> policiesHost, Long spinBudgetUs, Map<String, String> policiesPower,
            Map<String, Map<String, String>> driverOverrides, Map<String, String> legacyEnv) {
        this(engineFamily, enginePreset, memory, policiesGpu, policiesNvn, policiesHost,
                spinBudgetUs, policiesPower, driverOverrides, legacyEnv, 64);
    }

    public RuntimeConfig(String engineFamily, String enginePreset, RuntimeMemory memory,
            Map<String, String> policiesGpu, Map<String, String> policiesNvn,
            Map<String, String> policiesHost, Long spinBudgetUs, Map<String, String> policiesPower,
            Map<String, Map<String, String>> driverOverrides, Map<String, String> legacyEnv,
            int arch) {
        this.engineFamily = Objects.requireNonNull(engineFamily, "engineFamily");
        this.enginePreset = enginePreset;
        this.memory = memory == null ? RuntimeMemory.EMPTY : memory;
        this.policiesGpu = Collections.unmodifiableMap(new LinkedHashMap<>(policiesGpu));
        this.policiesNvn = Collections.unmodifiableMap(new LinkedHashMap<>(policiesNvn));
        this.policiesHost = Collections.unmodifiableMap(new LinkedHashMap<>(policiesHost));
        this.spinBudgetUs = spinBudgetUs;
        this.policiesPower = Collections.unmodifiableMap(new LinkedHashMap<>(policiesPower));
        Map<String, Map<String, String>> copyDrv = new LinkedHashMap<>();
        for (Map.Entry<String, Map<String, String>> e : driverOverrides.entrySet()) {
            copyDrv.put(e.getKey(), Collections.unmodifiableMap(new LinkedHashMap<>(e.getValue())));
        }
        this.driverOverrides = Collections.unmodifiableMap(copyDrv);
        this.legacyEnv = Collections.unmodifiableMap(new LinkedHashMap<>(legacyEnv));
        this.arch = arch;
    }

    @SuppressWarnings("unchecked")
    public static RuntimeConfig parse(byte[] bytes) throws PnkException {
        Map<String, Object> doc = PnkUtf8.parseStrictToml(bytes, "pnk-runtime/1", "profile/runtime.toml");

        Map<String, Object> eng = PnkUtf8.reqTable(doc, "engine", "runtime");
        String engineFamily = PnkUtf8.reqStr(eng, "family", "engine");
        if (!ENGINE_FAMILIES.contains(engineFamily)) {
            throw new PnkException("schema:engine.family", "unknown engine family: " + engineFamily);
        }
        String enginePreset = PnkUtf8.optStr(eng, "preset", "engine");

        Map<String, Object> memTbl = PnkUtf8.optTable(doc, "memory", "runtime");
        RuntimeMemory memory;
        if (memTbl == null) {
            memory = RuntimeMemory.EMPTY;
        } else {
            String memMode = PnkUtf8.optStr(memTbl, "mem_mode", "memory");
            if (memMode != null && !MEM_MODES.contains(memMode)) {
                throw new PnkException("schema:memory.mem_mode", "unknown mem_mode: " + memMode);
            }
            memory = new RuntimeMemory(
                    PnkUtf8.optNonNegLong(memTbl, "mem_reserve", "memory"),
                    PnkUtf8.optNonNegLong(memTbl, "mem_alias", "memory"),
                    PnkUtf8.optNonNegLong(memTbl, "sys_resource", "memory"),
                    PnkUtf8.optNonNegLong(memTbl, "app_pool_bytes", "memory"),
                    PnkUtf8.optNonNegLong(memTbl, "heap_size_bytes", "memory"),
                    PnkUtf8.optNonNegU32(memTbl, "stack_size_kb", "memory"),
                    memMode);
        }

        Map<String, String> policiesGpu = Collections.emptyMap();
        Map<String, String> policiesNvn = Collections.emptyMap();
        Map<String, String> policiesHost = Collections.emptyMap();
        Long spinBudgetUs = null;
        Map<String, String> policiesPower = Collections.emptyMap();

        Map<String, Object> polTbl = PnkUtf8.optTable(doc, "policies", "runtime");
        if (polTbl != null) {
            Map<String, Object> gpu = PnkUtf8.optTable(polTbl, "gpu", "policies");
            if (gpu != null) {
                policiesGpu = parseScalarMap(gpu, "policies.gpu");
            }
            Map<String, Object> nvn = PnkUtf8.optTable(polTbl, "nvn", "policies");
            if (nvn != null) {
                policiesNvn = parseScalarMap(nvn, "policies.nvn");
            }
            Map<String, Object> host = PnkUtf8.optTable(polTbl, "host", "policies");
            if (host != null) {
                spinBudgetUs = PnkUtf8.optNonNegU32(host, "spin_budget_us", "policies.host");
                policiesHost = parseScalarMap(host, "policies.host");
            }
            Map<String, Object> power = PnkUtf8.optTable(polTbl, "power", "policies");
            if (power != null) {
                policiesPower = parseScalarMap(power, "policies.power");
            }
        }

        Map<String, Map<String, String>> driverOverrides = new LinkedHashMap<>();
        Map<String, Object> drvTbl = PnkUtf8.optTable(doc, "driver_overrides", "runtime");
        if (drvTbl != null) {
            for (Map.Entry<String, Object> e : drvTbl.entrySet()) {
                String backend = e.getKey();
                if (!DRIVER_BACKENDS.contains(backend)) {
                    throw new PnkException("schema:driver_overrides", "unknown GPU driver backend: " + backend);
                }
                if (!(e.getValue() instanceof Map)) {
                    throw new PnkException("schema:driver_overrides",
                            "driver_overrides." + backend + " must be a table");
                }
                driverOverrides.put(backend,
                        parseScalarMap((Map<String, Object>) e.getValue(), "driver_overrides." + backend));
            }
        }

        Map<String, Object> legacyTbl = PnkUtf8.optTable(doc, "legacy_env", "runtime");
        Map<String, String> legacyEnv = legacyTbl == null
                ? Collections.<String, String>emptyMap()
                : parseScalarMap(legacyTbl, "legacy_env");

        int arch = 64;
        Map<String, Object> metaTbl = PnkUtf8.optTable(doc, "metadata", "runtime");
        if (metaTbl != null) {
            Long archVal = PnkUtf8.optNonNegU32(metaTbl, "arch", "metadata");
            if (archVal != null) {
                long v = archVal.longValue();
                if (v != 32L && v != 64L) {
                    throw new PnkException("schema:metadata.arch", "unknown arch: " + v);
                }
                arch = (int) v;
            }
        }

        return new RuntimeConfig(engineFamily, enginePreset, memory, policiesGpu, policiesNvn,
                policiesHost, spinBudgetUs, policiesPower, driverOverrides, legacyEnv, arch);
    }

    private static Map<String, String> parseScalarMap(Map<String, Object> tbl, String scope)
            throws PnkException {
        Map<String, String> out = new LinkedHashMap<>();
        for (Map.Entry<String, Object> e : tbl.entrySet()) {
            String key = e.getKey();
            Object v = e.getValue();
            if (v instanceof String) {
                out.put(key, (String) v);
            } else if (v instanceof Long) {
                out.put(key, Long.toString(((Long) v).longValue()));
            } else if (v instanceof Boolean) {
                out.put(key, Boolean.toString(((Boolean) v).booleanValue()));
            } else if (v instanceof Double && Double.isFinite(((Double) v).doubleValue())) {
                out.put(key, Double.toString(((Double) v).doubleValue()));
            } else {
                throw new PnkException("schema:" + scope + "." + key,
                        scope + "." + key + " must be a scalar value");
            }
        }
        return out;
    }

    public String engineFamily() {
        return engineFamily;
    }

    public String enginePreset() {
        return enginePreset;
    }

    public RuntimeMemory memory() {
        return memory;
    }

    public Map<String, String> policiesGpu() {
        return policiesGpu;
    }

    public Map<String, String> policiesNvn() {
        return policiesNvn;
    }

    public Map<String, String> policiesHost() {
        return policiesHost;
    }

    public Long spinBudgetUs() {
        return spinBudgetUs;
    }

    public Map<String, String> policiesPower() {
        return policiesPower;
    }

    public Map<String, Map<String, String>> driverOverrides() {
        return driverOverrides;
    }

    public Map<String, String> legacyEnv() {
        return legacyEnv;
    }

    public int arch() {
        return arch;
    }

    @Override
    public boolean equals(Object o) {
        if (this == o) {
            return true;
        }
        if (!(o instanceof RuntimeConfig)) {
            return false;
        }
        RuntimeConfig that = (RuntimeConfig) o;
        return engineFamily.equals(that.engineFamily)
                && Objects.equals(enginePreset, that.enginePreset)
                && memory.equals(that.memory)
                && policiesGpu.equals(that.policiesGpu)
                && policiesNvn.equals(that.policiesNvn)
                && policiesHost.equals(that.policiesHost)
                && Objects.equals(spinBudgetUs, that.spinBudgetUs)
                && policiesPower.equals(that.policiesPower)
                && driverOverrides.equals(that.driverOverrides)
                && legacyEnv.equals(that.legacyEnv)
                && arch == that.arch;
    }

    @Override
    public int hashCode() {
        return Objects.hash(engineFamily, enginePreset, memory, policiesGpu, policiesNvn,
                policiesHost, spinBudgetUs, policiesPower, driverOverrides, legacyEnv, arch);
    }
}
