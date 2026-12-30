//! Finds installed programs, through the same list the Start menu uses.

use windows::core::{Interface, PWSTR};
use windows::Win32::Storage::EnhancedStorage::{PKEY_Link_Arguments, PKEY_Link_TargetParsingPath};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, IShellItem2, SHGetKnownFolderItem,
    KF_FLAG_DEFAULT, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
};

use crate::config::Rule;

#[derive(Clone, Debug)]
pub struct Installed {
    pub name: String,
    /// Empty if it cannot be told, as for many Store apps.
    pub exe: String,
    pub target: String,
}

/// Takes a fraction of a second, so call it only when needed.
pub fn installed() -> Vec<Installed> {
    list().unwrap_or_default()
}

fn list() -> windows::core::Result<Vec<Installed>> {
    let mut found = Vec::new();
    // SAFETY: COM is initialised on this thread, and each string is freed by `take`.
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let mut next = [None];
            let mut count = 0;
            let result = items.Next(&mut next, Some(&mut count));
            let [Some(item)] = next else { break };
            if result.is_err() || count == 0 {
                break;
            }
            let (Ok(name), Ok(id)) =
                (item.GetDisplayName(SIGDN_NORMALDISPLAY), item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING))
            else {
                continue;
            };
            let (name, id) = (take(name), take(id));
            let details: Option<IShellItem2> = item.cast().ok();
            let read = |key| details.as_ref().and_then(|d| d.GetString(key).ok()).map(|s| take(s));
            let link = read(&PKEY_Link_TargetParsingPath).unwrap_or_default();
            let arguments = read(&PKEY_Link_Arguments).unwrap_or_default();
            // Documents and websites are listed too.
            if name.is_empty() || id.starts_with("http") {
                continue;
            }
            found.push(Installed {
                exe: program_file(&link, &arguments, &id),
                target: format!(r"shell:AppsFolder\{id}"),
                name,
            });
        }
    }
    found.sort_by_key(|app| app.name.to_lowercase());
    Ok(found)
}

unsafe fn take(text: PWSTR) -> String {
    // SAFETY: the caller passes a string that the shell allocated and handed over.
    unsafe {
        let copy = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0.cast()));
        copy
    }
}

/// Works out which .exe a shortcut ends up running.
fn program_file(link: &str, arguments: &str, id: &str) -> String {
    // Discord, Slack and others start through an updater: `Update.exe --processStart Discord.exe`.
    if let Some((_, rest)) = arguments.split_once("--processStart") {
        let name = rest.trim_start_matches(['=', ' ', '"']).split(['"', ' ']).next().unwrap_or_default();
        if name.to_lowercase().ends_with(".exe") {
            return name.into();
        }
    }
    [link, id]
        .into_iter()
        .map(|path| path.rsplit('\\').next().unwrap_or(path))
        .find(|name| name.to_lowercase().ends_with(".exe"))
        .unwrap_or_default()
        .into()
}

/// The installed program a rule means: by file name first, then by name.
pub fn find<'a>(rule: &Rule, apps: &'a [Installed]) -> Option<&'a Installed> {
    let name = rule.name.to_lowercase();
    // A program can have several entries; the plainest name is the program itself.
    let plainest = |matches: &dyn Fn(&Installed) -> bool| {
        apps.iter().filter(|app| matches(app)).min_by_key(|app| app.name.len())
    };
    plainest(&|app| app.name.to_lowercase() == name)
        .or_else(|| plainest(&|app| !app.exe.is_empty() && app.exe.eq_ignore_ascii_case(&rule.exe)))
        .or_else(|| plainest(&|app| app.name.to_lowercase().split(' ').any(|word| word == name)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sees_through_updaters_and_ids() {
        let updater = r"C:\Users\a\AppData\Local\Discord\Update.exe";
        assert_eq!(
            program_file(updater, "--processStart Discord.exe", "com.squirrel.Discord"),
            "Discord.exe"
        );
        assert_eq!(program_file(updater, "--processStart \"slack.exe\" -a", ""), "slack.exe");
        assert_eq!(program_file(r"C:\Program Files\Google\chrome.exe", "", "Chrome"), "chrome.exe");
        assert_eq!(program_file("", "", r"{6D809377-6AF0}\Notepad++\notepad++.exe"), "notepad++.exe");
        assert_eq!(program_file("", "", "Claude_pzs8sxrjxfjjc!Claude"), "");
    }

    #[test]
    fn finds_programs_by_name_or_file() {
        let app = |name: &str, exe: &str| Installed {
            name: name.into(),
            exe: exe.into(),
            target: format!("target of {name}"),
        };
        let apps = [
            app("Google Chrome", "chrome.exe"),
            app("Google Docs by Chrome", "chrome.exe"),
            app("Claude", ""),
            app("Claude Code URL Handler", "claude.exe"),
        ];
        assert_eq!(find(&Rule::new("Chrome", "chrome.exe", 1), &apps).unwrap().name, "Google Chrome");
        assert_eq!(find(&Rule::new("Claude", "claude.exe", 1), &apps).unwrap().name, "Claude");
        assert!(find(&Rule::new("Spotify", "Spotify.exe", 1), &apps).is_none());
    }
}
