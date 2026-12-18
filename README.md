<p align="center">
  <img src="assets/generated/icon-256.png" width="112" alt="SteamPlay Screen Changer icon">
</p>

<h1 align="center">SteamPlay Screen Changer</h1>

<p align="center">
  Automatic resolution switching for <b>Steam Remote Play</b>: your Windows PC switches to the resolution of your <b>Steam Deck</b>, laptop or TV while the stream runs, and goes back to normal when it ends. No black bars, no switching by hand.
</p>

<p align="center">
  <img alt="Status: beta" src="https://img.shields.io/badge/status-beta-8249ff">
  <a href="https://github.com/Sok00/SteamPlay-Screen-Changer/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/Sok00/SteamPlay-Screen-Changer?label=release"></a>
  <img alt="Windows 10 and 11" src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?logo=windows&logoColor=white">
  <img alt="Rust" src="https://img.shields.io/badge/Rust-stable-B7410E?logo=rust&logoColor=white">
  <a href="LICENSE"><img alt="License GPL-3.0-or-later" src="https://img.shields.io/badge/license-GPL--3.0--or--later-blue"></a>
</p>

<p align="center">
  <a href="https://github.com/Sok00/SteamPlay-Screen-Changer/releases/latest"><img src="docs/download-en.svg" width="300" alt="Download for Windows (latest release)"></a>
</p>

<p align="center">
  <b>English</b> · <a href="README.de.md">Deutsch</a> · <a href="https://sok00.github.io/SteamPlay-Screen-Changer/">Website</a>
</p>

<p align="center">
  <img src="docs/screenshots/device1-en.png" width="760" alt="Device settings for a Steam Deck with the resolution set to match the device">
</p>

