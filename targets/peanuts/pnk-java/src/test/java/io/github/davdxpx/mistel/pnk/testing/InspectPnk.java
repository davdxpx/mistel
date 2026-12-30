package io.github.davdxpx.mistel.pnk.testing;

import io.github.davdxpx.mistel.pnk.BuildResolver;
import io.github.davdxpx.mistel.pnk.Capabilities;
import io.github.davdxpx.mistel.pnk.CompatReport;
import io.github.davdxpx.mistel.pnk.KitManifest;
import io.github.davdxpx.mistel.pnk.ModuleDigest;
import io.github.davdxpx.mistel.pnk.PnkException;
import io.github.davdxpx.mistel.pnk.PnkKit;
import io.github.davdxpx.mistel.pnk.TrustPolicy;
import io.github.davdxpx.mistel.pnk.UpdateDiff;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Paths;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.TreeMap;

/**
 * Test-only CLI inspection helper for cross-language .pnk conformance checks.
 * Compiled into {@code build/test-classes} and not packaged into the Android library.
 */
public final class InspectPnk {

    private InspectPnk() {
    }

    public static void main(String[] args) {
        String pnkPath = null;
        String buildId = null;
        String diffPath = null;

        for (int i = 0; i < args.length; i++) {
            String arg = args[i];
            if ("--build".equals(arg) && i + 1 < args.length) {
                buildId = args[++i];
            } else if ("--diff".equals(arg) && i + 1 < args.length) {
                diffPath = args[++i];
            } else if (!arg.startsWith("-") && pnkPath == null) {
                pnkPath = arg;
            } else {
                System.err.println("Usage: InspectPnk <file.pnk> [--build <id>] [--diff <other.pnk>]");
                System.exit(2);
            }
        }
        if (pnkPath == null) {
            System.err.println("Usage: InspectPnk <file.pnk> [--build <id>] [--diff <other.pnk>]");
            System.exit(2);
        }

        byte[] data;
        try {
            data = Files.readAllBytes(Paths.get(pnkPath));
        } catch (IOException e) {
            System.out.println("{\"ok\":false,\"errorCode\":\"io\",\"error\":" + jsonStr(e.getMessage()) + "}");
            System.exit(1);
            return;
        }

        PnkKit kit;
        try {
            kit = PnkKit.load(data, TrustPolicy.empty());
        } catch (PnkException e) {
            System.out.println("{\"ok\":false,\"errorCode\":" + jsonStr(e.code())
                    + ",\"error\":" + jsonStr(e.detail()) + "}");
            System.exit(1);
            return;
        }

        PnkKit diffKit = null;
        if (diffPath != null) {
            try {
                byte[] otherBytes = Files.readAllBytes(Paths.get(diffPath));
                diffKit = PnkKit.load(otherBytes, TrustPolicy.empty());
            } catch (IOException e) {
                System.out.println("{\"ok\":false,\"errorCode\":\"io\",\"error\":" + jsonStr(e.getMessage()) + "}");
                System.exit(1);
                return;
            } catch (PnkException e) {
                System.out.println("{\"ok\":false,\"errorCode\":" + jsonStr(e.code())
                        + ",\"error\":" + jsonStr(e.detail()) + "}");
                System.exit(1);
                return;
            }
        }

        try {
            System.out.println(formatReport(kit, buildId, diffKit));
        } catch (PnkException e) {
            System.out.println("{\"ok\":false,\"errorCode\":" + jsonStr(e.code())
                    + ",\"error\":" + jsonStr(e.detail()) + "}");
            System.exit(1);
        }
    }

