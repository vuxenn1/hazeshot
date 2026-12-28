# HazeShot

A small screenshot tool for Windows. Press a key, drag over an area, draw on it if you like, then copy or save it. Everything stays on your computer.

![Selecting an area and drawing on it](images/editor.png)

## Features

- **Fast selection.** The screen freezes while you choose. Move or resize the area afterwards, even across several monitors.
- **Drawing tools.** Pen, line, arrow, rectangle, ellipse, marker and text, with undo and redo.
- **Hiding tools.** A blur brush, a blur box and a solid box.
- **Quick output.** Copy to the clipboard or save as PNG or JPG. Files are numbered for you.
- **Full screen in one key.** An optional hotkey saves every monitor at once.
- **Light.** One file of about 550 KB. It used under 5 MB of memory while waiting in our tests.
- **English and Turkish.** The settings window has a light and a dark theme.

## Install

1. Download `HazeShot.exe` from the [releases page](../../releases).
2. Open it and choose **Install**. Administrator rights are not needed.
3. Press `PrtSc` to take a screenshot.

You can delete the downloaded file afterwards. HazeShot starts with Windows, which you can turn off in its settings.

- **To update,** choose **Check for updates** in the settings, download the newer `HazeShot.exe` and open it. Your settings stay.
- **To remove it,** use the list of installed apps in Windows. Your screenshots stay.
- **To try it first,** choose **Run without installing**.

HazeShot is made for 64-bit Windows 10 and 11. So far it has been tested on Windows 11 only.

### Windows shows a warning

HazeShot is not signed, because signing certificates usually cost money. Windows may therefore show an "unknown publisher" warning the first time you open it. The warning means that Windows does not know the file yet. If you prefer not to trust a download, read the code and [build it yourself](#build-it-yourself).

### Check your download

Released files are built by [GitHub Actions](.github/workflows/build.yml) from the public code, not on a private computer. You can check this yourself.

Compare the SHA-256 code with the one in the release notes:

```powershell
Get-FileHash .\HazeShot.exe
```

With the [GitHub command line tool](https://cli.github.com) you can also confirm that the file was built from this repository:

```powershell
gh attestation verify .\HazeShot.exe --repo vuxenn1/hazeshot
```

Version 0.1.0 was also scanned by [VirusTotal](https://www.virustotal.com/gui/file/d8734d4aff5c01aa4600802e544cbe1613ff3765e2376dd68960aaff5e6eabd4). On 28 December 2026, 69 of 70 scanners found nothing and one (DeepInstinct) flagged the file. We believe this is a false alarm, which is common for new programs without a signature. The link shows the current result.

## Shortcuts

| Key | Action |
|---|---|
| `PrtSc` | Take a screenshot (can be changed) |
| `Ctrl+C` | Copy |
| `Ctrl+S` | Save at once |
| `Ctrl+Shift+S` | Save as |
| `Ctrl+A` | Select this monitor, press again for all monitors |
| `Ctrl+Z` / `Ctrl+Y` | Undo / redo |
| Mouse wheel | Line thickness or text size |
| Arrow keys | Move the selection by one pixel |
| `Shift` + arrow keys | Resize the selection by one pixel |
| `Esc` | Put the tool away, then close |

## Settings

Right-click the tray icon and choose **Settings**.

| Light | Dark |
|---|---|
| ![Settings in the light theme](images/settings-light.png) | ![Settings in the dark theme](images/settings-dark.png) |

## Privacy and security

HazeShot contains no network code. There are no accounts, ads, statistics or automatic updates. It never asks for administrator rights. **Check for updates** only opens the releases page in your browser.

This is everything it stores:

| Place | What |
|---|---|
| `Documents\HazeShot` | Your screenshots (the folder can be changed) |
| `%APPDATA%\HazeShot\settings.ini` | Your settings, as plain text |
| `%LOCALAPPDATA%\Programs\HazeShot` | The installed program |
| Start menu | One shortcut |
| `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` | The startup entry |
| `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\HazeShot` | The entry in the list of installed apps |

Removing HazeShot deletes all of these except your screenshots. Windows cannot delete a running program, so the old exe is moved to your temporary folder.

Good to know:

- **Use the solid box for secrets.** Blurred text can sometimes be guessed, a solid box cannot.
- **Other programs can read the clipboard.** Copied screenshots are marked so that Windows does not sync them to your other devices. The clipboard history on the same computer can still keep them.
- **Cloud folders still sync.** If your Documents folder is in OneDrive, saved screenshots are uploaded by OneDrive.
- **Save and folder windows belong to Windows.** They can open network folders if you browse to one.

## Build it yourself

You need [Rust](https://rustup.rs) 1.88 or newer with the Microsoft C++ build tools.

```
cargo test
cargo build --release
```

The result is `target\release\hazeshot.exe`. The only dependency is Microsoft's `windows-sys` crate with its small helper `windows-link`.

Useful options:

| Option | Effect |
|---|---|
| `--portable` | Run without asking to install |
| `--capture` | Take a screenshot right away |
| `--uninstall` | Remove the installed program |

## License

[MIT](LICENSE)
