//! On-screen controller layouts in a kit: the Peanuts app's controller file (`.pnc`, format `peanuts-controls`), read
//! with the app's own limits (`Pnc.java`), and the one `ux/controls.pnc` a kit project keeps for its game.
//!
//! A player exports a `.pnc` in Peanuts (Settings, Controls, Export). [`add_controls`] takes from it the layouts of the
//! kit's game (its own layout and its named layouts, or the file's layout for all games when the game has none) and
//! the skin that game uses. The project keeps them in `ux/controls.pnc`, already in the shape the kit carries:
//! `games.<title ID>` with `layout` the first (default) layout and `presets` the others, each with its name, and the
//! skin under `skins/<folder>/`. Nothing of other games, no settings for all games, no designs, no editor picture.
//! The export checks every `ux/*.pnc` with [`check_kit_file`]; its SHA-256 counts in the `ux` module like any file.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::{io_error, write_atomic, Error, Result};
use crate::project::{is_hex, is_valid_rel_path, load_project, write_deterministic_zip};

pub const FORMAT: &str = "peanuts-controls";
/// The file version the app writes and reads (Pnc.VERSION); a newer one is refused.
pub const VERSION: i64 = 2;
/// What Mistel writes as `revision` (Pnc.REVISION); a file of a higher revision is read.
pub const REVISION: i64 = 3;
/// The layout version inside (ControlsDoc.VERSION).
pub const LAYOUT_VERSION: i64 = 1;
pub const MAX_SKINS: usize = 16;
pub const MAX_ENTRIES: usize = 1024;
pub const MAX_FILE: usize = 64 << 20;
pub const MAX_UNPACKED: usize = 96 << 20;
pub const MAX_TEXT: usize = 4 << 20;
/// SkinZip.MAX_PICTURE: the most one picture entry may be.
pub const MAX_PICTURE: usize = 8 << 20;
/// Presets.MAX: the most named layouts a game keeps besides its own.
pub const MAX_PRESETS: usize = 32;
/// Presets.MAX_NAME.
pub const MAX_NAME: usize = 40;
/// Where a kit project keeps its game's layouts.
pub const KIT_FILE: &str = "ux/controls.pnc";

const ENTRY: &str = "controls.json";
const SKINS: &str = "skins/";

/// A `.pnc` as read: the parts a kit can use. Layouts stay JSON as written, so fields Mistel does not know go along.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pnc {
    pub revision: i64,
    /// The layout for all games.
    pub layout: Option<Value>,
    pub settings: Map<String, Value>,
    /// By title ID in upper case.
    pub games: BTreeMap<String, Game>,
    /// Skin folder to its files (skin.json and pictures).
    pub skins: BTreeMap<String, BTreeMap<String, Vec<u8>>>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Game {
    pub layout: Option<Value>,
    pub presets: Vec<Value>,
    pub settings: Map<String, Value>,
}

/// One layout of the project's game.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutInfo {
    pub name: String,
    /// The first layout: the game's own layout in the kit, the others are its named layouts.
    pub default: bool,
    /// Its screen shapes ("20x9").
    pub screens: Vec<String>,
}

/// The project's controller layouts after a command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlsReport {
    pub project_dir: String,
    pub title_id: String,
    /// `ux/controls.pnc`, or none when the project has no layouts.
    pub file: Option<String>,
    pub layouts: Vec<LayoutInfo>,
    /// The skin folder the layouts carry.
    pub skin: Option<String>,
    /// Names of the layouts this command added.
    pub added: Vec<String>,
}

fn refused(what: impl std::fmt::Display) -> Error {
    Error::coded("controls.refused", format!("this controller file cannot be used: {what}"))
}

fn not_pnc() -> Error {
    Error::coded("controls.not_pnc", "this file is not an on-screen controller layout (.pnc)")
}

fn newer() -> Error {
    Error::coded("controls.newer", "this controller file was made by a newer version of Peanuts")
}

