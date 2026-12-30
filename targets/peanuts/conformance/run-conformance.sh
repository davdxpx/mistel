#!/bin/sh
# Cross-language Rust <-> Java .pnk conformance test suite (GPL-3.0-only, zero binary fixtures).
# Generates synthetic .pnk archives at runtime in a temporary directory and checks that
# mistel CLI (Rust pnk crate, package mistel-cli) and InspectPnk (Java pnk-java library) agree 100%.
set -eu

REPO_ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
cd "$REPO_ROOT"

if [ -n "${JAVA_HOME:-}" ]; then
    JAVA_BIN="$JAVA_HOME/bin/java"
else
    JAVA_BIN="java"
fi

if command -v python3 >/dev/null 2>&1; then
    PY_BIN="python3"
elif command -v python >/dev/null 2>&1; then
    PY_BIN="python"
else
    echo "run-conformance: python3 or python is required" >&2
    exit 1
fi

case "$(uname -s)" in
    MINGW* | MSYS* | CYGWIN*)
        EXE_EXT='.exe'
        ;;
    *)
        EXE_EXT=''
        ;;
esac

echo "[1/3] Building mistel CLI (package mistel-cli)..."
cargo build --manifest-path "$REPO_ROOT/app/Cargo.toml" --offline -p mistel-cli --quiet

echo "[2/3] Building and testing pnk-java..."
sh "$REPO_ROOT/targets/peanuts/pnk-java/build.sh" >/dev/null

TARGET_ROOT="${CARGO_TARGET_DIR:-$REPO_ROOT/app/target}"
if command -v cygpath >/dev/null 2>&1; then
    TARGET_ROOT="$(cygpath -m "$TARGET_ROOT")"
fi
CLI_BIN="$TARGET_ROOT/debug/mistel${EXE_EXT}"

echo "[3/3] Running Rust <-> Java .pnk conformance checks..."
PYTHONUTF8=1 "$PY_BIN" - "$CLI_BIN" "$JAVA_BIN" <<'PY'
import json
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

repo_root = Path.cwd()
cli_bin_path = Path(sys.argv[1])
cli_bin = str(cli_bin_path if cli_bin_path.is_absolute() else (repo_root / cli_bin_path))
java_bin = sys.argv[2]
java_cp = os.pathsep.join([
    str(repo_root / "targets" / "peanuts" / "pnk-java" / "build" / "classes"),
    str(repo_root / "targets" / "peanuts" / "pnk-java" / "build" / "test-classes"),
])

BUILD_LAYERED = "A1B2C3D4E5F6071899AABBCCDDEEFF00"
BUILD_BASE = "00FFEEDDCCBBAA998877665544332211"
BUILD_STANDALONE = "99887766554433221100FFEEDDCCBBAA"
BUILD_UNLISTED = "DEADBEEFCAFECAFE1122334455667788"


