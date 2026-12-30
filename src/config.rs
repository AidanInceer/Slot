//! Settings, kept as readable JSON.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::hotkey::Hotkey;
use crate::kinds::Kind;
use crate::zones;

pub const MAX_GAP: i32 = 100;
pub const MAX_LAYOUTS: usize = 8;
pub const MAX_PROGRAMS: usize = 16;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    /// Followed by a layout's letter, opens and arranges that layout's programs.
    pub launch_hotkey: String,
    /// Goes to the next layout, arranging only what is already open.
    pub cycle_hotkey: String,
    /// Opens the command terminal, where everything is set up.
    pub terminal_hotkey: String,
    pub move_left_hotkey: String,
    pub move_right_hotkey: String,
    /// Leaves the pill on screen after choosing a layout.
    pub keep_pill_visible: bool,
    /// Device name of the monitor to arrange; `None` means the widest one.
    pub monitor: Option<String>,
    /// Pixels between windows.
    pub gap: i32,
    /// Installs new releases without asking.
    pub auto_update: bool,
    pub layouts: Vec<Layout>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Layout {
    pub name: String,
    /// The letter or digit that chooses this layout after the launch shortcut.
    pub key: char,
    /// Relative section widths, left to right.
    pub columns: Vec<f64>,
    /// Programs in the same section stack up, with the earliest in this list in front.
    #[serde(default)]
    pub programs: Vec<Rule>,
    #[serde(default)]
    pub others: Others,
    /// With `Others::SortByKind`, chosen sections by kind; 0 means minimise. Kinds that are
    /// not here go to their usual section.
    #[serde(default)]
    pub kinds: BTreeMap<Kind, usize>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub name: String,
    /// File name of the program, such as `chrome.exe`. Empty if not known yet.
    #[serde(default)]
    pub exe: String,
    /// What to open: a path, or `shell:AppsFolder\...`. Empty means look the program up.
    #[serde(default)]
    pub target: String,
    /// Section number, counting from 1 on the left.
    pub section: usize,
    #[serde(default)]
    pub when: When,
}

/// What switching to a layout does with a program.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum When {
    #[default]
    Open,
    PlaceIfOpen,
    Minimise,
}

/// What switching to a layout does with programs it does not list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Others {
    #[default]
    LeaveAlone,
    Minimise,
    SortByKind,
}

impl Rule {
    pub fn new(name: &str, exe: &str, section: usize) -> Self {
        Rule { name: name.into(), exe: exe.into(), target: String::new(), section, when: When::Open }
    }

    pub fn matches(&self, exe: &str, target: &str) -> bool {
        (!self.exe.is_empty() && self.exe.eq_ignore_ascii_case(exe))
            || (!self.target.is_empty() && self.target.eq_ignore_ascii_case(target))
    }
}

impl Layout {
    pub fn new(name: &str, key: char, columns: &[f64], others: Others, programs: Vec<Rule>) -> Self {
        Layout { name: name.into(), key, columns: columns.to_vec(), programs, others, kinds: BTreeMap::new() }
    }

    /// Where a kind of program goes when it is not listed by name. `None` means minimise.
    pub fn section_for_kind(&self, kind: Kind) -> Option<usize> {
        match self.kinds.get(&kind) {
            Some(0) => None,
            Some(&section) => Some(section),
            None => kind.usual_section(&self.columns),
        }
    }

    /// Splits the screen evenly into `count` sections, keeping every program in one of them.
    pub fn set_section_count(&mut self, count: usize) {
        let count = count.clamp(1, zones::MAX_COLUMNS);
        let share = (100 / count) as f64;
        self.columns = vec![share; count];
        self.columns[0] = 100.0 - share * (count - 1) as f64;
        for rule in &mut self.programs {
            rule.section = rule.section.min(count);
        }
        for section in self.kinds.values_mut() {
            *section = (*section).min(count);
        }
    }

