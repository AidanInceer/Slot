<img src="assets/logo.svg" width="72" alt="">

# Slot

Every window in its slot. Open and arrange your programs with a hotkey and one letter. Made for ultrawide monitors.

Press **Shift + \\**, then a layout's letter, and that layout's programs open in their places. Anything already open
is just moved. **Win + \\** goes round your layouts, arranging only what is open.

- **Layouts are yours.** Choose the sections, which programs go in each, and which one sits in front.
- **For each program:** open it, place it only if it is open, or minimise it. Everything else can be minimised,
  sorted by type or left alone.
- **Quiet.** A single small .exe with nothing else to install. It sleeps in the tray until you need it, with no
  background polling.

## Install

Download `Slot.exe` from [Releases](https://github.com/AidanInceer/Slot/releases), put it
somewhere permanent and run it. It starts with Windows from then on, which you can turn off in the command
terminal, under General.
Click the tray icon for the pill, or right-click it for the menu.

It updates itself from Releases: it checks once a day, compares the download with GitHub's checksum, and restarts in
the tray. You can turn that off. The previous version stays beside it as `Slot.old.exe`.

The .exe is not code-signed, so Windows SmartScreen may warn you the first time.

The first layouts are examples, set up for Chrome, Spotify, Claude and Discord. Change them in the command terminal.

## Shortcuts

| Shortcut | Action |
| --- | --- |
| Shift + \\, then Z, X or C | Open and arrange that layout |
| Win + \\ | Next layout, opening nothing |
| Win + Shift + \\ | Command terminal: programs, sections, order and settings |
| Ctrl + Alt + Shift + Left / Right | Move the current window one section over |

The first three can be changed in the command terminal, under General.

Shift + \\ still types its usual character (| on UK and US keyboards). It appears as soon as you press any other key,
or after a short pause. If z, x or c comes straight after it, that opens a layout instead. While a program running
as administrator has the keyboard, Shift + \\ only types.

You can also use a script, Raycast or a Stream Deck:

```
Slot.exe --switch 2
Slot.exe --cycle
Slot.exe --pill
Slot.exe --settings
Slot.exe --quit
```

## Good to know

- Programs running as administrator can only be moved if Slot also runs as administrator.
- If you use PowerToys FancyZones, turn off its option to move new windows to their last known zone.
- Full-screen games and videos are left alone.
- Settings are in `%APPDATA%\Slot\settings.json`. Anything that goes wrong is listed under Issues in
  the command terminal, under General.
- All of a program's windows go to the same section.
- To uninstall, untick "Start with Windows", exit from the tray menu, then delete the .exe and that folder.

## Development

Needs [Rust](https://rustup.rs) on Windows.

```
cargo test
cargo test --test end_to_end -- --ignored   # moves real windows; exit any running copy first
cargo build --release
```

`config`, `zones`, `hotkey`, `scene`, `view` and `raster` are plain Rust and tested on any platform. `view` decides
what the interface looks like, and `canvas` draws it. `win` wraps the Windows calls and `app` runs the background
part. Every push to `main` that passes the tests on Windows is
published as a release.

## License

[MIT](LICENSE)
