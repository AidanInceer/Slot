<img src="assets/logo.svg" width="72" alt="">

# Slot

**Every window in its slot.** Open and arrange your Windows programs with one shortcut and a letter. Made for
ultrawide monitors.

<img src="docs/switching.gif" alt="Scattered windows snap into the Focus, Dual and Side layouts as each shortcut is pressed">

## How it works

1. **Pick a layout.** Press <kbd>Shift</kbd> + <kbd>&#92;</kbd>, then its letter. Missing programs open, and open ones
   move into place.
2. **Switch any time.** Press <kbd>Win</kbd> + <kbd>&#92;</kbd> for the next layout, using only what is already open.
3. **Make it yours.** Press <kbd>Win</kbd> + <kbd>Shift</kbd> + <kbd>&#92;</kbd> to choose the sections, which programs
   go where and what happens to everything else.

<img src="docs/command-terminal.png" alt="The settings for the Focus and Dual layouts, side by side">

Slot is one small program that sits quietly in the tray, starts with Windows and keeps itself up to date.

## Get Slot

1. Download `Slot.exe` from the [latest release](https://github.com/AidanInceer/Slot/releases/latest).
2. Put it somewhere permanent and open it. It isn't code-signed, so Windows may warn you: choose **More info**, then
   **Run anyway**.
3. Press <kbd>Win</kbd> + <kbd>Shift</kbd> + <kbd>&#92;</kbd> and swap the example programs for your own.

<details>
<summary><b>Good to know</b></summary>

- <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>Shift</kbd> + <kbd>←</kbd> / <kbd>→</kbd> moves the current window one section
  over.
- <kbd>Shift</kbd> + <kbd>&#92;</kbd> still types its usual character if no layout letter follows. You can change the
  main shortcuts, automatic updates and starting with Windows under **General**.
- All of a program's windows go to the same section. Full-screen games and videos are left alone.
- To arrange programs running as administrator, run Slot as administrator too.
- If you use PowerToys FancyZones, turn off its option to move new windows to their last known zone.
- For scripts or a Stream Deck: `Slot.exe --switch 2`, `--cycle`, `--pill`, `--settings` or `--quit`.
- To uninstall, turn off **Start with Windows**, exit from the tray menu, then delete `Slot.exe` and `%APPDATA%\Slot`.

</details>

<details>
<summary><b>Build it yourself</b></summary>

Needs [Rust](https://rustup.rs) on Windows.

```
cargo test
cargo test --test end_to_end -- --ignored   # moves real windows; exit any running copy first
cargo build --release
```

Every push to `main` that passes the tests on Windows is published as a release.

</details>

[MIT licence](LICENSE)