    /// Moves the divider to the right of section `index`, in steps of 5%, to `percent` of the screen.
    pub fn move_divider(&mut self, index: usize, percent: f64) {
        const STEP: f64 = 5.0;
        const NARROWEST: f64 = 10.0;
        let Some([left, right]) = self.columns.get_mut(index..index + 2).map(|pair| {
            let [a, b] = pair else { unreachable!("the range has two items") };
            [a, b]
        }) else {
            return;
        };
        let both = *left + *right;
        if both < 2.0 * NARROWEST {
            return;
        }
        *left = ((percent / STEP).round() * STEP).clamp(NARROWEST, both - NARROWEST);
        *right = both - *left;
    }
}

impl Default for Config {
    fn default() -> Self {
        let chrome = |section| Rule::new("Chrome", "chrome.exe", section);
        let spotify = |section| Rule::new("Spotify", "Spotify.exe", section);
        let claude = |section| Rule::new("Claude", "claude.exe", section);
        let discord = |section| Rule::new("Discord", "Discord.exe", section);
        Config {
            launch_hotkey: r"Shift+\".into(),
            cycle_hotkey: r"Win+\".into(),
            terminal_hotkey: r"Win+Shift+\".into(),
            move_left_hotkey: "Ctrl+Alt+Shift+Left".into(),
            move_right_hotkey: "Ctrl+Alt+Shift+Right".into(),
            keep_pill_visible: false,
            monitor: None,
            gap: 0,
            auto_update: true,
            layouts: vec![
                Layout::new(
                    "Focus",
                    'Z',
                    &[25.0, 50.0, 25.0],
                    Others::Minimise,
                    vec![chrome(1), spotify(1), claude(2), discord(3)],
                ),
                Layout::new("Dual", 'X', &[50.0, 50.0], Others::Minimise, vec![chrome(1), claude(2)]),
                Layout::new(
                    "Side",
                    'C',
                    &[70.0, 30.0],
                    Others::LeaveAlone,
                    vec![claude(1), discord(2), spotify(2)],
                ),
            ],
        }
    }
}

impl Config {
    pub fn validate(&self) -> Result<(), String> {
        if self.layouts.is_empty() || self.layouts.len() > MAX_LAYOUTS {
            return Err(format!("There must be between 1 and {MAX_LAYOUTS} layouts."));
        }
        if !(0..=MAX_GAP).contains(&self.gap) {
            return Err(format!("The gap must be between 0 and {MAX_GAP} pixels."));
        }
        let mut hotkeys: Vec<Hotkey> = Vec::new();
        for (i, (label, text)) in self.hotkeys().into_iter().enumerate() {
            if text.is_empty() {
                continue;
            }
            let hotkey: Hotkey = text.parse().map_err(|e| format!("{label}: {e}"))?;
            let usable = if i == 0 { hotkey.validate_launch() } else { hotkey.validate() };
            usable.map_err(|e| format!("{label}: {e}"))?;
            if hotkeys.contains(&hotkey) {
                return Err(format!("{label}: {hotkey} is used more than once."));
            }
            hotkeys.push(hotkey);
        }
        for (i, layout) in self.layouts.iter().enumerate() {
            layout.validate()?;
            if self.layouts[..i].iter().any(|other| other.key == layout.key) {
                return Err(format!("{} is the key for more than one layout.", layout.key));
            }
        }
        Ok(())
    }

