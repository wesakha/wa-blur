# WA Blur

Overlay privasi untuk aplikasi **WhatsApp Desktop di macOS** (versi Windows masih eksperimental). Cara kerjanya mirip extension blur untuk WhatsApp Web:

- Daftar chat, isi pesan, header chat (foto, nama, anggota), dan daftar status di-blur.
- Arahkan kursor ke satu pesan, satu baris chat, atau header untuk membuka bagian itu saja.
- `⌃⌥B` menyalakan atau mematikan blur dari mana saja.
- Ikon mata di menu bar berisi pilihan bagian yang di-blur, hover on/off, kekuatan blur (Halus/Sedang/Kuat), dan jalankan saat login.

WhatsApp sama sekali tidak diubah. WA Blur hanya memasang jendela transparan tepat di atas jendela WhatsApp dan membaca **posisi** elemen lewat Accessibility API. Tidak ada teks (pesan, nama, nomor) yang dibaca, dan tidak ada data yang dikirim ke mana pun.

> Proyek pribadi, tidak berafiliasi dengan WhatsApp atau Meta.

## Kebutuhan

- macOS 13 Ventura atau lebih baru, di Apple Silicon maupun Intel (termasuk Hackintosh). App-nya universal binary.
- Aplikasi WhatsApp resmi untuk Mac (bukan WhatsApp Web).
- Untuk Windows, lihat bagian [Windows (eksperimental)](#windows-eksperimental). Versi Windows adalah app terpisah yang ditulis dengan Rust.

## Pasang dari GitHub Releases

1. Unduh `WA-Blur-macOS.zip` dari halaman **Releases**, lalu ekstrak.
2. Pindahkan `WA Blur.app` ke folder **Applications**.
3. App ini tidak di-notarize Apple, jadi macOS akan memblokirnya saat pertama dibuka. Jalankan sekali di Terminal:

   ```bash
   xattr -dr com.apple.quarantine "/Applications/WA Blur.app"
   ```

4. Buka WA Blur, lalu beri izin di **System Settings → Privacy & Security → Accessibility → WA Blur**. Selama izin belum ada, seluruh jendela WhatsApp di-blur, jadi tetap aman.

## Build sendiri

Butuh Xcode atau Command Line Tools (`xcode-select --install`).

```bash
./build.sh
cp -R "build/WA Blur.app" /Applications/
open "/Applications/WA Blur.app"
```

> App di-sign ad-hoc, jadi setiap kali di-build ulang, izin Accessibility harus dihapus lalu diberikan lagi (atau jalankan `tccutil reset Accessibility local.wablur.WABlur`).

## Windows (eksperimental)

Folder [`windows/`](windows) berisi versi Windows 10/11 yang ditulis dengan Rust. Hasilnya satu file `WA Blur.exe` tanpa installer dan tanpa runtime tambahan. Cara kerjanya sama dengan versi Mac: overlay tembus-klik di atas jendela WhatsApp, dengan posisi elemen dibaca lewat UI Automation. WhatsApp untuk Windows memakai WebView2, jadi elemen dikenali dari id halaman WhatsApp Web (`pane-side`, `main`).

1. Unduh `WA-Blur-Windows.zip` dari **Releases** (atau dari tab **Actions** untuk build terbaru), lalu ekstrak.
2. Jalankan `WA Blur.exe`. Windows SmartScreen mungkin memperingatkan karena app tidak di-sign; pilih **More info → Run anyway**.
3. Ikonnya muncul di system tray (pojok kanan bawah). Klik untuk membuka menu. `Ctrl+Alt+B` menyalakan atau mematikan blur.

Versi ini belum disetel dengan WhatsApp Windows yang sebenarnya. Kalau ada yang tidak pas:

- **Blur tidak muncul sama sekali:** coba **Mode render → Mode B** di menu tray.
- **Area salah atau hover meleset:** buka satu chat di WhatsApp, pilih **Simpan struktur UI WhatsApp (debug)** di menu tray, lalu kirim file `wablur-dump.txt` dari Desktop. File itu hanya berisi posisi dan jenis elemen (angka panjang disamarkan), tanpa isi pesan atau nama.

Build sendiri di Windows (butuh [Rust](https://rustup.rs)):

```bash
cd windows
cargo build --release
```

## Rilis otomatis

GitHub Actions (`.github/workflows/build.yml`) mem-build app macOS dan Windows di setiap push ke `main`; hasilnya bisa diunduh dari tab **Actions**. Untuk membuat Release:

```bash
git tag v1.0.0
git push origin v1.0.0
```

## Catatan

- Untuk screen share di Zoom/Meet, pilih **share seluruh layar**. Kalau yang dibagikan hanya jendela WhatsApp, overlay tidak ikut terekam.
- Saat jendela WhatsApp di-resize, isi jendela di-blur penuh sesaat sampai posisi elemen terbaca ulang. Hal yang sama terjadi sekitar 0,25 detik setelah scroll atau klik.
- Yang diikuti hanya jendela WhatsApp utama (yang terbesar).
- Elemen dikenali dari identifier internal WhatsApp (`ChatMessagesTableView`, `WAMessageBubbleTableViewCell`, dan lain-lain). Kalau update WhatsApp mengganti identifier tersebut, area yang tidak dikenali tidak akan ter-blur. Diuji dengan WhatsApp 26.46.74 di macOS 27.
