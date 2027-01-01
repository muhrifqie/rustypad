# RustyPad

Editor teks ringan untuk Windows, dengan tampilan keluarga [RustyFiles](https://github.com/gelenmedya/rustyfiles). Rust + GPUI, digambar GPU.

## Yang sudah bisa

- Buka dan simpan berkas. Encoding (UTF-8, UTF-8 BOM, UTF-16, Windows-1252) dan akhir baris (LF, CRLF, CR) dipertahankan
- Banyak tab, bisa digeser dan dibelah berdampingan
- Undo dan redo, multi-kursor (Alt+klik)
- Cari dan ganti: huruf besar/kecil, kata utuh
- Bungkus baris, nomor baris, ukuran huruf
- Tema, aksen, dan latar (Mica, HyperGlass) ikut setelan RustyFiles
- Tanya dulu sebelum menutup teks yang belum disimpan, atau menimpa berkas yang diubah program lain
- Ingat berkas yang terbuka dan posisi jendela
- Tab: sematkan, warnai, kunci, ganti nama, gandakan, buka lagi yang ditutup
- Panel folder, lompat cepat ke berkas, berkas terakhir
- Pratinjau Markdown, peta dokumen, mode fokus, jendela selalu di atas
- Mode sensor: password di layar ditutup, isinya tetap bisa disalin
- Riwayat salin (hanya di memori) dan teks cepat dengan `{tanggal}`, `{jam}`, `{hari}`, `{salinan}`
- Simpan otomatis, dan muat ulang saat berkas diubah program lain
- Akun dan sinkron: catatan, teks cepat, dan pengaturan sama di semua PC
- Ambil semua email, tautan, nomor HP, atau baris dobel ke tab baru

## Akun dan sinkron

Klik **Masuk** di kanan atas atau tekan Ctrl+Alt+U, lalu daftar dengan email dan password. Di PC lain cukup masuk dengan akun yang sama.

- Yang ikut: tab yang belum jadi berkas, teks cepat, dan pengaturan. Berkas dari disk tidak ikut
- Isi dikunci (AES-256-GCM) di PC sebelum dikirim. Server hanya menyimpan teks terkunci, jadi tidak bisa membaca atau mereset password
- Kode pemulihan muncul sekali saat daftar. Password dan kode hilang dua-duanya = catatan di server tidak bisa dibuka lagi
- Diubah di dua PC bersamaan: dua-duanya disimpan
- Menutup catatan menghapusnya di semua PC, bisa diambil lagi dari Sampah selama 30 hari
- Batas: 1 MB per catatan, 500 isi dan 30 MB per akun

Server ada di `share/` (Cloudflare Workers + D1). Tes dua PC: `npx wrangler dev` di `share/`, lalu `cargo test -p rustypad two_computers -- --ignored`.

## Pintasan

| Tombol | Fungsi |
|---|---|
| Ctrl+N / Ctrl+T | Tab baru |
| Ctrl+O | Buka (atau seret berkas ke jendela) |
| Ctrl+S / Ctrl+Shift+S | Simpan / Simpan sebagai |
| Ctrl+Alt+U | Akun dan sinkron |
| Ctrl+P | Lompat ke tab atau berkas |
| Ctrl+B | Panel folder |
| Ctrl+W | Tutup tab |
| Ctrl+Tab / Ctrl+Shift+Tab | Pindah tab |
| Ctrl+Shift+W | Buka lagi tab yang ditutup |
| Ctrl+Alt+P | Sematkan atau lepas tab |
| Ctrl+F / Ctrl+H | Cari / Ganti |
| F3 / Shift+F3 | Hasil berikutnya / sebelumnya |
| Alt+Z | Bungkus baris |
| Ctrl+Shift+V / Ctrl+Alt+V | Riwayat salin / Teks cepat |
| F5 | Sisipkan tanggal dan jam |
| Ctrl+Shift+M / Ctrl+Alt+M | Pratinjau Markdown / Peta dokumen |
| Ctrl+Alt+X / Ctrl+Alt+L | Mode sensor / Kunci tab |
| F11 / Ctrl+Alt+T | Mode fokus / Selalu di atas |
| Ctrl+Alt+I | Statistik teks |
| Ctrl++ / Ctrl+- / Ctrl+0 | Ukuran huruf |

## Build

```powershell
cargo build --release
```

Hasilnya `target/release/rustypad.exe`. Tes: `cargo test --workspace`.

Setelan ada di `%APPDATA%\rustypad\settings.toml` (mis. `font_family`, `font_size`, `word_wrap`, `line_numbers`, `theme`).

## Installer

`powershell -ExecutionPolicy Bypass -File tools/release.ps1` menghasilkan `target/dist/RustyPad-Setup-<versi>.exe`: satu berkas, tanpa Visual C++ Runtime. Dibuka langsung = memasang untuk pengguna itu (tanpa administrator). `--install <folder>` memasang tanpa bertanya, `--uninstall` menghapus. Datanya di `%APPDATA%\rustypad` tidak ikut terhapus.

## Kredit

Bermula dari [inalterm](https://github.com/gelenmedya/inalterm) karya Özer Güzel (gelenmedya), lisensi MIT. Lihat [LICENSE](LICENSE) dan [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