    /// The launch shortcut comes first.
    pub fn hotkeys(&self) -> [(&'static str, &str); 5] {
        [
            ("Open a layout, then its letter", &self.launch_hotkey),
            ("Next layout, opening nothing", &self.cycle_hotkey),
            ("Command terminal", &self.terminal_hotkey),
            ("Move window left", &self.move_left_hotkey),
            ("Move window right", &self.move_right_hotkey),
        ]
    }

    pub fn layout_for_key(&self, key: char) -> Option<usize> {
        self.layouts.iter().position(|layout| layout.key == key.to_ascii_uppercase())
    }

    /// A key no layout uses yet.
    pub fn free_key(&self) -> char {
        "ZXCVBNMASDFGHJKLQWERTYUIOP".chars().find(|&key| self.layout_for_key(key).is_none()).unwrap_or('0')
    }
}

impl Layout {
    fn validate(&self) -> Result<(), String> {
        let name = &self.name;
        if name.trim().is_empty() {
            return Err("Every layout needs a name.".into());
        }
        if !(self.key.is_ascii_uppercase() || self.key.is_ascii_digit()) {
            return Err(format!("{name}: the key must be a letter or digit."));
        }
        if self.programs.len() > MAX_PROGRAMS {
            return Err(format!("{name}: a layout can have up to {MAX_PROGRAMS} programs."));
        }
        zones::validate_columns(&self.columns).map_err(|e| format!("{name}: {e}"))?;
        if self.kinds.values().any(|&section| section > self.columns.len()) {
            return Err(format!("{name}: a kind of program is in a section that does not exist."));
        }
        match self.programs.iter().find(|rule| !(1..=self.columns.len()).contains(&rule.section)) {
            Some(rule) => {
                Err(format!("{name}: {} is in section {}, which does not exist.", rule.name, rule.section))
            }
            None => Ok(()),
        }
    }
}

pub struct Loaded {
    pub config: Config,
    pub first_run: bool,
    pub problem: Option<String>,
}

/// Reads the settings. A damaged file is set aside, never overwritten.
pub fn load(path: &Path) -> Loaded {
    let fallback = |first_run, problem| Loaded { config: Config::default(), first_run, problem };
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return fallback(true, None),
        Err(e) => return fallback(false, Some(format!("Could not read the settings: {e}"))),
    };
    let parsed = serde_json::from_str::<Config>(&text)
        .map_err(|e| e.to_string())
        .and_then(|config| config.validate().map(|()| config));
    match parsed {
        Ok(config) => Loaded { config, first_run: false, problem: None },
        Err(e) => {
            let aside = path.with_extension("invalid.json");
            let kept = match fs::rename(path, &aside) {
                Ok(()) => format!("The old file was kept as {}.", aside.display()),
                Err(e) => format!("The old file could not be set aside: {e}."),
            };
            fallback(false, Some(format!("The settings were not usable, so defaults are in use. {e} {kept}")))
        }
    }
}

/// Writes to a temporary file first, so a crash cannot leave half a settings file.
pub fn save(path: &Path, config: &Config) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, serde_json::to_vec_pretty(config)?)?;
    fs::rename(&temporary, path)
}

/// `%APPDATA%\Slot`, unless `SLOT_DIR` says otherwise.
pub fn folder() -> PathBuf {
    if let Some(folder) = std::env::var_os("SLOT_DIR") {
        return folder.into();
    }
    let base = std::env::var_os("APPDATA").map_or_else(std::env::temp_dir, PathBuf::from);
    base.join("Slot")
}

