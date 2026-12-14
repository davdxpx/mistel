# Native Desktop App: Player and Studio Modes

The Mistel desktop workbench (`mistel-native` in [`app/native/`](../../app/native/)) is a native GPU-accelerated Rust application built on GPUI (`gpui` 0.3) and backed by [`app/runtime/`](../../app/runtime/) (`mistel-runtime`) and [`app/core/`](../../app/core/) (`mistel-core`).

## 40/60 Global Setup Assistant

On first launch (or when re-opened from the `Ctrl+K` command palette via **Run setup assistant again**), Mistel presents a 40/60 split setup flow that smoothly morphs into the main shell upon completion:

- **Left rail (40%)**: Continuous mistletoe-leaf panel listing the setup steps (`Mode & Look`, `Workspace`, `Engines & Tools` in Studio Mode, and `Device & Ready`) with clickable navigation and completion checks.
- **Right surface (60%)**: Editorial decision surface for choosing Player or Studio Mode, theme, workspace folders (keeping private dumps/keys separate from projects), connecting a target engine and managed toolchain (Studio Mode), and checking device/ADB readiness.

## Player Mode vs. Studio Mode

You can switch between **Player Mode** and **Studio Mode** at any time from Settings or via the command palette (`Switch Player / Studio mode`).

### Player Mode

Focused on organizing and running verified cheats, packs, and kits without authoring clutter:

- **Library**: Scans configured cheat and dump folders incrementally (re-reading only changed files), groups cheats by game and version, displays per-build fit (`Fits`, `Needs port`, `Stays off`, `Not there`), signature state, and copies matching cheats to destination folders or devices.
- **Packs & Kits**: Inspects `.mncp` packs and embedded `.mncf` files, checks manifest and entry hashes, verifies trust status, and copies pack contents to target locations.
- **Devices**: Discovers Android devices over USB and Wi-Fi ADB (`adb connect`, `adb pair`, mDNS), checks installed Peanuts Native test/dev builds (`dev.nxnative.android.test.peanuts`, `dev.nxnative.android.peanutsdev`), pushes `.mncf`/`.mncp` cheats as isolated sources, starts/stops games on a `DM_SAVE` copy, and streams live `nxnative` / `peanuts-ctl` logs.

### Studio Mode

Adds full authoring, recompilation, and verification workspaces alongside **Library** and **Devices**:

- **Projects**: Project Hub and 3-pane Recomp & Kit Workbench (documented in [projects-workbench.md](projects-workbench.md)).
- **Cheat Editor**: Multi-tab `.mncf` editor with synchronized Form and Source views, cheat tree navigation, ARM64 instruction disassembly, and live dump verification. Tabs support drag-to-reorder in the global tab strip (`reorder_editor_tab` and `move_editor_tab_to_end`), dirty indicators, and `Ctrl+S` atomic saves.
- **Tools**: Four-tab tool hub covering **Convert** (Atmosphère `.txt`, IPS, IPS32, IPSwitch `.pchtxt` to `.mncf` and back), **Port** (porting cheats across old and new `main` modules), **Release** (versioned `.mncf`/`.mncp` releases with diffing and keychain signing), and **Verify** (`.pnk`, `.mnmf`, `.mncf`, `.mncp` auditing and `.pnk` diffing).

**Settings** is accessible from the bottom of the sidebar in both modes, covering Workspace & Storage, Engines & Toolchain, Devices & Lab, Signing & Trust, Appearance & Motion, Updates, and About & Credits.

## Themes, density, and motion

### Dual themes

Mistel ships two primary themes (plus **System** appearance following, **High Contrast**, and **Comfortable** / **Compact** row density), defined in [`app/native/src/theme.rs`](../../app/native/src/theme.rs) and [`app/runtime/src/settings.rs`](../../app/runtime/src/settings.rs):

- **Mistel Paper Light**: Pure paper surface (`#FFFFFF`), warm wash (`#F5F6F0`), selection tint (`#EEF2D6`), crisp ink (`#171A12`), and signature mistletoe leaf (`#C2D046`).
- **Warm Olive-Charcoal + Muted Leaf Dark**: Deep olive-charcoal paper (`#141710`), wash (`#1B1F16`), warm off-white ink (`#EDEFE6`), dark leaf rail (`#232A16`), and muted leaf accent (`#B5C43E`), with selectable `MutedLeaf` (default) and `DeepOlive` dark leaf styles.

### Centralized Motion system

All UI transitions route through [`app/native/src/motion.rs`](../../app/native/src/motion.rs), honoring `MotionMode::Full`, `MotionMode::Reduced`, and `MotionMode::Off`:

- **Physical springs**: `slide_spring` and `spring_snappy` drive sidebar width collapse/expand, active navigation markers, segmented controls, and toggle switch thumbs.
- **Timed transitions**: Setup-to-shell morph (`340 ms`), screen and tab reveals (`120 ms`), horizontal inspector slide-ins (`200 ms`), modal/popover/drawer enter-exit fades, and continuous SVG rotation for active scans and background jobs.

## Shell navigation and Live Console Drawer

- **Collapsible icon rail (`Ctrl+B`)**: Smoothly animates between the full `216 px` sidebar and a compact `56 px` icon rail. Hovering the brand row reveals the collapse or expand control.
- **Resizable panes**: Vertical and horizontal drag handles resize the Projects file explorer, right-side inspector panels, and the bottom drawer.
- **Command palette (`Ctrl+K`)**: Fuzzy-searchable palette for jumping to any screen, rescanning library folders, toggling Player/Studio mode, toggling Light/Dark theme, checking updates, or re-running the setup assistant.
- **Live Console Drawer (`Ctrl+J`)**: Global resizable diagnostic drawer with four tabs (**Output**, **Live Changes**, **Device**, **Problems**), severity filters (**All**, **Warn**, **Error**), live text search, **Copy**, **Export Log** (writes normalized LF `.log`/`.txt` files), and **Clear**. Long-running engine and recomp tasks stream stdout/stderr lines live via `StreamingRecompRunner` with cooperative **Cancel** and one-click **Re-run** for the last console action.