/// Reads a `.pnc`: version 2 (a zip with controls.json and skins/) or version 1 (a layout as JSON text).
pub fn read(bytes: &[u8]) -> Result<Pnc> {
    if bytes.len() > MAX_FILE {
        return Err(refused(format!("it is larger than {} MB", MAX_FILE >> 20)));
    }
    if !bytes.starts_with(b"PK\x03\x04") {
        if bytes.len() > MAX_TEXT {
            return Err(refused(format!("its layout is larger than {} MB", MAX_TEXT >> 20)));
        }
        let layout = json(bytes)?;
        check_layout(&layout)?;
        return Ok(Pnc { revision: 1, layout: Some(layout), ..Pnc::default() });
    }
    let mut entries = entries(bytes)?;
    let root = json(&entries.remove(ENTRY).ok_or_else(not_pnc)?)?;
    let m = root.as_object().filter(|m| m.get("format").and_then(Value::as_str) == Some(FORMAT)).ok_or_else(not_pnc)?;
    match m.get("version").and_then(Value::as_i64) {
        Some(v) if v > VERSION => return Err(newer()),
        Some(v) if v >= 2 => {}
        _ => return Err(refused("its version is not one")),
    }
    let mut p = Pnc { revision: m.get("revision").and_then(Value::as_i64).unwrap_or(2), ..Pnc::default() };
    if let Some(l) = m.get("layout").filter(|l| l.is_object()) {
        check_layout(l)?;
        p.layout = Some(l.clone());
    }
    p.settings = m.get("settings").and_then(Value::as_object).cloned().unwrap_or_default();
    if let Some(games) = m.get("games") {
        let games = games.as_object().ok_or_else(|| refused("its games are not a list of games"))?;
        for (key, g) in games {
            let tid = key.to_ascii_uppercase();
            if !is_hex(&tid, 16, 16, false) {
                return Err(refused(format!("a game's title ID is not one ({key})")));
            }
            let g = g.as_object().ok_or_else(|| refused(format!("game {tid} is not a game")))?;
            let mut game = Game::default();
            if let Some(l) = g.get("layout").filter(|l| l.is_object()) {
                check_layout(l)?;
                game.layout = Some(l.clone());
            }
            if let Some(ps) = g.get("presets") {
                let ps = ps.as_array().ok_or_else(|| refused("a game's layouts are not a list"))?;
                if ps.len() > MAX_PRESETS {
                    return Err(refused(format!("game {tid} has more than {MAX_PRESETS} named layouts")));
                }
                for l in ps {
                    check_layout(l)?;
                    if name(l).is_empty() {
                        return Err(refused(format!("a named layout of game {tid} has no name")));
                    }
                }
                game.presets = ps.clone();
            }
            game.settings = g.get("settings").and_then(Value::as_object).cloned().unwrap_or_default();
            if p.games.insert(tid.clone(), game).is_some() {
                return Err(refused(format!("game {tid} is there twice")));
            }
        }
    }
    for (path, bytes) in entries {
        let Some(rest) = path.strip_prefix(SKINS) else { continue };
        let Some((folder, file)) = rest.split_once('/').filter(|(f, n)| plain(f) && plain(n)) else { continue };
        if !p.skins.contains_key(folder) && p.skins.len() >= MAX_SKINS {
            return Err(refused(format!("it holds more than {MAX_SKINS} skins")));
        }
        p.skins.entry(folder.to_string()).or_default().insert(file.to_string(), bytes);
    }
    Ok(p)
}

/// The zip's files by path, read with the app's limits; a name that leaves the file, or is there twice, is refused.
fn entries(bytes: &[u8]) -> Result<BTreeMap<String, Vec<u8>>> {
    let zip = mncf::zip::Archive::open(bytes).map_err(|e| refused(format!("its zip cannot be read ({})", e.0)))?;
    if zip.entries.len() > MAX_ENTRIES {
        return Err(refused(format!("it holds more than {MAX_ENTRIES} files")));
    }
    let mut out = BTreeMap::new();
    let mut total = 0usize;
    for e in &zip.entries {
        let folder = e.name.ends_with('/');
        if !is_valid_rel_path(&e.name, folder) || e.name.contains(':') {
            return Err(refused(format!("a file in it has a name that leaves the file ({:?})", e.name)));
        }
        if folder {
            continue;
        }
        let limit = if picture(&e.name) { MAX_PICTURE } else { MAX_TEXT };
        if e.size > limit as u64 {
            return Err(refused(format!("{} is larger than {} MB", e.name, limit >> 20)));
        }
        let data = zip.read(e, limit).map_err(|x| refused(format!("{} cannot be read ({})", e.name, x.0)))?;
        total += data.len();
        if total > MAX_UNPACKED {
            return Err(refused(format!("it unpacks to more than {} MB", MAX_UNPACKED >> 20)));
        }
        if out.insert(e.name.clone(), data).is_some() {
            return Err(refused(format!("{} is in it twice", e.name)));
        }
    }
    Ok(out)
}

fn json(bytes: &[u8]) -> Result<Value> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    serde_json::from_slice(bytes).map_err(|_| not_pnc())
}

/// SkinZip.plain: a file name with no folder, not hidden, nothing that leaves a folder.
fn plain(n: &str) -> bool {
    !n.is_empty() && !n.starts_with('.') && !n.contains(['/', '\\', ':']) && !n.contains("..")
}

fn picture(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    [".png", ".webp", ".jpg", ".jpeg"].iter().any(|t| l.ends_with(t))
}