    private static String formatReport(PnkKit kit, String buildId, PnkKit diffKit) throws PnkException {
        KitManifest m = kit.manifest();
        Capabilities caps = m.capabilities();
        CompatReport compat = kit.compat();
        Map<String, String> computedDigests = new TreeMap<>(kit.archive().moduleDigests());

        StringBuilder sb = new StringBuilder();
        sb.append("{");
        sb.append("\"ok\":true");
        sb.append(",\"id\":").append(jsonStr(m.id()));
        sb.append(",\"titleId\":").append(jsonStr(m.titleId().toUpperCase(Locale.ROOT)));
        sb.append(",\"version\":").append(jsonStr(m.version()));
        sb.append(",\"trustTier\":").append(jsonStr(kit.verification().tier().wireName()));
        sb.append(",\"signatureStatus\":").append(jsonStr(kit.verification().signatureStatus()));

        sb.append(",\"capabilities\":{");
        sb.append("\"anchors\":").append(caps.anchors());
        sb.append(",\"content_recipes\":").append(caps.contentRecipes());
        sb.append(",\"custom_readers\":").append(caps.customReaders());
        sb.append(",\"native_screen_fill\":").append(caps.nativeScreenFill());
        sb.append(",\"raw_code_cuts\":").append(caps.rawCodeCuts());
        sb.append(",\"runtime_tuning\":").append(caps.runtimeTuning());
        sb.append(",\"typed_patches\":").append(caps.typedPatches());
        sb.append("}");

        sb.append(",\"abi\":{");
        sb.append("\"engineBaseline\":").append(m.abi().engineBaseline());
        sb.append(",\"engineHoldsCount\":").append(m.abi().engineHolds().size());
        sb.append(",\"needs\":").append(jsonStrList(m.abi().needs()));
        sb.append("}");

        sb.append(",\"runtime\":{");
        if (kit.runtime() == null) {
            sb.append("\"present\":false,\"engineFamily\":null,\"enginePreset\":null,\"arch\":null");
        } else {
            sb.append("\"present\":true,\"engineFamily\":").append(jsonStr(kit.runtime().engineFamily()));
            sb.append(",\"enginePreset\":").append(kit.runtime().enginePreset() == null ? "null" : jsonStr(kit.runtime().enginePreset()));
            sb.append(",\"arch\":").append(kit.runtime().arch());
        }
        sb.append("}");

        sb.append(",\"compat\":{");
        if (compat == null) {
            sb.append("\"present\":false,\"status\":null,\"confidence\":null,\"tempCAvg\":null,\"powerWAvg\":null");
        } else {
            sb.append("\"present\":true");
            sb.append(",\"status\":").append(jsonStr(compat.overall().status().wireName()));
            sb.append(",\"confidence\":").append(jsonStr(compat.overall().confidence().wireName()));
            Double tc = compat.deviceReports().isEmpty() ? null : compat.deviceReports().get(0).tempCAvg();
            Double pw = compat.deviceReports().isEmpty() ? null : compat.deviceReports().get(0).powerWAvg();
            sb.append(",\"tempCAvg\":").append(tc);
            sb.append(",\"powerWAvg\":").append(pw);
            CompatReport.Features f = compat.features();
            sb.append(",\"features\":{");
            boolean firstF = true;
            String[][] pairs = {
                {"native_screen_fill", f.nativeScreenFill()},
                {"fps_60", f.fps60()},
                {"audio", f.audio()},
                {"saves", f.saves()},
                {"dual_screen_companion", f.dualScreenCompanion()},
                {"online_local", f.onlineLocal()}
            };
            for (String[] pair : pairs) {
                if (pair[1] != null) {
                    if (!firstF) {
                        sb.append(",");
                    }
                    firstF = false;
                    sb.append(jsonStr(pair[0])).append(":").append(jsonStr(pair[1]));
                }
            }
            sb.append("}");
        }
        sb.append("}");

        int typedOps = kit.patches() == null ? 0 : kit.patches().ops().size();
        int rawCuts = kit.patches() == null ? 0 : kit.patches().rawCuts().size();
        int anchors = kit.anchors() == null ? 0 : kit.anchors().anchors().size();
        sb.append(",\"patches\":{");
        sb.append("\"typedOpCount\":").append(typedOps);
        sb.append(",\"rawCutCount\":").append(rawCuts);
        sb.append(",\"anchorCount\":").append(anchors);
        sb.append(",\"contentRecipeCount\":").append(kit.contentRecipes().size());
        sb.append(",\"hasScreenConfig\":").append(kit.screen() != null);
        sb.append("}");

        sb.append(",\"modules\":{");
        boolean firstMod = true;
        for (Map.Entry<String, ModuleDigest> entry : m.modules().entrySet()) {
            if (!firstMod) {
                sb.append(",");
            }
            firstMod = false;
            String modName = entry.getKey();
            ModuleDigest md = entry.getValue();
            String computed = computedDigests.get(modName);
            sb.append(jsonStr(modName)).append(":{");
            sb.append("\"declaredSha256\":").append(jsonStr(md.sha256()));
            sb.append(",\"computedSha256\":").append(jsonStr(computed));
            sb.append(",\"impact\":").append(jsonStr(md.impact().wireName()));
            sb.append("}");
        }
        sb.append("}");

        if (buildId != null) {
            BuildResolver.ResolvedBuild res = kit.resolveBuild(buildId);
            sb.append(",\"buildResolution\":{");
            sb.append("\"version\":").append(jsonStr(res.version()));
            sb.append(",\"buildId\":").append(jsonStr(res.buildId()));
            sb.append(",\"status\":").append(jsonStr(res.status().wireName()));
            sb.append(",\"matchKind\":").append(jsonStr(matchKindStr(res.matchKind())));
            sb.append(",\"shaderMode\":").append(jsonStr(res.shaderSpec().toString()));
            sb.append(",\"shaderFiles\":").append(jsonStrList(res.shaderPlan().allFiles()));
            sb.append(",\"seedsIndex\":").append(jsonStr(res.seedsIndex()));
            sb.append("}");
        }

        if (diffKit != null) {
            UpdateDiff.Result diff = UpdateDiff.diff(kit.manifest(), diffKit.manifest());
            List<String> added = new ArrayList<>();
            List<String> removed = new ArrayList<>();
            List<String> modified = new ArrayList<>();
            sb.append(",\"diff\":{");
            sb.append("\"impact\":").append(jsonStr(diff.impact().wireName()));
            sb.append(",\"metadataChanged\":").append(diff.metadataChanged());
            sb.append(",\"changes\":[");
            for (int i = 0; i < diff.changes().size(); i++) {
                if (i > 0) {
                    sb.append(",");
                }
                UpdateDiff.ModuleChange ch = diff.changes().get(i);
                String kindStr = changeKindStr(ch.kind());
                if (ch.kind() == UpdateDiff.ChangeKind.ADDED) {
                    added.add(ch.module());
                } else if (ch.kind() == UpdateDiff.ChangeKind.REMOVED) {
                    removed.add(ch.module());
                } else {
                    modified.add(ch.module());
                }
                sb.append("{\"module\":").append(jsonStr(ch.module()));
                sb.append(",\"kind\":").append(jsonStr(kindStr));
                sb.append(",\"impact\":").append(jsonStr(ch.impact().wireName())).append("}");
            }
            sb.append("]");
            sb.append(",\"addedModules\":").append(jsonStrList(added));
            sb.append(",\"removedModules\":").append(jsonStrList(removed));
            sb.append(",\"modifiedModules\":").append(jsonStrList(modified));
            sb.append("}");
        }

        sb.append("}");
        return sb.toString();
    }

