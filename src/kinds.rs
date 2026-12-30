//! Sorting programs into kinds, for windows a layout does not name.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Code,
    Browsers,
    Chat,
    Music,
    Files,
    Creative,
    Games,
    Other,
}

impl Kind {
    pub const ALL: [Kind; 8] = [
        Kind::Code,
        Kind::Browsers,
        Kind::Chat,
        Kind::Music,
        Kind::Files,
        Kind::Creative,
        Kind::Games,
        Kind::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Code => "Code",
            Kind::Browsers => "Browsers",
            Kind::Chat => "Chat and mail",
            Kind::Music => "Music and video",
            Kind::Files => "Files and documents",
            Kind::Creative => "Creative",
            Kind::Games => "Games",
            Kind::Other => "Anything else",
        }
    }

    pub fn of(exe: &str) -> Kind {
        let exe = exe.to_ascii_lowercase();
        let name = exe.trim_end_matches(".exe");
        KNOWN.iter().find(|(_, names)| names.contains(&name)).map_or(Kind::Other, |(kind, _)| *kind)
    }

    /// A sensible section, counting from 1, until the person chooses. `None` means minimise.
    pub fn usual_section(self, columns: &[f64]) -> Option<usize> {
        let widest =
            (0..columns.len()).max_by(|&a, &b| columns[a].total_cmp(&columns[b]).then(b.cmp(&a)))? + 1;
        match self {
            Kind::Code | Kind::Creative => Some(widest),
            Kind::Browsers | Kind::Music | Kind::Files => Some(1),
            Kind::Chat => Some(columns.len()),
            Kind::Games | Kind::Other => None,
        }
    }
}

const KNOWN: &[(Kind, &[&str])] = &[
    (
        Kind::Code,
        &[
            "code",
            "code - insiders",
            "cursor",
            "devenv",
            "windowsterminal",
            "wezterm-gui",
            "alacritty",
            "idea64",
            "pycharm64",
            "webstorm64",
            "rider64",
            "clion64",
            "goland64",
            "datagrip64",
            "studio64",
            "zed",
            "sublime_text",
            "notepad++",
            "antigravity",
            "codex",
            "claude",
            "chatgpt",
            "github desktop",
            "githubdesktop",
            "docker desktop",
            "postman",
            "powershell",
            "pwsh",
            "cmd",
            "godot",
        ],
    ),
    (Kind::Browsers, &["chrome", "msedge", "firefox", "brave", "opera", "vivaldi", "arc", "zen", "chromium"]),
    (
        Kind::Chat,
        &[
            "discord",
            "slack",
            "ms-teams",
            "teams",
            "whatsapp",
            "whatsapp.root",
            "telegram",
            "signal",
            "zoom",
            "outlook",
            "olk",
            "thunderbird",
            "messenger",
        ],
    ),
    (
        Kind::Music,
        &["spotify", "vlc", "applemusic", "itunes", "tidal", "foobar2000", "musicbee", "stremio", "mpv"],
    ),
    (
        Kind::Files,
        &[
            "explorer",
            "winword",
            "excel",
            "powerpnt",
            "onenote",
            "acrobat",
            "acrord32",
            "sumatrapdf",
            "notepad",
            "obsidian",
            "notion",
            "linear",
            "7zfm",
        ],
    ),
    (
        Kind::Creative,
        &[
            "photoshop",
            "illustrator",
            "lightroom",
            "lightroomcc",
            "afterfx",
            "adobe premiere pro",
            "figma",
            "blender",
            "davinci",
            "resolve",
            "aseprite",
            "gimp",
            "inkscape",
            "affinity",
            "obs64",
        ],
    ),
    (
        Kind::Games,
        &[
            "steam",
            "steamwebhelper",
            "epicgameslauncher",
            "battle.net",
            "riotclientux",
            "eadesktop",
            "galaxyclient",
        ],
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_programs_whatever_the_case() {
        assert_eq!(Kind::of("Code.exe"), Kind::Code);
        assert_eq!(Kind::of("SPOTIFY.EXE"), Kind::Music);
        assert_eq!(Kind::of("Battle.net.exe"), Kind::Games);
        assert_eq!(Kind::of("something-new.exe"), Kind::Other);
    }

    #[test]
    fn no_program_is_listed_twice() {
        let mut all: Vec<&str> = KNOWN.iter().flat_map(|(_, names)| names.iter().copied()).collect();
        let count = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), count);
        assert!(all.iter().all(|name| *name == name.to_ascii_lowercase()));
    }

    #[test]
    fn usual_sections_exist() {
        for columns in [&[100.0][..], &[70.0, 30.0], &[25.0, 50.0, 25.0]] {
            for kind in Kind::ALL {
                assert!(kind.usual_section(columns).is_none_or(|s| (1..=columns.len()).contains(&s)));
            }
        }
        assert_eq!(Kind::Code.usual_section(&[25.0, 50.0, 25.0]), Some(2));
        assert_eq!(Kind::Code.usual_section(&[50.0, 50.0]), Some(1));
    }
}