/// A layout (ControlsDoc): its format and version, and screens of a size each with a list of controls.
// shortcut: a control is checked for a known id once per screen only; the app checks kinds, presses and ranges on
// install. Port ControlsDoc.controls when hand-made kit files become common.
fn check_layout(l: &Value) -> Result<()> {
    let m = l
        .as_object()
        .filter(|m| m.get("format").and_then(Value::as_str) == Some(FORMAT))
        .ok_or_else(|| refused("a layout in it is not a layout"))?;
    match m.get("version").and_then(Value::as_i64) {
        Some(v) if v > LAYOUT_VERSION => return Err(newer()),
        Some(v) if v >= 1 => {}
        _ => return Err(refused("a layout in it has no version")),
    }
    let Some(screens) = m.get("screens") else { return Ok(()) };
    let screens = screens.as_object().ok_or_else(|| refused("a layout's screens are not a list of screens"))?;
    for (shape, s) in screens {
        if !is_shape(shape) {
            return Err(refused(format!("a screen has no size ({shape})")));
        }
        let controls = s
            .get("controls")
            .and_then(Value::as_array)
            .ok_or_else(|| refused(format!("screen {shape} has no controls")))?;
        let mut ids = BTreeSet::new();
        for c in controls {
            let id = c
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| refused(format!("screen {shape} has something that is not a control")))?;
            if !known_control(id) {
                return Err(refused(format!("it has a control this version does not know ({id})")));
            }
            if !ids.insert(id) {
                return Err(refused(format!("control {id} is there twice on screen {shape}")));
            }
        }
    }
    Ok(())
}

/// ControlsDoc.kindOf is not null: one of its IDS, or extra1 to extra99.
fn known_control(id: &str) -> bool {
    const IDS: [&str; 17] = [
        "zl", "l", "zr", "r", "minus", "plus", "stick_l", "dpad", "l3", "a", "b", "x", "y", "stick_r", "r3", "home",
        "capture",
    ];
    let extra = id
        .strip_prefix("extra")
        .is_some_and(|n| (1..=2).contains(&n.len()) && !n.starts_with('0') && n.bytes().all(|b| b.is_ascii_digit()));
    IDS.contains(&id) || extra
}

/// ControlsDoc's screen shape: 1 to 4 digits, "x", 1 to 4 digits.
fn is_shape(s: &str) -> bool {
    let digits = |p: &str| (1..=4).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit());
    s.split_once('x').is_some_and(|(w, h)| digits(w) && digits(h))
}

fn name(l: &Value) -> &str {
    l.get("name").and_then(Value::as_str).map(str::trim).unwrap_or("")
}

fn screens(l: &Value) -> Vec<String> {
    l.get("screens").and_then(Value::as_object).map(|s| s.keys().cloned().collect()).unwrap_or_default()
}

/// The layouts a file offers a game, as the app shows them: the game's own and its named ones, else the file's
/// layout for all games. A layout without screens draws nothing and is left out.
pub fn layouts_for(p: &Pnc, title_id: &str) -> Vec<Value> {
    let mut out = offered(p, title_id);
    out.retain(|l| !screens(l).is_empty());
    out
}

fn offered(p: &Pnc, title_id: &str) -> Vec<Value> {
    match p.games.get(&title_id.to_ascii_uppercase()) {
        Some(g) if g.layout.is_some() || !g.presets.is_empty() => g.layout.iter().chain(&g.presets).cloned().collect(),
        _ => p.layout.iter().cloned().collect(),
    }
}

/// The skin a file sets for a game (its own setting, else the one for all games) with its files, when the file has it.
fn skin_for(p: &Pnc, title_id: &str) -> Option<(String, BTreeMap<String, Vec<u8>>)> {
    let own = p.games.get(&title_id.to_ascii_uppercase()).and_then(|g| g.settings.get("skin"));
    let folder = own.or_else(|| p.settings.get("skin")).and_then(Value::as_str)?;
    p.skins.get(folder).map(|files| (folder.to_string(), files.clone()))
}

/// Writes a `.pnc` of version 2: controls.json first, then each skin's files, in a deterministic zip.
pub fn write(p: &Pnc) -> Result<Vec<u8>> {
    let mut root = Map::new();
    root.insert("format".into(), FORMAT.into());
    root.insert("version".into(), VERSION.into());
    root.insert("revision".into(), REVISION.into());
    if let Some(l) = &p.layout {
        root.insert("layout".into(), l.clone());
    }
    if !p.settings.is_empty() {
        root.insert("settings".into(), Value::Object(p.settings.clone()));
    }
    if !p.games.is_empty() {
        let mut games = Map::new();
        for (tid, g) in &p.games {
            let mut o = Map::new();
            if let Some(l) = &g.layout {
                o.insert("layout".into(), l.clone());
            }
            if !g.presets.is_empty() {
                o.insert("presets".into(), Value::Array(g.presets.clone()));
            }
            if !g.settings.is_empty() {
                o.insert("settings".into(), Value::Object(g.settings.clone()));
            }
            games.insert(tid.clone(), Value::Object(o));
        }
        root.insert("games".into(), Value::Object(games));
    }
    let mut text = serde_json::to_vec_pretty(&Value::Object(root)).map_err(|e| Error::Value(e.to_string()))?;
    text.push(b'\n');
    let names: Vec<(String, &[u8])> = p
        .skins
        .iter()
        .flat_map(|(folder, files)| files.iter().map(move |(n, b)| (format!("{SKINS}{folder}/{n}"), b.as_slice())))
        .collect();
    let mut zip: Vec<(&str, &[u8], bool)> = vec![(ENTRY, text.as_slice(), true)];
    zip.extend(names.iter().map(|(n, b)| (n.as_str(), *b, true)));
    write_deterministic_zip(&zip, MAX_FILE)
}

