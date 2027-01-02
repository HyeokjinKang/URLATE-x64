# URLATE for Windows

An experimental native 64-bit Windows version of [URLATE](https://github.com/HyeokjinKang/URLATE): Rust, Direct3D 11, WASAPI and Raw Input, without a browser engine.
It plays the same charts by the same rules as the web game and shares its accounts, records and settings.

| Folder | Content                                                                                          |
| ------ | ------------------------------------------------------------------------------------------------ |
| `core` | Charts, judgement, score, auto play and replay log. No Windows code, tested against the web game |
| `app`  | Window, graphics, audio, input, network and screens                                              |

The editor works on the same chart files as the web editor. A chart that was not saved yet is kept as `editor-draft.json` beside the settings and offered again the next time the editor opens.
Point at `Shortcuts` in the editor to see its keys.

`Mirrors public/…` at the top of a file names its counterpart in the web repository.

## Build

Needs [Rust](https://rustup.rs) and the Visual Studio C++ build tools.

```powershell
cargo build --release --target x86_64-pc-windows-msvc
```

The game is the single file `target/x86_64-pc-windows-msvc/release/urlate.exe`. It runs on Windows 10 and 11.
Settings, the login and downloaded songs are kept in `%LOCALAPPDATA%\URLATE`.

[Inno Setup 6](https://jrsoftware.org/isinfo.php) packs it into the installer, `target/installer/URLATE-v<version>-windows-x64-setup.exe`:

```powershell
./installer/build.ps1 -Exe target/x86_64-pc-windows-msvc/release/urlate.exe
```

It installs to `%LOCALAPPDATA%\Programs\URLATE` without an administrator. Uninstalling removes the downloads and keeps the settings, records and login.

## Release

1. Raise `version` in `Cargo.toml` and run `cargo check`, which also changes `Cargo.lock`.
2. Push to `main`, and take the installer from the artifact `urlate-windows-x64` of the `Windows` workflow.
3. Publish a release with the tag `v<version>` and the installer under the name it has.

Every older game then asks for the update when it reaches the menu. It downloads the installer, checks its SHA-256 and runs it, and the new version starts by itself. When that does not work, the player can try again or open the release page.
A release without the installer of its own version, such as after step 1 was forgotten, is left out.

## Keys

| Key                  | Action                                                      |
| -------------------- | ----------------------------------------------------------- |
| `F11`, `Alt + Enter` | Switch between a window and the mode that covers the screen |
| `Shift` + wheel      | Volume                                                      |
| `Esc`                | Pause, go back, quit from the menu                          |
| Arrows, `Enter`      | Move through menus, lists, settings and dialogs, and select |
| `Tab`                | Next tab of the settings, or difficulty on the song select  |
| `F2`, `F3`, `F4`     | Ranking, profile and settings on the song select            |

## Screen modes

| Mode        | Resolution                                                                                  |
| ----------- | ------------------------------------------------------------------------------------------- |
| Full screen | The monitor is switched to it, and back while another program is in front                   |
| Borderless  | The monitor stays as it is, and the game is drawn in the resolution and scaled to cover it |
| Window      | That of the window                                                                          |

## Sound output

Chosen in the settings under `Sound`, next to the delay that is measured for it. When the device refuses a mode, WASAPI Shared is used and the settings say so.

| Mode                | Meaning                                                                                                   |
| ------------------- | --------------------------------------------------------------------------------------------------------- |
| WASAPI Shared       | The shortest period of the driver. Other programs can be heard as well                                    |
| WASAPI Shared (RAW) | As above, without the effects of the driver, on devices that can leave them out                           |
| WASAPI Exclusive    | Without the mixer of Windows. Other programs are silent on the device while the game is open              |
| ASIO®               | Through an installed 64-bit ASIO driver, which sets the buffer size. Only offered where there is a driver |

## Options

| Option                                                            | Meaning                                   |
| ----------------------------------------------------------------- | ----------------------------------------- |
| `--window 1280x720`                                               | Start in a window of this size            |
| `--lang ko`                                                       | Language, `ko` or `en`                    |
| `--data <folder>`                                                 | Folder for settings and downloads         |
| `--warp`                                                          | Draw on the processor                     |
| `--script <file>`                                                 | Play by a script, see `app/src/script.rs` |
| `--site`, `--api`, `--cdn`, `--game`, `--mirai`, `--releases`, `--origin <url>` | Other servers, such as local ones         |

## Test

```powershell
cargo test --workspace --target x86_64-pc-windows-msvc
./tests/smoke.ps1 -Exe target/x86_64-pc-windows-msvc/release/urlate.exe
./tests/install.ps1 -Setup target/installer/URLATE-v0.2.1-windows-x64-setup.exe
```

`smoke.ps1` plays one song by script and starts another with the real mouse and keyboard, and leaves screenshots in `smoke`. `-SkipSong` leaves out the first, which takes two minutes.
`install.ps1` installs the game, lets it update itself from a server on the same computer and uninstalls it. It does not run where URLATE is installed.
Pull requests are checked with a debug build and `-SkipSong`. A push to `main`, or a run of the `Windows` workflow by hand, does all of it and keeps the installer.

## Following the web game

When its rules change, this writes what the tests expect again:

```powershell
node core/tests/fixtures/generate.mjs ../URLATE
```

`app/assets/images`, `app/assets/sounds` and `app/assets/locales/web` are copies of its files. `images/profile/user.webp` is `/profiles/pfp.webp` of the CDN.
`app/assets/videos` holds `/videos/croissant.mp4` and `/videos/coupyworks.mp4` of the CDN as animated WebP and Ogg Vorbis:

```sh
ffmpeg -i croissant.mp4 -an -vf format=bgra -c:v libwebp_anim -quality 90 -compression_level 6 -loop 1 croissant.webp
ffmpeg -i croissant.mp4 -vn -c:a libvorbis -q:a 6 croissant.ogg
```

## License

The source code is licensed under the [AGPLv3](LICENSE). The license does not apply to the assets used in the game, and the fonts have [their own](app/assets/fonts/README.md).
`app/src/audio/output/asio.rs` follows the interface of the ASIO SDK 2.3.4 by Steinberg, used under the GPLv3, which allows to combine it with the AGPLv3.
ASIO is a registered trademark of Steinberg Media Technologies GmbH.
The ASIO Compatible logo in `app/assets/images/brand` is the one that comes with the SDK, unchanged.
Brand "URLATE" and its logo are credited to Coupyworks.