/// Brings settings over from when the program was called Layout Switcher.
pub fn adopt_old_settings(path: &Path) {
    let old =
        path.parent().and_then(Path::parent).map(|base| base.join("LayoutSwitcher").join("settings.json"));
    let Some(old) = old.filter(|old| old.exists() && !path.exists()) else { return };
    if let Loaded { config, problem: None, .. } = load(&old) {
        // If this fails, the program starts with defaults and the old file is still there.
        let _ = save(path, &config);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("slot-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        folder.join("settings.json")
    }

    #[test]
    fn defaults_are_valid() {
        Config::default().validate().unwrap();
    }

    #[test]
    fn saves_and_loads() {
        let path = scratch("round-trip");
        assert!(load(&path).first_run);
        let mut config = Config { gap: 8, ..Config::default() };
        config.layouts[0].programs[1].when = When::Minimise;
        save(&path, &config).unwrap();
        save(&path, &config).unwrap();
        let loaded = load(&path);
        assert_eq!(loaded.config, config);
        assert!(!loaded.first_run && loaded.problem.is_none());
    }

    #[test]
    fn damaged_settings_are_kept_aside() {
        for text in ["{ not json", r#"{"layouts": []}"#, r#"{"gap": -4}"#] {
            let path = scratch("damaged");
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            let loaded = load(&path);
            assert_eq!(loaded.config, Config::default());
            assert!(loaded.problem.is_some() && !loaded.first_run);
            assert_eq!(fs::read_to_string(path.with_extension("invalid.json")).unwrap(), text);
        }
    }

    #[test]
    fn rejects_clashes_and_missing_sections() {
        let broken = |change: fn(&mut Config)| {
            let mut config = Config::default();
            change(&mut config);
            config.validate().unwrap_err()
        };
        assert!(broken(|c| c.layouts[1].key = 'Z').contains("more than one layout"));
        assert!(broken(|c| c.layouts[1].key = 'z').contains("letter or digit"));
        assert!(broken(|c| c.layouts[1].programs[0].section = 3).contains("section 3"));
        assert!(broken(|c| c.layouts[0].name = "  ".into()).contains("needs a name"));
        assert!(broken(|c| c.move_left_hotkey = c.cycle_hotkey.clone()).contains("more than once"));
    }

    #[test]
    fn changing_the_section_count_keeps_programs_on_screen() {
        let mut layout = Config::default().layouts.remove(0);
        layout.set_section_count(2);
        assert_eq!(layout.columns, [50.0, 50.0]);
        assert_eq!(layout.programs[3].section, 2);
        layout.set_section_count(3);
        assert_eq!(layout.columns, [34.0, 33.0, 33.0]);
        layout.set_section_count(0);
        assert_eq!(layout.columns, [100.0]);
    }

    #[test]
    fn dividers_snap_and_stop_before_sections_vanish() {
        let mut layout = Config::default().layouts.remove(0);
        layout.move_divider(0, 32.0);
        assert_eq!(layout.columns, [30.0, 45.0, 25.0]);
        layout.move_divider(1, 500.0);
        assert_eq!(layout.columns, [30.0, 60.0, 10.0]);
        layout.move_divider(0, -20.0);
        assert_eq!(layout.columns, [10.0, 80.0, 10.0]);
        layout.move_divider(2, 50.0);
        assert_eq!(layout.columns, [10.0, 80.0, 10.0]);
    }

    #[test]
    fn adopts_old_settings_once() {
        let base = scratch("adopt");
        let base = base.parent().unwrap();
        let (old, new) = (base.join("LayoutSwitcher/settings.json"), base.join("Slot/settings.json"));
        save(&old, &Config { gap: 12, ..Config::default() }).unwrap();
        adopt_old_settings(&new);
        assert_eq!(load(&new).config.gap, 12);
        save(&old, &Config { gap: 4, ..Config::default() }).unwrap();
        adopt_old_settings(&new);
        assert_eq!(load(&new).config.gap, 12);
    }

    #[test]
    fn reads_settings_written_before_kinds_existed() {
        let text = r#"{"layouts":[{"name":"A","key":"Z","columns":[50,50],"others":"minimise"}]}"#;
        let config: Config = serde_json::from_str(text).unwrap();
        config.validate().unwrap();
        assert!(config.auto_update && config.layouts[0].kinds.is_empty());
    }

    #[test]
    fn chosen_kinds_win_over_the_usual_section() {
        let mut layout = Config::default().layouts.remove(0);
        assert_eq!(layout.section_for_kind(Kind::Chat), Some(3));
        layout.kinds.insert(Kind::Chat, 0);
        layout.kinds.insert(Kind::Games, 3);
        assert_eq!(layout.section_for_kind(Kind::Chat), None);
        layout.set_section_count(2);
        assert_eq!(layout.section_for_kind(Kind::Games), Some(2));
    }

    #[test]
    fn rules_match_by_file_name_or_store_id() {
        let mut rule = Rule::new("Chrome", "chrome.exe", 1);
        assert!(rule.matches("CHROME.EXE", ""));
        assert!(!rule.matches("", ""));
        rule.exe.clear();
        rule.target = r"shell:AppsFolder\Spotify!App".into();
        assert!(rule.matches("Spotify.exe", r"shell:AppsFolder\spotify!app"));
        assert!(!rule.matches("", ""));
    }
}