/// What a kit's file holds for its game: the layouts in order (the first is the default) and the skin.
#[derive(Debug, Clone, Default)]
struct Kept {
    layouts: Vec<Value>,
    skin: Option<(String, BTreeMap<String, Vec<u8>>)>,
}

impl Kept {
    fn to_pnc(&self, title_id: &str) -> Pnc {
        let mut game = Game::default();
        let mut layouts = self.layouts.iter().cloned();
        game.layout = layouts.next();
        game.presets = layouts.collect();
        let mut p = Pnc { revision: REVISION, ..Pnc::default() };
        if let Some((folder, files)) = &self.skin {
            game.settings.insert("skin".into(), folder.clone().into());
            p.skins.insert(folder.clone(), files.clone());
        }
        p.games.insert(title_id.to_ascii_uppercase(), game);
        p
    }

    fn find(&self, wanted: &str) -> Result<usize> {
        let wanted = clean(wanted);
        self.layouts.iter().position(|l| clean(name(l)).eq_ignore_ascii_case(&wanted)).ok_or_else(|| {
            Error::coded("controls.unknown", format!("the project has no controller layout named {wanted:?}"))
        })
    }

    fn taken(&self, n: &str, except: Option<usize>) -> bool {
        self.layouts.iter().enumerate().any(|(i, l)| Some(i) != except && name(l).eq_ignore_ascii_case(n))
    }
}

/// Checks a kit's `.pnc` for the kit's game: a file the app reads, layouts for this game only, each with screens and a
/// name of its own, and no skin the file does not use.
pub fn check_kit_file(bytes: &[u8], title_id: &str) -> Result<()> {
    kept(bytes, title_id).map(|_| ())
}

fn kept(bytes: &[u8], title_id: &str) -> Result<Kept> {
    let p = read(bytes)?;
    let tid = title_id.to_ascii_uppercase();
    if let Some(other) = p.games.keys().find(|k| **k != tid) {
        return Err(refused(format!("it has layouts for another game ({other}), the kit is for {tid}")));
    }
    let layouts = offered(&p, &tid);
    if layouts.is_empty() || layouts.iter().any(|l| screens(l).is_empty()) {
        return Err(refused(format!("it has no layout for {tid}, or one without screens")));
    }
    if layouts.len() > 1 + MAX_PRESETS {
        return Err(refused(format!("a kit holds at most {} layouts for its game", 1 + MAX_PRESETS)));
    }
    let mut seen = BTreeSet::new();
    for l in &layouts {
        let n = name(l);
        if n.is_empty() || n.chars().count() > MAX_NAME || !seen.insert(n.to_ascii_lowercase()) {
            return Err(refused(format!("its layouts need names of their own, up to {MAX_NAME} characters ({n:?})")));
        }
    }
    let used: BTreeSet<&str> = p
        .games
        .values()
        .map(|g| &g.settings)
        .chain([&p.settings])
        .filter_map(|s| s.get("skin").and_then(Value::as_str))
        .collect();
    if let Some(extra) = p.skins.keys().find(|f| !used.contains(f.as_str())) {
        return Err(refused(format!("it carries a skin no layout uses ({extra})")));
    }
    let skin = skin_for(&p, &tid);
    Ok(Kept { layouts, skin })
}

/// A name as the app keeps it (Presets.clean): spaces folded, at most MAX_NAME characters.
fn clean(n: &str) -> String {
    let n = n.split_whitespace().collect::<Vec<_>>().join(" ");
    n.chars().take(MAX_NAME).collect::<String>().trim().to_string()
}

fn set_name(l: &mut Value, n: &str) {
    if let Some(m) = l.as_object_mut() {
        m.insert("name".into(), n.into());
    }
}

struct ProjectControls {
    dir: std::path::PathBuf,
    title_id: String,
    kept: Kept,
}

fn open(project_dir: &Path) -> Result<ProjectControls> {
    let title_id = load_project(project_dir)?.title_id.to_ascii_uppercase();
    let kept = read_kept(project_dir, &title_id)?;
    Ok(ProjectControls { dir: project_dir.to_path_buf(), title_id, kept })
}

