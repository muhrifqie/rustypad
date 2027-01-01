# Perintah AI

Sejak 0.6.0. Pilih teks (atau tidak memilih apa pun untuk seluruh isi tab), tekan **Ctrl+I**, tulis perintahnya, lalu Enter. Hasilnya tampil dulu. Setelah itu pilih **Ganti teks**, **Ke tab baru**, atau **Salin**. Ctrl+Z mengembalikan teks yang diganti.

## Siapa yang mengerjakan

| Pilihan | Yang dibutuhkan |
|---|---|
| GLM | Key dari z.ai, diisi di Pengaturan > AI |
| Claude | Claude Code terpasang dan sudah login (`claude`) |
| Codex | Codex CLI terpasang dan sudah login (`codex`). Belum pernah diuji dengan program aslinya |

Claude dan Codex dikenali otomatis dari PATH dan `~/.local/bin`. Pemakaiannya mengikuti kuota akun masing-masing.

Model GLM dipilih di Pengaturan > AI. Nama lain bisa ditulis sebagai `ai_model` di berkas pengaturan.

## Apa yang dikirim

Teks yang dipilih dan perintahnya dikirim ke layanan yang dipilih, hanya saat perintah dijalankan.

Dengan **Sembunyikan password** menyala (bawaan), bagian ini diganti penanda seperti `[[R1]]` sebelum dikirim dan dikembalikan di hasilnya:

- semua kolom setelah email atau nama akun, misalnya `email|password|paket`
- nilai setelah kata seperti `password:`, `pin:`, `token:`, `api key:`
- isi kolom yang mencampur huruf dan angka
- kode atau key yang berdiri sendiri di satu baris (10 karakter ke atas, huruf dan angka)

Email, nama akun, dan catatan status tetap terkirim. Pengenalannya tidak sempurna, jadi jangan mengandalkannya untuk data yang sangat rahasia. Karena kolom paket ikut tersembunyi, perintah seperti "kelompokkan menurut paket" butuh pilihan ini dimatikan.

## Key

Key GLM disimpan di `ai.dat`, dikunci dengan DPAPI untuk akun Windows yang sedang dipakai, dan tidak ikut sinkron.

## Batas

Sekali kirim sekitar 48 KB teks. AI bisa salah, jadi periksa hasilnya sebelum mengganti teks.
