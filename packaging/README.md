# Packages

Every script builds with the `dist` profile into `target/packages` (or `$DIST_DIR`). Check out `layerlens-engine`
next to this repository, at the tag in `ENGINE_REV`. The icons come from `assets/icon` (or `$ICON_DIR`). Licence
texts, notices and font licences of both repositories are put into every package, and those of the Rust crates in the binary
(`third_party.py`, needs Python 3).

| System | Command | Result | Needs |
|---|---|---|---|
| Linux x86_64 | `packaging/linux/build.sh` | `.AppImage`, `.tar.gz` | C compiler, curl, file; no `-dev` packages |
| macOS 11 or later | `packaging/macos/build.sh` | universal `.dmg` | Xcode tools, both Rust targets |
| Windows x86_64 | `packaging/windows/build.sh` (Git Bash) | installer, `.zip` | MSVC tools, 7-Zip, Inno Setup 6 (`$ISCC`) |

For macOS first run `rustup target add aarch64-apple-darwin x86_64-apple-darwin`. Build Linux releases on Ubuntu
22.04, so that they also run on systems with an older glibc.

## Release

1. Tag the engine with the name in `ENGINE_REV` and push the tag.
2. Tag LayerLens `vX.Y.Z` or `vX.Y.Z-rc.N` and push it. The tag has to agree with the Cargo version
   (`packaging/check-version.sh`).
3. The `Release` workflow builds the three packages and `SHA256SUMS` and publishes them as a GitHub Release, as a
   pre-release if the tag contains `-`. The notes are the version's section of `CHANGELOG.md`.

Started by hand on a branch, or by a push to a `release/…` branch, the workflow only builds; the packages are kept as workflow artifacts.

## Updates

The app updates itself from the GitHub releases. What it replaces depends on how it was installed:

| Installation | Package it downloads | How it is replaced |
|---|---|---|
| AppImage | `LayerLens-V-x86_64.AppImage` | renamed over the old file, which keeps its name |
| `.tar.gz`, unpacked | `layerlens-V-linux-x86_64.tar.gz` | copied over the folder |
| `.tar.gz`, installed | the same | the new `install.sh` runs for the same prefix |
| macOS app | `LayerLens-V-macos-universal.dmg` | the `.app` is swapped |
| Windows installer | `LayerLens-V-windows-x86_64-setup.exe` | run silently into the same folder |
| Windows `.zip` | `layerlens-V-windows-x86_64.zip` | copied over the folder |

The names of these files, the folders inside the archives and `SHA256SUMS` are a contract with the updaters of the versions
that are already out: do not rename them. So are `share/doc/layerlens` and `install.sh` (Linux) and `licenses\`,
`layerlens.ico` and `unins000.exe` (Windows), which tell the installations apart. Releases are found by their `vX.Y.Z` tags.

## Installing on Linux

- AppImage: `chmod +x LayerLens-*.AppImage` and run it. It needs FUSE; without it add `--appimage-extract-and-run`.
  Menu entry and file associations come with tools such as AppImageLauncher.
- `.tar.gz`: unpack it and run `./install.sh`, which installs to `~/.local` with menu entry and file types.

Both need a Vulkan driver. The file dialogs use an XDG desktop portal (`xdg-desktop-portal` with the backend of your
desktop) or, without one, `zenity`; the dialog that explains a failed start needs `zenity`. Install one of them if no
dialog opens.

## File types

LayerLens opens `.lens`, `.gcode` and `.gcode.3mf`. `.gcode.3mf` files are 3MF files, so LayerLens is only offered
under "Open with" for them and does not take over from the slicer. (A system without any other program for 3MF
files may still pick it.) On macOS, Finder cannot hand a file to LayerLens yet: use ⌘O or drag and drop.

## Unsigned builds

The packages have no paid developer signature, so the systems warn. Check the download against `SHA256SUMS` first.

- **macOS** (the app is only ad-hoc signed): "Apple could not verify LayerLens". Drag the app to Applications, try
  to open it once, then choose **System Settings > Privacy & Security > Open Anyway**. Or in a terminal:
  `xattr -dr com.apple.quarantine /Applications/LayerLens.app`.
- **Windows**: SmartScreen says "Windows protected your PC". Choose **More info > Run anyway**. For the `.zip`,
  you can instead tick **Unblock** in the file's properties before unpacking.