fn read_kept(project_dir: &Path, title_id: &str) -> Result<Kept> {
    let path = project_dir.join(KIT_FILE);
    if !path.exists() {
        return Ok(Kept::default());
    }
    kept(&read_capped(&path)?, title_id).map_err(|e| Error::Value(format!("{KIT_FILE}: {e}")))
}

/// A whole file, refused before it is read when it is larger than a .pnc may be.
fn read_capped(path: &Path) -> Result<Vec<u8>> {
    let size = std::fs::metadata(path).map_err(|e| io_error(path, &e))?.len();
    if size > MAX_FILE as u64 {
        return Err(refused(format!("it is larger than {} MB", MAX_FILE >> 20)));
    }
    std::fs::read(path).map_err(|e| io_error(path, &e))
}

/// The layouts of a project whose title ID is known, read from `ux/controls.pnc` alone (for a window that has the
/// project open already).
pub fn project_layouts(project_dir: &Path, title_id: &str) -> Result<Vec<LayoutInfo>> {
    let pc = ProjectControls {
        dir: project_dir.to_path_buf(),
        title_id: title_id.to_ascii_uppercase(),
        kept: read_kept(project_dir, title_id)?,
    };
    Ok(pc.report(Vec::new()).layouts)
}

impl ProjectControls {
    fn report(&self, added: Vec<String>) -> ControlsReport {
        ControlsReport {
            project_dir: self.dir.display().to_string(),
            title_id: self.title_id.clone(),
            file: (!self.kept.layouts.is_empty()).then(|| KIT_FILE.to_string()),
            layouts: self
                .kept
                .layouts
                .iter()
                .enumerate()
                .map(|(i, l)| LayoutInfo { name: name(l).to_string(), default: i == 0, screens: screens(l) })
                .collect(),
            skin: self.kept.skin.as_ref().map(|(f, _)| f.clone()),
            added,
        }
    }

    /// Writes ux/controls.pnc, or removes it when no layout is left.
    fn save(&self) -> Result<()> {
        let path = self.dir.join(KIT_FILE);
        if self.kept.layouts.is_empty() {
            return match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(io_error(&path, &e)),
                _ => Ok(()),
            };
        }
        let bytes = write(&self.kept.to_pnc(&self.title_id))?;
        check_kit_file(&bytes, &self.title_id)?;
        let ux = self.dir.join("ux");
        std::fs::create_dir_all(&ux).map_err(|e| io_error(&ux, &e))?;
        write_atomic(&path, &bytes)
    }
}

/// The project's controller layouts.
pub fn list_controls(project_dir: &Path) -> Result<ControlsReport> {
    Ok(open(project_dir)?.report(Vec::new()))
}

/// Adds the layouts a `.pnc` holds for the project's game (`name` names one when the file holds one); a name taken
/// already gets a number. A skin the game uses in the file replaces the project's skin.
pub fn add_controls(project_dir: &Path, file: &Path, rename: Option<&str>) -> Result<ControlsReport> {
    let mut pc = open(project_dir)?;
    let src = read(&read_capped(file)?)?;
    let mut layouts = layouts_for(&src, &pc.title_id);
    if layouts.is_empty() {
        return Err(Error::coded(
            "controls.none_for_game",
            format!("{} has no controller layout for {} nor one for all games", file.display(), pc.title_id),
        ));
    }
    if let Some(n) = rename {
        if layouts.len() != 1 {
            return Err(Error::Value(format!(
                "{} holds {} layouts for this game; add them without a name and rename them afterwards",
                file.display(),
                layouts.len()
            )));
        }
        let n = clean(n);
        if n.is_empty() {
            return Err(Error::Value("a layout needs a name".into()));
        }
        set_name(&mut layouts[0], &n);
    }
    if pc.kept.layouts.len() + layouts.len() > 1 + MAX_PRESETS {
        return Err(Error::Value(format!("a kit holds at most {} layouts for its game", 1 + MAX_PRESETS)));
    }
    let mut added = Vec::new();
    for mut l in layouts {
        let base = match clean(name(&l)) {
            n if n.is_empty() => "Layout".to_string(),
            n => n,
        };
        let mut n = base.clone();
        for k in 2.. {
            if !pc.kept.taken(&n, None) {
                break;
            }
            let tail = format!(" {k}");
            n = format!("{}{tail}", base.chars().take(MAX_NAME - tail.len()).collect::<String>().trim_end());
        }
        set_name(&mut l, &n);
        pc.kept.layouts.push(l);
        added.push(n);
    }
    if let Some(skin) = skin_for(&src, &pc.title_id) {
        pc.kept.skin = Some(skin);
    }
    pc.save()?;
    Ok(pc.report(added))
}

/// Removes a layout by its name; the next one becomes the default when the default goes.
pub fn remove_control(project_dir: &Path, layout: &str) -> Result<ControlsReport> {
    let mut pc = open(project_dir)?;
    let i = pc.kept.find(layout)?;
    pc.kept.layouts.remove(i);
    if pc.kept.layouts.is_empty() {
        pc.kept.skin = None;
    }
    pc.save()?;
    Ok(pc.report(Vec::new()))
}

