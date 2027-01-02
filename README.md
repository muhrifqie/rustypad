<div align="center">

<img src="docs/gambar/logo.svg" width="88" alt="">

# RustyPad

Editor teks ringan untuk Windows, pengganti Notepad. Ditulis dengan Rust dan digambar oleh GPU.

[![Rilis](https://img.shields.io/github/v/release/muhrifqie/rustypad?label=rilis&color=0067c0)](https://github.com/muhrifqie/rustypad/releases/latest)
[![MIT](https://img.shields.io/badge/lisensi-MIT-0067c0)](LICENSE)
![Windows 10/11](https://img.shields.io/badge/Windows-10%20%7C%2011-0067c0)

**[Unduh installer](https://github.com/muhrifqie/rustypad/releases/latest)** · [Fitur](#fitur-unggulan) · [Pintasan](#pintasan) · [English](README.en.md)

![Demo RustyPad: pratinjau Markdown, mode sensor, mode tabel, pencarian, dan mode terang](docs/gambar/demo.gif)

</div>

## Pasang

1. Unduh `RustyPad-Setup-<versi>.exe` dari [halaman rilis](https://github.com/muhrifqie/rustypad/releases/latest).
2. Buka berkasnya. Tidak perlu hak administrator dan tidak ada unduhan tambahan.

Installer belum ditandatangani secara digital, jadi Windows SmartScreen bisa menampilkan peringatan. Pilih **More info**, lalu **Run anyway**. Kalau ragu, [build sendiri](#build-dari-kode) dari kode ini.

Sejak 0.4.0, versi baru diberitahukan di bar bawah dan dipasang dengan satu klik. Untuk itu aplikasi bertanya ke GitHub saat dibuka dan tiap 12 jam; bisa dimatikan di Pengaturan > Bantuan.

Menghapusnya lewat Setelan Windows > Aplikasi. Catatan di `%APPDATA%\rustypad` tidak ikut terhapus.

## Fitur unggulan

### Catatan tidak hilang

Tab yang belum disimpan tetap ada setelah aplikasi ditutup atau PC dinyalakan ulang. Ada riwayat versi, dan tab yang tertutup bisa dibuka lagi dengan Ctrl+Shift+W.

### Sinkron antar PC, dikunci dari ujung ke ujung

Daftar dengan email dan password, lalu masuk dengan akun yang sama di PC lain. Catatan, teks cepat, dan pengaturan ikut. Isi dikunci di PC sebelum dikirim, jadi server hanya menyimpan teks terkunci. [Cara kerja dan batasnya](#akun-dan-sinkron)

![Popup akun berisi ringkasan sinkron](docs/gambar/sinkron.png)

### Mode tabel

Teks berpemisah `|`, tab, `;`, `,`, atau `:` tampil sebagai tabel. Salin satu kolom dengan sekali klik, atau saring menurut status.

![Mode tabel](docs/gambar/tabel.png)

### Hitung di dalam teks

Tulis `kopi 2 x 15.000` lalu tekan F9, hasilnya ditulis di belakangnya: `= 30.000`. Persen juga bisa: `Rp1.500.000 - 10%`. Pilih beberapa baris berakhiran angka untuk melihat jumlahnya.

### Email OTP

Tekan Ctrl+Alt+O untuk membuat sampai 10 email sementara sekaligus lewat [WaroengMail](https://waroengmail.com). Semuanya dipantau bersamaan selama 15 menit, dan kodenya muncul di baris masing-masing, juga saat jendelanya ditutup. Email di dalam teks juga bisa dicek: pilih atau klik kanan barisnya, lalu **Cek kode**. Link verifikasi di isi email jadi tombol sendiri, dan **Buka email** membuka email lengkapnya di browser. Inbox WaroengMail bisa dibaca siapa pun yang tahu alamatnya, jadi jangan dipakai untuk akun penting.

### Panel folder

Tekan Ctrl+B, lalu klik kanan sebuah berkas: sematkan di atas, ganti nama, gandakan, buat berkas baru, atau hapus ke Recycle Bin. Tab yang terbuka, isi yang belum disimpan, dan riwayat versinya ikut ke nama baru. Nama yang sudah dipakai berkas lain ditolak, tidak ditimpa.

### Perintah AI

Pilih teks, tekan Ctrl+I, lalu tulis maunya: "urutkan dari termurah", "rapikan", "jadikan tabel". Hasilnya tampil dulu sebelum mengganti teks. Bisa memakai GLM dengan key sendiri, atau Claude dan Codex yang sudah terpasang di PC. Password yang dikenali diganti penanda sebelum dikirim.

Bisa juga bertanya tentang isi teks, atau memakai **Alat lokal**: AI hanya memilih langkahnya, datanya diolah di PC dan tidak dikirim. Lihat [panduan AI](docs/ai.md).

### API lokal untuk bot dan skrip

Skrip di PC yang sama bisa mengambil akun berikutnya dari daftar, mengurutkan teks, atau menambah baris ke tab. Mati sampai dinyalakan, dan butuh token. Lihat [panduan API](docs/api.md).

### Mode sensor

Ctrl+Alt+X menutup password di layar, misalnya saat berbagi layar. Isinya tetap bisa disalin.

![Mode sensor menutup kolom password](docs/gambar/sensor.png)

### Markdown berdampingan

Pratinjau ikut berubah selagi mengetik.

![Teks Markdown di kiri dan pratinjaunya di kanan](docs/gambar/utama.png)

### Cari, ganti, dan saring

Regex, huruf besar/kecil, kata utuh, pencarian di seluruh folder, dan penyaring baris ke tab baru.

![Pencarian di kode Rust](docs/gambar/cari.png)

<details>
<summary><b>Gambar lain:</b> mode terang, pengaturan, panduan pintasan</summary>

![Mode terang](docs/gambar/terang.png)
![Halaman pengaturan](docs/gambar/pengaturan.png)
![Panduan pintasan keyboard](docs/gambar/pintasan.png)

</details>

## Semua fitur

| Bagian | Isi |
|---|---|
| Berkas | UTF-8, UTF-16, Windows-1252; LF, CRLF, CR dipertahankan; nama tanpa akhiran jadi `.txt`; simpan otomatis; cetak; muat ulang saat berkas diubah program lain |
| Tab | Sematkan, warnai, kunci, ganti nama, gandakan, geser, belah dua |
| Edit | Multi-kursor, blok kolom, pindah dan gandakan baris, rapikan JSON, komentar, daftar centang, pembuat password acak |
| Kode | Pewarnaan 18 bahasa, pasangan kurung, peta dokumen |
| Daftar | Status per baris, cari yang dobel, bandingkan dua tab, ambil semua email, tautan, atau nomor HP |
| Cepat | Semua perintah (Ctrl+Shift+P), lompat ke berkas, riwayat salin, teks cepat dengan `{tanggal}` dan `{jam}` |
| Tampilan | Terang, gelap, hitam; latar Mica, akrilik, atau kaca; 13 font kode; warna aksen; mode fokus |
| Berbagi | Tautan terkunci dengan masa berlaku dan kata sandi, lewat [server sendiri](docs/server.md) |

Tampilan aplikasi berbahasa Indonesia.

## Pintasan

Tekan F1 di aplikasi untuk panduan bergambar.

<details>
<summary>Daftar pintasan</summary>

| Tombol | Fungsi |
|---|---|
| Ctrl+N / Ctrl+T | Tab baru |
| Ctrl+O | Buka (atau seret berkas ke jendela) |
| Ctrl+S / Ctrl+Shift+S | Simpan / Simpan sebagai |
| Ctrl+Alt+U | Akun dan sinkron |
| Ctrl+P | Lompat ke tab atau berkas |
| Ctrl+B | Panel folder |
| F2 di atas berkas di panel | Ganti nama berkas |
| Ctrl+W | Tutup tab |
| Ctrl+Tab / Ctrl+Shift+Tab | Pindah tab |
| Ctrl+Shift+W | Buka lagi tab yang ditutup |
| Ctrl+Alt+P | Sematkan atau lepas tab |
| Ctrl+F / Ctrl+H | Cari / Ganti |
| F3 / Shift+F3 | Hasil berikutnya / sebelumnya |
| Alt+Z | Bungkus baris |
| F9 | Hitung |
| Ctrl+Enter | Centang daftar |
| Ctrl+Alt+G | Buat password acak |
| Ctrl+Alt+K | Cetak |
| Ctrl+Shift+V / Ctrl+Alt+V | Riwayat salin / Teks cepat |
| F5 | Sisipkan tanggal dan jam |
| Ctrl+Shift+M / Ctrl+Alt+M | Pratinjau Markdown / Peta dokumen |
| Ctrl+Alt+X / Ctrl+Alt+L | Mode sensor / Kunci tab |
| F11 / Ctrl+Alt+T | Mode fokus / Selalu di atas |
| Ctrl+I | Perintah AI |
| Ctrl+Alt+O | Email OTP |
| Ctrl+Alt+I | Statistik teks |
| Ctrl++ / Ctrl+- / Ctrl+0 | Ukuran huruf |
| Ctrl+Shift+P | Semua perintah |
| Ctrl+Shift+T | Mode tabel |
| Ctrl+Alt+F | Saring baris |
| Ctrl+Shift+F | Cari di folder |
| Ctrl+\ | Bagi layar |
| Alt+Shift+panah | Blok kolom |
| Ctrl+1 / 2 / 3 | Tandai digunakan / mati / aktif |
| Ctrl+Alt+B | Bagikan lewat tautan |
| F1 | Panduan pintasan |

</details>

## Akun dan sinkron

Klik **Masuk** di kanan atas atau tekan Ctrl+Alt+U. Akun bersifat pilihan; tanpa akun semua fitur lain tetap jalan dan catatan tinggal di PC.

- Yang ikut: tab yang belum jadi berkas, teks cepat, dan pengaturan. Berkas dari disk tidak ikut.
- Kunci dibuat dari password di PC (PBKDF2-SHA256, 600.000 putaran) dan isi dikunci dengan AES-256-GCM. Server menyimpan email, nama perangkat, dan isi terkunci.
- Kode pemulihan muncul sekali saat daftar. **Kalau password dan kode itu hilang dua-duanya, catatan di server tidak bisa dibuka oleh siapa pun.**
- Diubah di dua PC bersamaan: dua-duanya disimpan.
- Menutup catatan menghapusnya di semua PC. Sampah menyimpannya selama 30 hari.
- Batas: 1 MB per catatan, 500 isi dan 30 MB per akun. Layanan ini gratis dan tanpa jaminan selalu menyala.

Kodenya ada di [`share/`](share). Mau memakai server sendiri? Lihat [docs/server.md](docs/server.md).

## Build dari kode

Perlu Windows, [Rust](https://rustup.rs) stabil, dan Visual Studio Build Tools (C++).

```powershell
cargo run -p rustypad
cargo test --workspace
powershell -ExecutionPolicy Bypass -File tools/release.ps1
```

Perintah terakhir membuat installer di `target/dist`.

| Folder | Isi |
|---|---|
| `crates/rustypad` | Aplikasinya |
| `crates/inal-ui`, `crates/inal-panes` | Tema, pengaturan, tab, dan belah layar |
| `share` | Server sinkron dan berbagi (Cloudflare Workers) |
| `tools` | Installer dan pratinjau di browser |

## Ikut membantu

Bug dan usulan: [buka issue](https://github.com/muhrifqie/rustypad/issues). Celah keamanan: ikuti [SECURITY.md](SECURITY.md), jangan lewat issue.

## Kredit dan lisensi

Lisensi [MIT](LICENSE). Bermula dari [inalterm](https://github.com/gelenmedya/inalterm) karya Özer Güzel (gelenmedya), dengan gaya tampilan dari [RustyFiles](https://github.com/gelenmedya/rustyfiles). Font dan pustaka lain ada di [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