    private static String matchKindStr(BuildResolver.MatchKind kind) {
        switch (kind) {
            case EXACT:
                return "exact";
            case PREFIX:
                return "prefix";
            default:
                return "unlisted_fallback";
        }
    }

    private static String changeKindStr(UpdateDiff.ChangeKind kind) {
        switch (kind) {
            case ADDED:
                return "added";
            case REMOVED:
                return "removed";
            default:
                return "modified";
        }
    }

    private static String jsonStrList(List<String> items) {
        StringBuilder sb = new StringBuilder("[");
        for (int i = 0; i < items.size(); i++) {
            if (i > 0) {
                sb.append(",");
            }
            sb.append(jsonStr(items.get(i)));
        }
        sb.append("]");
        return sb.toString();
    }

    private static String jsonStr(String s) {
        if (s == null) {
            return "null";
        }
        StringBuilder sb = new StringBuilder(s.length() + 2);
        sb.append('"');
        for (int i = 0; i < s.length(); i++) {
            char c = s.charAt(i);
            switch (c) {
                case '"':
                    sb.append("\\\"");
                    break;
                case '\\':
                    sb.append("\\\\");
                    break;
                case '\b':
                    sb.append("\\b");
                    break;
                case '\f':
                    sb.append("\\f");
                    break;
                case '\n':
                    sb.append("\\n");
                    break;
                case '\r':
                    sb.append("\\r");
                    break;
                case '\t':
                    sb.append("\\t");
                    break;
                default:
                    if (c < 0x20) {
                        sb.append(String.format(Locale.ROOT, "\\u%04x", (int) c));
                    } else {
                        sb.append(c);
                    }
            }
        }
        sb.append('"');
        return sb.toString();
    }
}