> [!NOTE]
> **Beta.** The program works, but it is new and has only been tested on a few setups. Expect bugs. If something goes wrong, the old display comes back when the stream ends, when you quit or on the next start. Please report problems under [Issues](https://github.com/Sok00/SteamPlay-Screen-Changer/issues), ideally with the log file.

## Download

Get the files from the [latest release](https://github.com/Sok00/SteamPlay-Screen-Changer/releases/latest):

| File | What it is |
|---|---|
| `SteamPlay-Screen-Changer-<version>-Setup.exe` | Installer with Start menu entry, optional autostart and uninstaller |
| `SteamPlay-Screen-Changer-<version>-Portable.zip` | The program without an installer: unpack and run |
| Source code (zip / tar.gz) | Added by GitHub to every release |
| `SHA256SUMS.txt` | Checksums of the files above |

The installer installs for all users into `Program Files` by default and asks for admin rights for that. On its first page you can pick "only for me" instead, which needs no admin rights. The program itself always runs without admin rights. The interface is in German on a German Windows and in English everywhere else.

## What it does

Steam Remote Play streams whatever your PC shows. If your PC runs at 2560 × 1440 and your Steam Deck shows 1280 × 800, the picture gets scaled down and black bars appear. SteamPlay Screen Changer notices the stream and changes the display for as long as it runs.

You create a profile per device (for example `steamdeck`) and choose one of two modes:

| Mode | During the stream | Your monitor |
|---|---|---|
| **Change resolution** | The chosen monitor switches to the profile's resolution, e.g. 1280 × 800 at 60 Hz | changes |
| **Virtual display** | An extra display that only exists inside the PC becomes the main display, and games open there. A preview window shows it on your real monitor. | stays as it is |

Further features:

- **Match the device**: the resolution follows what the device currently outputs. A Steam Deck in your hand reports 1280 × 800, docked to a TV maybe 1920 × 1080. If you dock it mid-stream, the resolution follows.
- **Game profiles**: a single game can get its own settings. They take priority over the device profile.
- **Program profiles**: also works without Remote Play. Add any program by the file name of its .exe (for example `obs64.exe`), and while it runs the monitor gets its own resolution and refresh rate, such as 60 Hz while you stream to Twitch. A program can also get a virtual display instead. Changes to a program profile apply only after **Save**, and before saving you can test them for 20 seconds. When the program quits, the old display comes back. Settings decide what wins when a Remote Play stream and a program run at the same time (Steam by default), and which program wins when several run (list order, started first or started last).
- **Safe restore**: the old display comes back when the stream ends, when you quit the program, and on the next start after a crash. In "Change resolution" mode the change is never saved permanently, so a Windows restart also restores it.
- **Fixed normal resolution**: on first start the program records your normal resolution and refresh rate. After every stream the monitor goes back to exactly that, even if the resolution changed during the stream (for example because you switched the screen on). You can change it in Settings, or pick "Automatic" to restore whatever was set before the stream.
- **Test**: try a profile for 20 seconds; afterwards it switches back on its own.
- **Updates**: the program looks for new versions on GitHub once a day, and installs them on its own (you choose this on the welcome screen, it is on by default). If you switch that off, it tells you and installs on request with one click. It never updates during a stream. It only connects to GitHub over HTTPS and shows the download address while it loads. An update is installed only if its checksum list carries the project's signature and the file matches it. The portable version swaps its program file the same way. "Download it yourself" opens the release page instead. A new version and a finished update are announced by a Windows notification, a green dot on the tray icon and a notice in the window; each of these can be switched off in Settings.
- **Runs in the background**: closing the window keeps the program in the notification area. Right-click the icon to pause, restore or quit. "Quit (restores the display)" puts the display back first; plain "Quit" leaves it as it is.
- **Help built in**: a welcome screen, a four-step setup assistant, (i) explanations next to settings and a help page.

## Getting started

1. Install and start the program. The setup assistant opens on the first start.
2. Pick your device. Devices Steam has already streamed to show up by themselves. The name has to match what Steam shows, e.g. `steamdeck`.
3. Choose a mode and a resolution. "Match device" is the easiest choice for a Steam Deck.
4. Start a game on the device via Steam Remote Play. About two seconds later your PC runs at the new resolution.

<p align="center">
  <img src="docs/screenshots/welcome-en.png" width="380" alt="Welcome screen">
  <img src="docs/screenshots/help-en.png" width="380" alt="Help page">
</p>

<p align="center">
  <img src="docs/screenshots/program-en.png" width="760" alt="Program profile for obs64.exe at 1920 × 1080 and 60 Hz">
</p>

## Virtual display

The "Virtual display" mode has two sources:

1. **Parsec VDD**: the display exists only during the stream. This needs the separately installed [Parsec Virtual Display Driver](https://github.com/nomi-san/parsec-vdd). The driver is freeware by Parsec, not open source, and not part of this program. The program only talks to it through its device interface. If the program crashes, the driver removes the virtual display by itself. If a resolution is missing, "Add to driver" stores it in the driver (asks for admin rights).
2. **Existing display**: a display that is already there, for example from the open-source [Virtual Display Driver](https://github.com/VirtualDrivers/Virtual-Display-Driver) (MIT) or an HDMI dummy plug. It is switched on for the stream, and the old layout comes back afterwards.

Options per profile:

- **Make it the main display** (recommended): Windows opens new games there, so they end up in the stream.
- **Move the game window there**: the window Steam reports for the game is moved to the virtual display.
- **Open preview while streaming**: shows the virtual display in a window on your real monitor. Hover it for "On top", "50 %" and "100 %"; right-click or double-click also toggles "On top". The preview frame rate in Settings only affects this window, not the stream.
- **Ctrl + Alt + Shift + V** moves the active window to the virtual display.

**Keep it ready (Settings → Virtual display → "Add on startup")**, off by default: the app adds a Parsec virtual display when it starts and removes it when it quits. Profiles with the Parsec source then use this display instead of adding one when the stream starts. That helps with games Steam starts a moment before the stream is detected: they already find the virtual display. With "Main display while the monitor is off" (on by default) the virtual display becomes the main display about 4 seconds after you switch your monitor off, so games start right there, and your monitor gets its role back when you switch it on. The mouse and new windows can wander onto the invisible display; the preview shows what is there.

Whenever a virtual display exists, the **Preview** button in the status card (top left) opens and closes the preview window, with or without a stream.

<p align="center">
  <img src="docs/screenshots/device2-en.png" width="760" alt="Device profile in virtual display mode">
</p>

## How the stream is detected

The program reads Steam's log files (`Steam\logs\streaming_log.txt` and `remote_connections.txt`) and checks the streaming port (UDP 27031). It looks for these lines:

- Start: `Streaming started to <device> at <IP>`
- Game: `Game: <name> (<AppID>)` or `Adding process … for gameID …`
- Output size of the device: `CLIENT: Video size: …, output size: 1280x800`
- End: the streaming port closes, the video stream stays at `NONE` for more than 8 seconds, or Steam exits.

Steam starts the stream together with the game, so the switch happens about two seconds after the game starts, before its window appears.

Settings and the log live in `%APPDATA%\SteamPlay Screen Changer` (`config.json`, `log.txt`, and `restore_state.json` while a change is active).

## Building from source

Requirements: [Rust](https://rustup.rs) (stable) and the Visual Studio Build Tools with the C++ workload.

```powershell
cargo build --release
# result: target\release\SteamPlayScreenChanger.exe
cargo test
```

The `.exe` needs no other files. To build the installer and the portable zip as well, you also need [Inno Setup 6](https://jrsoftware.org/isinfo.php) and Python 3:

```powershell
powershell -File tools\build-release.ps1
# result: dist\  (Setup.exe, Portable.zip, SHA256SUMS.txt)
```

The script also regenerates `THIRD-PARTY-LICENSES.txt` and checks that no path from your user profile ends up in the binary.

Icons are drawn as SVG in `assets/` (`icon.svg`, `icon-small.svg` for 16 to 32 px, `setup.svg`). After changing them, regenerate the `.ico`, tray and installer images:

```powershell
cargo run --release --manifest-path tools/icongen/Cargo.toml
```

| Path | Contents |
|---|---|
| `src/` | The program (Rust, egui) |
| `assets/` | Icon sources and generated images |
| `installer/` | Inno Setup script and the readme for the portable zip |
| `tools/` | Release script, license collector, icon generator |
| `docs/` | Website and screenshots |

## Common questions

<details>
<summary><b>Why does Steam Remote Play show black bars or a blurry picture on my Steam Deck?</b></summary>

Remote Play streams your PC's desktop at its own resolution. A PC at 2560 × 1440 (16:9) or 3440 × 1440 (21:9) does not fit the Steam Deck's 1280 × 800 (16:10) screen, so the picture is scaled down and black bars appear. The fix is to run the PC at the device's resolution while you stream. SteamPlay Screen Changer does this on its own when the stream starts and switches back when it ends.
</details>

<details>
<summary><b>Can Windows change the resolution automatically when a Steam Remote Play stream starts?</b></summary>

Windows and Steam have no setting for this. SteamPlay Screen Changer adds it: it reads Steam's own log files, sees which device the stream goes to and applies the profile for that device, about two seconds after the game starts.
</details>

<details>
<summary><b>Does it work when the Steam Deck is docked to a TV?</b></summary>

Yes. With “Match device” the PC follows what the device outputs: 1280 × 800 in your hands, the TV's resolution (for example 1920 × 1080) when docked. If you dock or undock during a stream, the resolution follows.
</details>

<details>
<summary><b>Can I stream at a different resolution without changing my monitor?</b></summary>

Yes, with the “Virtual display” mode. It adds a display that exists only inside the PC (with the free Parsec VDD driver, another virtual display driver or an HDMI dummy plug). Games open there and are streamed, your real monitor stays as it is, and a preview window shows the stream.
</details>

<details>
<summary><b>With a virtual display, why is the stream black once the game loads its 3D world?</b></summary>

Usually the game runs in exclusive fullscreen. Steam starts it a moment before the stream is detected, so it opens on your real monitor before the virtual display exists. The app then moves the window, but the game keeps drawing for the old display, and once it loads its 3D world the stream stays black. Set the game to “Borderless window” (sometimes called “Windowed fullscreen”). Or turn on Settings → Virtual display → “Add on startup” (since 0.1.5): the display then exists before the game starts, and with your monitor switched off it is the main display. Or start the stream first, for example the desktop or Big Picture, and launch the game after that.
</details>

<details>
<summary><b>With a virtual display, why does my real monitor still change resolution?</b></summary>

That is the game, not this app. In exclusive fullscreen a game sets the resolution of the display it starts on, and that is your monitor if the virtual display didn't exist yet. Pressing the Windows key brings the old resolution back because the game leaves fullscreen. The fix is the same: “Borderless window” in the game, or start the game after the stream. The log shows that the app didn't touch your monitor.
</details>

<details>
<summary><b>Why can't I see the preview window?</b></summary>

If your monitor is switched off when the stream starts, Windows doesn't report it, so the preview opens on the virtual display first. Since version 0.1.5 it moves to your monitor as soon as the monitor is back on. Otherwise check that “Open preview while streaming” is on in the profile, or open it from the tray menu.
</details>

<details>
<summary><b>Why are there two virtual displays?</b></summary>

The second one usually comes from another program, such as “ParsecVDisplay” or Parsec itself. SteamPlay Screen Changer only needs the Parsec VDD driver and adds and removes its own display. Quit the other program if you don't need it, or its display will shift your layout.
</details>

<details>
<summary><b>What happens to my resolution after the stream, or if the program crashes?</b></summary>

Your normal resolution comes back when the stream ends, when you quit, and on the next start after a crash. The normal resolution and refresh rate are recorded on first start and can be changed in Settings. The change is never saved permanently, so a Windows restart also restores it.
</details>

<details>
<summary><b>Does it change Steam or my games, and does it need admin rights?</b></summary>

No. It only reads Steam's log files and changes Windows display settings. Nothing is injected into Steam or games, no admin rights are needed to run it, and it sends no data about you. The only network access is the update check on GitHub, which you can switch off in Settings.
</details>

<details>
<summary><b>Does it work with Moonlight, Sunshine or Parsec streaming?</b></summary>

No. It detects Steam Remote Play streams only, because it relies on Steam's log files. Program profiles work with any streaming tool, though: add the tool's .exe (for example `sunshine.exe`) and its settings apply while it runs.
</details>

<details>
<summary><b>Can it switch my monitor to 60 Hz while I stream with OBS?</b></summary>

Yes. Under "Programs" add `obs64.exe`, pick the resolution and 60 Hz. As soon as OBS starts, the monitor switches; when OBS quits, the old resolution and refresh rate come back. This works for any program, not only for streaming.
</details>

## Support

The program is free. If it helps you, you can [buy me a coffee](https://buymeacoffee.com/sok00). The app has the same link in Settings and as a small cup next to "Help", and asks once, three days after the first start.

## License

SteamPlay Screen Changer is free software under the **GNU General Public License, version 3 or (at your option) any later version**. It comes without any warranty. See [`LICENSE`](LICENSE).

All bundled Rust libraries use GPL-3.0-compatible licenses (MIT, Apache-2.0, BSD, Zlib, ISC, BSL-1.0, Unicode-3.0 and others). The fonts embedded in egui use the SIL Open Font License 1.1 and the Ubuntu Font Licence 1.0. The full list with all license texts is in [`THIRD-PARTY-LICENSES.txt`](THIRD-PARTY-LICENSES.txt).

The description of the Parsec VDD device interface comes from the MIT-licensed project [nomi-san/parsec-vdd](https://github.com/nomi-san/parsec-vdd). No code was taken from it; the program talks to the driver with its own Rust code.
