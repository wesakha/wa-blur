# WA Blur

A privacy overlay for the **WhatsApp Desktop app on macOS**, with an experimental Windows version. It works like the blur extensions for WhatsApp Web:

- The chat list, messages, chat header (photo, name, members) and status list are blurred.
- Hover over a single message, chat row or the header to reveal just that item.
- `⌃⌥B` turns the blur on or off from anywhere.
- The eye icon in the menu bar lets you pick which parts are blurred, toggle hover reveal, set the blur strength (Halus / Sedang / Kuat, i.e. light / medium / strong) and launch at login.

WhatsApp itself is never modified. WA Blur only places a transparent window directly above the WhatsApp window and reads the **positions** of its elements through the Accessibility API. No text (messages, names, numbers) is read, and no data is sent anywhere.

> Personal project, not affiliated with WhatsApp or Meta.

> The app's menus are currently in Indonesian. Menu names below are quoted as they appear, with a translation.

## Requirements

- macOS 13 Ventura or later, on Apple Silicon or Intel (including Hackintosh). The app is a universal binary.
- The official WhatsApp app for Mac (not WhatsApp Web).
- For Windows, see [Windows (experimental)](#windows-experimental). The Windows version is a separate app written in Rust.

## Install from GitHub Releases

1. Download `WA-Blur-macOS.zip` from the **Releases** page and unzip it.
2. Move `WA Blur.app` to your **Applications** folder.
3. The app is not notarized by Apple, so macOS blocks it on first launch. Run this once in Terminal:

   ```bash
   xattr -dr com.apple.quarantine "/Applications/WA Blur.app"
   ```

4. Open WA Blur, then grant access in **System Settings → Privacy & Security → Accessibility → WA Blur**. Until access is granted, the whole WhatsApp window is blurred, so nothing leaks in the meantime.

## Build it yourself

Requires Xcode or the Command Line Tools (`xcode-select --install`).

```bash
./build.sh
cp -R "build/WA Blur.app" /Applications/
open "/Applications/WA Blur.app"
```

> The app is ad-hoc signed, so after every rebuild the Accessibility permission has to be removed and granted again (or run `tccutil reset Accessibility local.wablur.WABlur`).

## Windows (experimental)

The [`windows/`](windows) folder contains a Windows 10/11 version written in Rust. It builds to a single `WA Blur.exe` with no installer and no extra runtime. It works the same way as the Mac version: a click-through overlay above the WhatsApp window, with element positions read through UI Automation. WhatsApp for Windows runs on WebView2, so elements are recognized by the ids of the WhatsApp Web page (`pane-side`, `main`).

1. Download `WA-Blur-Windows.zip` from **Releases** (or from the **Actions** tab for the latest build) and unzip it.
2. Run `WA Blur.exe`. Windows SmartScreen may warn you because the app is not signed; choose **More info → Run anyway**.
3. The icon appears in the system tray (bottom right). Click it to open the menu. `Ctrl+Alt+B` turns the blur on or off.

This version has not been tuned against the real WhatsApp for Windows yet. If something is off:

- **No blur appears at all:** try **Mode render → Mode B** in the tray menu.
- **Wrong areas or hover is off:** open a chat in WhatsApp, choose **Simpan struktur UI WhatsApp (debug)** ("Save WhatsApp UI structure") in the tray menu, and attach the `wablur-dump.txt` file from your Desktop to an issue. The file only contains element positions and types (long numbers are masked), never message contents or names.

Build it yourself on Windows (requires [Rust](https://rustup.rs)):

```bash
cd windows
cargo build --release
```

## Automatic releases

GitHub Actions (`.github/workflows/build.yml`) builds the macOS and Windows apps on every push to `main`; the results can be downloaded from the **Actions** tab. To publish a Release:

```bash
git tag v1.0.1
git push origin v1.0.1
```

## Notes

- For screen sharing in Zoom/Meet, choose **share entire screen**. If you share only the WhatsApp window, the overlay is not captured.
- While the WhatsApp window is being resized, its whole content is blurred briefly until element positions are read again. Hover reveal also pauses for about 0.25 seconds after scrolling or clicking.
- Only the main (largest) WhatsApp window is tracked.
- Elements are recognized by WhatsApp's internal identifiers (`ChatMessagesTableView`, `WAMessageBubbleTableViewCell`, and others). If a WhatsApp update changes them, unrecognized areas will not be blurred. Tested with WhatsApp 26.46.74 on macOS 27.

## License

[MIT](LICENSE)