def write_lf(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(text.replace("\r\n", "\n").encode("utf-8"))


def synthetic_nso(hex_build_id: str) -> bytes:
    bid = bytes.fromhex(hex_build_id)
    bid_padded = bid + bytes(32 - len(bid))
    buf = bytearray(0x120)
    buf[0:4] = b"NSO0"
    struct.pack_into("<I", buf, 0x10, 0x100)
    struct.pack_into("<I", buf, 0x18, 0x10)
    struct.pack_into("<I", buf, 0x20, 0x110)
    struct.pack_into("<I", buf, 0x24, 0x1000)
    struct.pack_into("<I", buf, 0x28, 0x10)
    struct.pack_into("<I", buf, 0x30, 0x120)
    struct.pack_into("<I", buf, 0x34, 0x2000)
    buf[0x40:0x60] = bid_padded
    return bytes(buf)


def create_dump(root: Path, name: str, build_id: str) -> Path:
    dump = root / name / "0100000000ABC000"
    (dump / "exefs").mkdir(parents=True, exist_ok=True)
    (dump / "romfs" / "Example" / "Content" / "Paks").mkdir(parents=True, exist_ok=True)
    (dump / "exefs" / "main").write_bytes(synthetic_nso(build_id))
    (dump / "romfs" / "Example" / "Content" / "Paks" / "Example-Switch.pak").write_bytes(b"synthetic")
    return dump


def create_project(
    project: Path,
    version: str,
    seed_body: str,
    base_shader: str,
    runtime_preset: str = "ue4_lean_v1",
    fps_site: str = "0x1040",
) -> None:
    write_lf(
        project / "kit.toml",
        f"""format = "pnk/1"
id = "peanuts/0100000000abc000"
title_id = "0100000000ABC000"
name = "Conformance Quest"
version = "{version}"
released = "2026-12-15"
authors = ["conformance-suite"]
license = "MIT"
summary = "Synthetic kit for Rust and Java pnk/1 conformance."

[abi]
core_api = 2
min_app = "0.3.0"
profile_schema = 8
shader_chain = 2
engine_baseline = 4
engine_holds = [{{ gate = "audio_pacing", reason = "Hold for host tick calibration" }}]
needs = ["nvn2.mesh", "nvn2.dlss", "kit.code_word", "arch.arm32"]

[game]
program_id = "0100000000ABC000"
engine = "ue4"
category = "action"
romfs_marker = "Example/Content/Paks/Example-Switch.pak"

[builds."1.0.2"]
main = "{BUILD_LAYERED}"
status = "verified"
shaders = "base+builds/{BUILD_LAYERED}"
seeds = "seeds/index.toml"

[builds."1.0.1"]
main = "{BUILD_BASE}"
status = "supported"
shaders = "base"

[builds."1.0.0"]
main = "{BUILD_STANDALONE}"
status = "supported"
shaders = "standalone:builds/{BUILD_STANDALONE}"

[capabilities]
runtime_tuning = true
typed_patches = true
raw_code_cuts = false
content_recipes = true
native_screen_fill = true
custom_readers = false
anchors = true
""",
    )
    write_lf(
        project / "compat.toml",
        """format = "pnk-compat/1"

[overall]
status = "playable"
confidence = "device-verified"
tested_versions = ["1.0.2", "1.0.1", "1.0.0"]
recommended_version = "1.0.2"
summary = "Synthetic conformance compatibility report."

[features]
native_screen_fill = "full"
fps_60 = "stable"
audio = "clean"
saves = "working"
dual_screen_companion = "community"
online_local = "local-only"

[[device_reports]]
device = "Conformance Handheld"
game_version = "1.0.2"
status = "playable"
fps_avg = 59.8
temp_c_avg = 44.8
temp_c_peak = 46.2
power_w_avg = 5.35
cpu_frame_ms = 6.1
gpu_frame_ms = 10.2
ram_peak_mb = 1820.0
ram_drift_mb_per_min = 0.05
render_passes_avg = 14.0
""",
    )
    write_lf(project / "profile/game.tsv", "title\t0100000000ABC000\nengine\tue4\n")
    write_lf(project / "compat/compat.tsv", "kind\tkey\tvalue\n")
    write_lf(
        project / "tests.toml",
        """format = "pnk-tests/1"

[[device_reports]]
device = "Conformance Handheld"
soc = "Snapdragon 8 Gen 2"
gpu = "Adreno (TM) 740"
driver = "Turnip 25.0.0"
game_version = "1.0.2"
kit_version = "1.0.0"
status = "playable"
minutes = 12.0
log = "https://example.invalid/conformance/1"
tested_on = "2026-12-20"
""",
    )
    write_lf(
        project / "profile/runtime.toml",
        f"""format = "pnk-runtime/1"

[engine]
family = "unity_modern"
preset = "{runtime_preset}"

[memory]
mem_reserve = 6442450944
mem_alias = 8589934592
sys_resource = 5368709120
mem_mode = "standard"

[display_defaults]
ram_saver = true

[metadata]
arch = 32

[driver_overrides.turnip]
pso_prewarm = true
""",
    )
    write_lf(
        project / "profile/patches.toml",
        f"""format = "patch-ops/1"

[[op]]
id = "fps-interval"
op = "fps_interval"
site = {fps_site}
expect = "1F 20 03 D5"
mode = "from_target_fps"

[[op]]
id = "aspect-ratio"
op = "aspect_float"
site = 0x2080
expect = "00 10 2E 1E"
formula = "ratio"

[[op]]
id = "drs-floor"
op = "drs_bound"
site = 0x30C0
expect = "01 10 2E 1E"
min_scale = 0.75
max_scale = 1.0

[[op]]
id = "frame-step-hook"
op = "frame_step"
site = 0x4000
expect = "1F 20 03 D5"
mode = "vsync_hold"
target_fps = 60
hold_vsyncs = true

[[op]]
id = "startup-code-word"
op = "code_word"
site = 0x4100
expect = "00 00 80 D2"
replace = "20 00 80 D2"

[[op]]
id = "obs-scale"
op = "obs_action"
site = 0x4200
expect = "E0 03 1F AA"
action = "tls_float_scale"
reg = "x19"
offset = 0x20
scale = 1.25
load_adaptive = {{ metric = "gpu_ms", low = 10.0, high = 16.0, min_scale = 0.75 }}
""",
    )
    write_lf(
        project / "profile/anchors.toml",
        f"""format = "pnk-anchors/1"

[[anchor]]
name = "game.display.set_res"
kind = "code_hook"
module = "main"
build = "{BUILD_LAYERED}"
site = "0x1B4D0"
expect = "E0 03 1F AA"
summary = "Synthetic display resolution hook."
""",
    )
    write_lf(project / "shaders/base/shader_map.tsv", base_shader)
    (project / "shaders/base/shader_edits.bin").write_bytes(b"\x01\x02\x03\x04")
    (project / "shaders/base/shader_edits_optional.bin").write_bytes(b"\x05\x06\x07\x08")
    write_lf(project / "shaders/base/shader_first.tsv", "hash\n0123456789abcdef\n")
    write_lf(
        project / f"shaders/builds/{BUILD_LAYERED}/shader_map.tsv",
        "hash\tname\nfedcba9876543210\tdelta_ps\n",
    )
    write_lf(
        project / f"shaders/builds/{BUILD_STANDALONE}/shader_map.tsv",
        "hash\tname\n1122334455667788\tstandalone_vs\n",
    )
    write_lf(project / "seeds/index.toml", 'format = "pnk-seeds/1"\n')
    write_lf(project / "seeds/turnip-a7xx.seed", seed_body)
    write_lf(
        project / "display/screen.toml",
        """format = "pnk-display/1"

[support]
min_aspect = 1.0
max_aspect = 2.4
modes = ["native_fill", "16:9", "20:9", "4:3"]
grade = "full"
respect_safe_insets = true

[resolution]
strategy = "hor_plus_vert_plus"
base_handheld = [1280, 720]
base_docked = [1920, 1080]
align = 8
anchor = "game.display.set_res"

[camera]
wider_fov_mode = "maintain_y_fov"
taller_fov_mode = "maintain_x_fov"
unconstrain_aspect = true
movies = "aspect_fit"

[ui]
mode = "reanchor"
engine_rules = "display/ui_ue.toml"
safe_area_margin_pct = 1.5
""",
    )
    write_lf(
        project / "content/online.toml",
        """format = "mistel-content-patch/1"

[[patch]]
id = "online-label"
kind = "msbt"
target = "romfs:UI/Common.msbt"
expect_format = "msbt"

[[patch]]
id = "density-scale"
kind = "byml"
target = "romfs:Pack/Terrain.pack.zs!Param/*.byml"
expect_format = "byml"

[[patch.scale_float]]
key = "Density"
factor = 0.5
min = 0.25
max = 1.0
expect_min = 0.5
inner_filter = "Param/Grass*.byml"
""",
    )


def run_cmd(args: list[str], expect_ok: bool = True) -> subprocess.CompletedProcess:
    proc = subprocess.run(args, capture_output=True, text=True)
    if expect_ok and proc.returncode != 0:
        raise AssertionError(
            f"command failed ({proc.returncode}): {' '.join(args)}\n"
            f"stdout:\n{proc.stdout}\nstderr:\n{proc.stderr}"
        )
    return proc


def run_java_inspect(pnk_path: Path, build_id: str | None = None, diff_path: Path | None = None, expect_ok: bool = True) -> dict:
    cmd = [
        java_bin,
        "-cp",
        java_cp,
        "io.github.davdxpx.mistel.pnk.testing.InspectPnk",
        str(pnk_path),
    ]
    if build_id is not None:
        cmd.extend(["--build", build_id])
    if diff_path is not None:
        cmd.extend(["--diff", str(diff_path)])
    proc = run_cmd(cmd, expect_ok=expect_ok)
    return json.loads(proc.stdout)


def make_tampered_copy(src_pnk: Path, dst_pnk: Path) -> None:
    with zipfile.ZipFile(src_pnk, "r") as zin, zipfile.ZipFile(dst_pnk, "w") as zout:
        for info in zin.infolist():
            raw = zin.read(info.filename)
            if info.filename == "profile/game.tsv":
                raw = raw + b"tampered\t1\n"
            comp = zipfile.ZIP_STORED if info.filename in ("kit.toml", "compat.toml") else zipfile.ZIP_DEFLATED
            zinfo = zipfile.ZipInfo(info.filename)
            zinfo.compress_type = comp
            zout.writestr(zinfo, raw, compress_type=comp)


def assert_eq(label: str, rust_val, java_val) -> None:
    if rust_val != java_val:
        raise AssertionError(f"MISMATCH in {label}:\n  Rust: {rust_val!r}\n  Java: {java_val!r}")


tmp = Path(tempfile.mkdtemp(prefix="pnk-conformance-"))
try:
    proj_v1 = tmp / "proj-v1"
    proj_v2 = tmp / "proj-v2"
    proj_v3 = tmp / "proj-v3"
    proj_v4 = tmp / "proj-v4"
    proj_v5 = tmp / "proj-v5"
    create_project(proj_v1, "1.0.0", "seed-v1\n", "hash\tname\n0123456789abcdef\tbase_vs\n")
    create_project(proj_v2, "1.0.1", "seed-v2-updated\n", "hash\tname\n0123456789abcdef\tbase_vs\n")
    create_project(proj_v3, "1.1.0", "seed-v2-updated\n", "hash\tname\n0123456789abcdef\tbase_vs_v3\n")
    create_project(proj_v4, "1.1.1", "seed-v2-updated\n", "hash\tname\n0123456789abcdef\tbase_vs_v3\n", runtime_preset="ue4_ultra_v2")
    create_project(proj_v5, "1.2.0", "seed-v2-updated\n", "hash\tname\n0123456789abcdef\tbase_vs_v3\n", runtime_preset="ue4_ultra_v2", fps_site="0x1044")

    pnk_v1 = tmp / "v1.pnk"
    pnk_v2 = tmp / "v2.pnk"
    pnk_v3 = tmp / "v3.pnk"
    pnk_v4 = tmp / "v4.pnk"
    pnk_v5 = tmp / "v5.pnk"
    pnk_tampered = tmp / "tampered.pnk"

    for proj, out_pnk in [(proj_v1, pnk_v1), (proj_v2, pnk_v2), (proj_v3, pnk_v3), (proj_v4, pnk_v4), (proj_v5, pnk_v5)]:
        run_cmd([cli_bin, "export", "peanuts", str(proj), "-o", str(out_pnk), "--json"])

    make_tampered_copy(pnk_v1, pnk_tampered)

    # 1. Core identity, trust tier, capabilities, compat, patches, and canonical module SHA-256 digests
    rust_v1 = json.loads(run_cmd([cli_bin, "verify-kit", str(pnk_v1), "--json"]).stdout)
    java_v1 = run_java_inspect(pnk_v1)

    assert_eq("v1.ok", rust_v1["ok"], java_v1["ok"])
    assert_eq("v1.id", rust_v1["identity"]["id"], java_v1["id"])
    assert_eq("v1.titleId", rust_v1["identity"]["titleId"], java_v1["titleId"])
    assert_eq("v1.version", rust_v1["identity"]["version"], java_v1["version"])
    assert_eq("v1.abi.engineBaseline", rust_v1["abi"]["engineBaseline"], java_v1["abi"]["engineBaseline"])
    assert_eq("v1.abi.engineBaseline.expected", rust_v1["abi"]["engineBaseline"], 4)
    assert_eq("v1.abi.engineHoldsCount", len(rust_v1["abi"]["engineHolds"]), java_v1["abi"]["engineHoldsCount"])
    assert_eq("v1.abi.needs", rust_v1["abi"]["needs"], java_v1["abi"]["needs"])
    assert_eq("v1.abi.needs.expected", rust_v1["abi"]["needs"], ["nvn2.mesh", "nvn2.dlss", "kit.code_word", "arch.arm32"])
    assert_eq("v1.trustTier", rust_v1["trustTier"], java_v1["trustTier"])
    assert_eq("v1.trustTier==local_unsigned", rust_v1["trustTier"], "local_unsigned")
    assert_eq("v1.signatureStatus", rust_v1["signature"]["status"], java_v1["signatureStatus"])
    assert_eq("v1.capabilities", rust_v1["capabilities"], java_v1["capabilities"])
    assert_eq("v1.compat.status", rust_v1["compat"]["status"], java_v1["compat"]["status"])
    assert_eq("v1.compat.confidence", rust_v1["compat"]["confidence"], java_v1["compat"]["confidence"])
    assert_eq("v1.compat.features", rust_v1["compat"]["features"], java_v1["compat"]["features"])
    assert_eq("v1.compat.tempCAvg", rust_v1["compat"]["tempCAvg"], java_v1["compat"]["tempCAvg"])
    assert_eq("v1.compat.powerWAvg", rust_v1["compat"]["powerWAvg"], java_v1["compat"]["powerWAvg"])
    assert_eq("v1.patches.hasRuntimeConfig", rust_v1["patches"]["hasRuntimeConfig"], java_v1["runtime"]["present"])
    assert_eq("v1.patches.runtimeEngineFamily", rust_v1["patches"]["runtimeEngineFamily"], java_v1["runtime"]["engineFamily"])
    assert_eq("v1.patches.runtimeEngineFamily.expected", rust_v1["patches"]["runtimeEngineFamily"], "unity_modern")
    assert_eq("v1.patches.runtimePreset", rust_v1["patches"]["runtimePreset"], java_v1["runtime"]["enginePreset"])
    assert_eq("v1.patches.runtimeArch", rust_v1["patches"]["runtimeArch"], java_v1["runtime"]["arch"])
    assert_eq("v1.patches.runtimeArch.expected", rust_v1["patches"]["runtimeArch"], 32)
    assert_eq("v1.patches.typedOpCount", rust_v1["patches"]["typedOpCount"], java_v1["patches"]["typedOpCount"])
    assert_eq("v1.patches.rawCutCount", rust_v1["patches"]["rawCutCount"], java_v1["patches"]["rawCutCount"])
    assert_eq("v1.patches.anchorCount", rust_v1["patches"]["anchorCount"], java_v1["patches"]["anchorCount"])
    assert_eq("v1.patches.contentRecipeCount", rust_v1["patches"]["contentRecipeCount"], java_v1["patches"]["contentRecipeCount"])
    assert_eq("v1.patches.hasScreenConfig", rust_v1["patches"]["hasScreenConfig"], java_v1["patches"]["hasScreenConfig"])

    rust_modules = {
        m["name"]: {
            "declaredSha256": m["declaredSha256"],
            "computedSha256": m["computedSha256"],
            "impact": m["impact"],
        }
        for m in rust_v1["modules"]
    }
    assert_eq("v1.modules", rust_modules, java_v1["modules"])
    print(f"  PASS: identity, trust_tier={rust_v1['trustTier']}, capabilities, compat, and {len(rust_modules)} canonical module SHA-256 digests match 100%")

    # 2. Multi-version BuildResolver parity (base+builds/<id>, standalone:<dir>, unlisted_fallback)
    build_cases = [
        ("layered", BUILD_LAYERED, "1.0.2", "exact", f"base+builds/{BUILD_LAYERED}"),
        ("standalone", BUILD_STANDALONE, "1.0.0", "exact", f"standalone:builds/{BUILD_STANDALONE}"),
        ("unlisted", BUILD_UNLISTED, None, "unlisted_fallback", "base"),
    ]
    for label, bid, exp_ver, exp_kind, exp_mode in build_cases:
        dump_dir = create_dump(tmp, f"dump-{label}", bid)
        r_rep = json.loads(run_cmd([cli_bin, "verify-kit", str(pnk_v1), "--dump", str(dump_dir), "--json"]).stdout)
        j_rep = run_java_inspect(pnk_v1, build_id=bid)
        r_res = r_rep["buildResolution"]
        j_res = j_rep["buildResolution"]
        assert_eq(f"build.{label}.version", r_res["version"], j_res["version"])
        assert_eq(f"build.{label}.version.expected", r_res["version"], exp_ver)
        assert_eq(f"build.{label}.matchKind", r_res["matchKind"], j_res["matchKind"])
        assert_eq(f"build.{label}.matchKind.expected", r_res["matchKind"], exp_kind)
        assert_eq(f"build.{label}.status", r_res["status"], j_res["status"])
        assert_eq(f"build.{label}.shaderMode", r_res["shaderMode"], j_res["shaderMode"])
        assert_eq(f"build.{label}.shaderMode.expected", r_res["shaderMode"], exp_mode)
        assert_eq(f"build.{label}.shaderFiles", r_res["shaderFiles"], j_res["shaderFiles"])
        assert_eq(f"build.{label}.seedsIndex", r_res["seedsIndex"], j_res["seedsIndex"])
        print(f"  PASS: BuildResolver [{label}] -> mode={r_res['shaderMode']}, match={r_res['matchKind']}, files={len(r_res['shaderFiles'])}")

    # 3. Granular update impact diffs (v1->v2 seeds play, v2->v3 shaders, v3->v4 runtime-only play, v4->v5 patches code)
    diff_cases = [
        ("v1->v2", pnk_v1, pnk_v2, "play", ["seeds"]),
        ("v2->v3", pnk_v2, pnk_v3, "shaders", ["shaders"]),
        ("v3->v4", pnk_v3, pnk_v4, "play", ["profile"]),
        ("v4->v5", pnk_v4, pnk_v5, "code", ["profile"]),
    ]
    for label, old_p, new_p, exp_impact, exp_mods in diff_cases:
        r_diff = json.loads(run_cmd([cli_bin, "diff-kit", str(old_p), str(new_p), "--json"]).stdout)
        j_diff = run_java_inspect(old_p, diff_path=new_p)["diff"]
        assert_eq(f"diff.{label}.impact", r_diff["impact"], j_diff["impact"])
        assert_eq(f"diff.{label}.impact.expected", r_diff["impact"], exp_impact)
        assert_eq(f"diff.{label}.metadataChanged", r_diff["metadataChanged"], j_diff["metadataChanged"])
        assert_eq(f"diff.{label}.addedModules", r_diff["addedModules"], j_diff["addedModules"])
        assert_eq(f"diff.{label}.removedModules", r_diff["removedModules"], j_diff["removedModules"])
        assert_eq(f"diff.{label}.modifiedModules", r_diff["modifiedModules"], j_diff["modifiedModules"])
        assert_eq(f"diff.{label}.modifiedModules.expected", r_diff["modifiedModules"], exp_mods)
        print(f"  PASS: UpdateDiff [{label}] -> impact={r_diff['impact']}, modified={r_diff['modifiedModules']}")

    # 4. Tampered archive rejection in both Rust and Java
    r_bad_proc = run_cmd([cli_bin, "verify-kit", str(pnk_tampered), "--json"], expect_ok=False)
    if r_bad_proc.returncode == 0:
        raise AssertionError("Rust mistel CLI unexpectedly accepted tampered .pnk")
    r_bad = json.loads(r_bad_proc.stdout)
    assert_eq("tampered.rust.ok", r_bad["ok"], False)
    if not any("digest" in err.lower() or "sha-256" in err.lower() for err in r_bad["errors"]):
        raise AssertionError(f"Rust tampered errors missing digest diagnostic: {r_bad['errors']}")

    j_bad_proc = run_cmd(
        [java_bin, "-cp", java_cp, "io.github.davdxpx.mistel.pnk.testing.InspectPnk", str(pnk_tampered)],
        expect_ok=False,
    )
    if j_bad_proc.returncode == 0:
        raise AssertionError("Java InspectPnk unexpectedly accepted tampered .pnk")
    j_bad = json.loads(j_bad_proc.stdout)
    assert_eq("tampered.java.ok", j_bad["ok"], False)
    assert_eq("tampered.java.errorCode", j_bad["errorCode"], "digest")
    print("  PASS: tampered archive rejected by both Rust (ok=false) and Java (errorCode=digest)")

    # 5. Invalid metadata.arch (128) rejected by both Rust and Java
    proj_bad_arch = tmp / "proj-bad-arch"
    create_project(proj_bad_arch, "1.0.0", "seed-v1\n", "hash\tname\n0123456789abcdef\tbase_vs\n")
    rt_bad_path = proj_bad_arch / "profile/runtime.toml"
    rt_bad_text = rt_bad_path.read_text(encoding="utf-8").replace("arch = 32", "arch = 128")
    write_lf(rt_bad_path, rt_bad_text)
    pnk_bad_arch = tmp / "bad-arch.pnk"
    import zipfile as _zf, hashlib as _hl
    with _zf.ZipFile(pnk_v1, "r") as zin:
        entries = [(n, zin.read(n)) for n in zin.namelist()]
    new_entries = []
    profile_parts = []
    for n, d in entries:
        if n == "profile/runtime.toml":
            d = rt_bad_text.encode("utf-8")
        if n.startswith("profile/"):
            profile_parts.append((n, d))
        new_entries.append((n, d))
    h = _hl.sha256()
    for n, d in sorted(profile_parts, key=lambda x: x[0].encode("utf-8")):
        h.update((_hl.sha256(d).hexdigest() + "  " + n + "\n").encode("utf-8"))
    new_profile_sha = h.hexdigest()
    old_profile_sha = next(m["declaredSha256"] for m in rust_v1["modules"] if m["name"] == "profile")
    final_entries = []
    for n, d in new_entries:
        if n == "kit.toml":
            d = d.decode("utf-8").replace(old_profile_sha, new_profile_sha).encode("utf-8")
        final_entries.append((n, d))
    final_entries.sort(key=lambda x: (0 if x[0] == "kit.toml" else 1, x[0]))
    with _zf.ZipFile(pnk_bad_arch, "w", compression=_zf.ZIP_STORED) as zout:
        for n, d in final_entries:
            zout.writestr(n, d)
    r_arch_proc = run_cmd([cli_bin, "verify-kit", str(pnk_bad_arch), "--json"], expect_ok=False)
    if r_arch_proc.returncode == 0:
        raise AssertionError("Rust mistel CLI unexpectedly accepted arch=128")
    j_arch_proc = run_cmd(
        [java_bin, "-cp", java_cp, "io.github.davdxpx.mistel.pnk.testing.InspectPnk", str(pnk_bad_arch)],
        expect_ok=False,
    )
    if j_arch_proc.returncode == 0:
        raise AssertionError("Java InspectPnk unexpectedly accepted arch=128")
    j_arch = json.loads(j_arch_proc.stdout)
    assert_eq("bad_arch.java.errorCode", j_arch["errorCode"], "needs_newer_app")
    print("  PASS: invalid metadata.arch=128 rejected by both Rust and Java (needs_newer_app)")

    print("pnk conformance: ALL CHECKS PASSED (Rust pnk == Java pnk-java)")
finally:
    shutil.rmtree(tmp, ignore_errors=True)
PY