/// Renames a layout.
pub fn rename_control(project_dir: &Path, layout: &str, to: &str) -> Result<ControlsReport> {
    let mut pc = open(project_dir)?;
    let i = pc.kept.find(layout)?;
    let to = clean(to);
    if to.is_empty() || pc.kept.taken(&to, Some(i)) {
        return Err(Error::Value(format!("{to:?} is empty or the name of another layout")));
    }
    set_name(&mut pc.kept.layouts[i], &to);
    pc.save()?;
    Ok(pc.report(Vec::new()))
}

/// Makes a layout the default: the game's own layout in the kit.
pub fn set_default_control(project_dir: &Path, layout: &str) -> Result<ControlsReport> {
    let mut pc = open(project_dir)?;
    let i = pc.kept.find(layout)?;
    let l = pc.kept.layouts.remove(i);
    pc.kept.layouts.insert(0, l);
    pc.save()?;
    Ok(pc.report(Vec::new()))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use serde_json::json;

    use super::*;
    use crate::project::{init_blank, ProjectInitOptions};

    const KIT: &str = "0100000000ABC000";
    const OTHER: &str = "0100000000DEF000";

    fn temp_dir(tag: &str) -> PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!(
            "mistel-kit-controls-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn layout(name: &str, button: &str) -> Value {
        json!({
            "format": FORMAT, "version": 1, "name": name, "look": {"preset": "classic"},
            "screens": {"20x9": {"controls": [
                {"id": button, "kind": "button", "x": 0.8, "y": 0.6},
                {"id": "stick_l", "kind": "stick", "stick": "left", "mode": "fixed", "x": 0.15, "y": 0.7}
            ]}}
        })
    }

    /// A player's export: the layout for all games, two games with their own layouts, settings, designs and two skins.
    fn player_file(root: Value) -> Vec<u8> {
        let text = serde_json::to_vec(&root).unwrap();
        mncf::zip::write_stored(&[
            (ENTRY, &text),
            ("skins/neon/skin.json", br#"{"format":1,"name":"Neon"}"#),
            ("skins/neon/a.png", b"\x89PNG\r\n\x1a\nneon"),
            ("skins/wood/skin.json", br#"{"format":1,"name":"Wood"}"#),
            ("editor/backdrop.jpg", b"\xFF\xD8\xFFpicture"),
        ])
    }

    fn two_games() -> Value {
        json!({
            "format": FORMAT, "version": 2, "revision": 3,
            "layout": layout("Everywhere", "b"),
            "settings": {"opacity": 0.7, "skin": "wood"},
            "games": {
                KIT.to_lowercase(): {
                    "layout": layout("Racing", "a"),
                    "presets": [layout("Thumbs", "x")],
                    "settings": {"skin": "neon", "scale": 1.2}
                },
                OTHER: {"layout": layout("Other game", "y"), "settings": {"skin": "wood"}}
            },
            "pictures": {"20x9": {"x": 0.5, "y": 0.5}},
            "designs": [{"name": "Mine", "look": {"base": "#112233"}}],
            "a_field_of_a_newer_peanuts": true
        })
    }

    fn project(root: &Path) -> PathBuf {
        let dir = root.join("proj");
        let opts =
            ProjectInitOptions { title_id: Some(KIT.into()), targets: vec!["peanuts".into()], ..Default::default() };
        init_blank(&dir, &opts).unwrap();
        dir
    }

    fn names(r: &ControlsReport) -> Vec<&str> {
        r.layouts.iter().map(|l| l.name.as_str()).collect()
    }

    #[test]
    fn a_player_file_adds_the_kit_games_layouts_and_exports_a_kit_the_app_loads() {
        use pnk_app::pnk_format::TrustPolicy;

        let root = temp_dir("import");
        let proj = project(&root);
        let file = root.join("controls.pnc");
        std::fs::write(&file, player_file(two_games())).unwrap();

        let r = add_controls(&proj, &file, None).unwrap();
        assert_eq!(names(&r), ["Racing", "Thumbs"]);
        assert_eq!(r.added, ["Racing", "Thumbs"]);
        assert!(r.layouts[0].default && !r.layouts[1].default);
        assert_eq!(r.layouts[0].screens, ["20x9"]);
        assert_eq!(r.skin.as_deref(), Some("neon"));

        // Only this game, its two layouts and its skin; nothing for all games, no designs, no editor picture.
        let kept = std::fs::read(proj.join(KIT_FILE)).unwrap();
        let p = read(&kept).unwrap();
        assert_eq!(p.games.keys().collect::<Vec<_>>(), [KIT]);
        let g = &p.games[KIT];
        assert_eq!(name(g.layout.as_ref().unwrap()), "Racing");
        assert_eq!(g.presets.iter().map(name).collect::<Vec<_>>(), ["Thumbs"]);
        assert_eq!(g.settings, json!({"skin": "neon"}).as_object().cloned().unwrap());
        assert!(p.layout.is_none() && p.settings.is_empty());
        assert_eq!(p.skins.keys().collect::<Vec<_>>(), ["neon"]);
        assert_eq!(p.skins["neon"].len(), 2);
        let zip = mncf::zip::Archive::open(&kept).unwrap();
        let entry_names: Vec<&str> = zip.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(entry_names, [ENTRY, "skins/neon/a.png", "skins/neon/skin.json"]);
        let text = String::from_utf8(zip.read(&zip.entries[0], MAX_TEXT).unwrap()).unwrap();
        assert!(!text.contains("designs") && !text.contains("pictures") && !text.contains("newer_peanuts"));

        // Written the same way each time.
        assert_eq!(write(&p).unwrap(), kept);

        // The kit carries the file under ux/ with its digest, and the app's loader installs it.
        let (pnk, modules, report) = crate::kit_export::build_peanuts_kit_bytes(&proj).unwrap();
        assert!(report.ok, "errors: {:?}", report.errors);
        let ux = &modules["ux"];
        assert_eq!((ux.impact.as_str(), ux.file_count), ("play", 1));
        assert_eq!(ux.sha256, pnk::canonical_module_digest(&[(KIT_FILE, kept.as_slice())]));
        let arch = mncf::zip::Archive::open(&pnk).unwrap();
        let e = arch.entries.iter().find(|e| e.name == KIT_FILE).unwrap();
        assert_eq!(arch.read(e, MAX_FILE).unwrap(), kept);
        pnk_app::load(&pnk, &TrustPolicy::default()).unwrap();
        let probe = pnk_app::probe_kit_bytes(&pnk, &TrustPolicy::default(), None).unwrap();
        assert!(probe.modules.contains_key("ux"));
        assert_eq!(probe.title_id, KIT);

        // The same file again: its names get a number.
        let r = add_controls(&proj, &file, None).unwrap();
        assert_eq!(names(&r), ["Racing", "Thumbs", "Racing 2", "Thumbs 2"]);
        let err = add_controls(&proj, &file, Some("One")).unwrap_err();
        assert!(err.to_string().contains("holds 2 layouts"), "{err}");

        let r = rename_control(&proj, "thumbs 2", "  Drift   mode ").unwrap();
        assert_eq!(names(&r), ["Racing", "Thumbs", "Racing 2", "Drift mode"]);
        assert!(rename_control(&proj, "Drift mode", "racing").is_err());
        let r = set_default_control(&proj, "Drift mode").unwrap();
        assert_eq!(names(&r), ["Drift mode", "Racing", "Thumbs", "Racing 2"]);
        assert!(r.layouts[0].default);
        let r = remove_control(&proj, "Drift mode").unwrap();
        assert_eq!(names(&r), ["Racing", "Thumbs", "Racing 2"]);
        assert_eq!(remove_control(&proj, "nope").unwrap_err().code(), Some("controls.unknown"));
        for n in ["Racing", "Thumbs", "Racing 2"] {
            remove_control(&proj, n).unwrap();
        }
        assert!(!proj.join(KIT_FILE).exists());
        assert!(list_controls(&proj).unwrap().layouts.is_empty());

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_game_without_its_own_layout_takes_the_one_for_all_games_and_a_version_1_file_reads() {
        let root = temp_dir("fallback");
        let proj = project(&root);
        let mut doc = two_games();
        doc["games"].as_object_mut().unwrap().remove(&KIT.to_lowercase());
        let file = root.join("all.pnc");
        std::fs::write(&file, player_file(doc)).unwrap();
        let r = add_controls(&proj, &file, Some("Default pad")).unwrap();
        assert_eq!(names(&r), ["Default pad"]);
        assert_eq!(r.skin.as_deref(), Some("wood"), "the skin set for all games");

        let v1 = root.join("v1.pnc");
        std::fs::write(&v1, [b"\xEF\xBB\xBF".as_slice(), &serde_json::to_vec(&layout("Old", "a")).unwrap()].concat())
            .unwrap();
        assert_eq!(read(&std::fs::read(&v1).unwrap()).unwrap().revision, 1);
        assert_eq!(names(&add_controls(&proj, &v1, None).unwrap()), ["Default pad", "Old"]);

        // A file with nothing for this game and no layout for all games adds nothing.
        let mut none = two_games();
        none.as_object_mut().unwrap().remove("layout");
        none["games"].as_object_mut().unwrap().remove(&KIT.to_lowercase());
        std::fs::write(&file, player_file(none)).unwrap();
        assert_eq!(add_controls(&proj, &file, None).unwrap_err().code(), Some("controls.none_for_game"));

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn files_the_app_would_refuse_are_refused() {
        let with = |f: &dyn Fn(&mut Value)| {
            let mut d = two_games();
            f(&mut d);
            read(&player_file(d))
        };
        assert_eq!(with(&|d| d["version"] = json!(3)).unwrap_err().code(), Some("controls.newer"));
        assert!(with(&|d| d["revision"] = json!(9)).is_ok(), "a later revision reads");
        assert_eq!(with(&|d| d["layout"]["version"] = json!(2)).unwrap_err().code(), Some("controls.newer"));
        assert_eq!(with(&|d| d["version"] = json!(1)).unwrap_err().code(), Some("controls.refused"));
        assert_eq!(with(&|d| d["format"] = json!("other")).unwrap_err().code(), Some("controls.not_pnc"));
        let bad_tid = with(&|d| d["games"]["0100XYZ"] = json!({})).unwrap_err();
        assert!(bad_tid.to_string().contains("title ID"), "{bad_tid}");
        let unnamed = with(&|d| d["games"][KIT.to_lowercase()]["presets"][0]["name"] = json!(" ")).unwrap_err();
        assert!(unnamed.to_string().contains("no name"), "{unnamed}");
        let shape = with(&|d| {
            let s = d["layout"]["screens"].as_object_mut().unwrap().remove("20x9").unwrap();
            d["layout"]["screens"]["wide"] = s;
        });
        assert!(shape.unwrap_err().to_string().contains("no size"));
        let unknown = with(&|d| d["layout"]["screens"]["20x9"]["controls"][0]["id"] = json!("turbo"));
        assert!(unknown.unwrap_err().to_string().contains("does not know (turbo)"));
        assert!(with(&|d| d["layout"]["screens"]["20x9"]["controls"][0]["id"] = json!("extra12")).is_ok());

        let ok = serde_json::to_vec(&two_games()).unwrap();
        for bad in ["../evil.png", "skins/../../evil.png", "/abs.png", "C:evil.png", "skins\\neon\\a.png"] {
            let z = mncf::zip::write_stored(&[(ENTRY, &ok), (bad, b"x")]);
            let err = read(&z).unwrap_err();
            assert!(err.to_string().contains("leaves the file"), "{bad}: {err}");
        }
        let big = vec![b' '; MAX_TEXT + 1];
        let err = read(&mncf::zip::write_stored(&[(ENTRY, &ok), ("notes.txt", &big)])).unwrap_err();
        assert!(err.to_string().contains("larger than 4 MB"), "{err}");
        let pic = vec![0u8; MAX_PICTURE + 1];
        assert!(read(&mncf::zip::write_stored(&[(ENTRY, &ok), ("skins/neon/b.png", &pic)])).is_err());
        let many: Vec<(String, Vec<u8>)> =
            (0..=MAX_SKINS).map(|k| (format!("skins/s{k}/skin.json"), b"{}".to_vec())).collect();
        let mut entries: Vec<(&str, &[u8])> = vec![(ENTRY, &ok)];
        entries.extend(many.iter().map(|(n, b)| (n.as_str(), b.as_slice())));
        assert!(read(&mncf::zip::write_stored(&entries)).unwrap_err().to_string().contains("skins"));
        assert_eq!(read(b"not json").unwrap_err().code(), Some("controls.not_pnc"));
    }

    #[test]
    fn the_export_refuses_a_kit_file_for_another_game_or_with_an_unused_skin() {
        let root = temp_dir("export-check");
        let proj = project(&root);
        std::fs::create_dir_all(proj.join("ux")).unwrap();
        let file = proj.join(KIT_FILE);

        let mut other = Pnc::default();
        other.games.insert(OTHER.into(), Game { layout: Some(layout("A", "a")), ..Game::default() });
        std::fs::write(&file, write(&other).unwrap()).unwrap();
        let err = crate::kit_export::build_peanuts_kit_bytes(&proj).unwrap_err();
        assert!(err.to_string().contains("another game"), "{err}");

        let mut unused = Pnc::default();
        unused.games.insert(KIT.into(), Game { layout: Some(layout("A", "a")), ..Game::default() });
        unused.skins.insert("wood".into(), BTreeMap::from([("skin.json".to_string(), b"{}".to_vec())]));
        std::fs::write(&file, write(&unused).unwrap()).unwrap();
        let err = crate::kit_export::build_peanuts_kit_bytes(&proj).unwrap_err();
        assert!(err.to_string().contains("no layout uses"), "{err}");

        let mut twice = Pnc::default();
        let g = Game { layout: Some(layout("A", "a")), presets: vec![layout("a", "b")], ..Game::default() };
        twice.games.insert(KIT.into(), g);
        std::fs::write(&file, write(&twice).unwrap()).unwrap();
        assert!(crate::kit_export::build_peanuts_kit_bytes(&proj).is_err());

        std::fs::remove_dir_all(&root).unwrap();
    }
}
