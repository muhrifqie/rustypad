# Perintah AI

Sejak 0.6.0. Pilih teks (atau tidak memilih apa pun untuk seluruh isi tab), tekan **Ctrl+I**, tulis perintahnya, lalu Enter. Hasilnya tampil dulu. Setelah itu pilih **Ganti teks**, **Ke tab baru**, atau **Salin**. Ctrl+Z mengembalikan teks yang diganti.

## Empat cara memakai

| Cara | Gunanya | Yang dikirim |
|---|---|---|
| Ubah teks | Merapikan, menerjemahkan, mengubah format | Teks dan perintah |
| Tanya | Menjawab pertanyaan tentang teks tanpa mengubahnya. Pertanyaan berikutnya menyambung yang tadi | Teks dan pertanyaan |
| Alat lokal | AI memilih alat, RustyPad menjalankannya di PC ini. Cocok untuk daftar panjang dan data rahasia | Perintah, jumlah baris dan kolom, judul kolom, dan apakah ada tanda status. Isi teks tidak dikirim |
| Tulis | Muncul sendiri saat tab masih kosong: AI membuatkan tulisan | Permintaannya |

Alat lokal bisa mengurutkan, membuang baris dobel, menyaring menurut kata, angka, atau status akun, mengambil kolom atau baris, mengganti teks, dan menambah awalan. Langkah yang dipakai ditulis di atas hasil.

- **Perubahan** menandai baris yang hilang dan yang baru. Terbuka sendiri kalau yang berubah cuma sedikit.
- **Lanjutkan dari hasil ini** membuat perintah berikutnya bekerja pada hasil tadi.
- Bintang menyimpan perintah sebagai favorit. Panah atas dan bawah memanggil perintah sebelumnya. Keduanya hanya disimpan di PC ini (`ai-orders.json`).

## Siapa yang mengerjakan

| Pilihan | Yang dibutuhkan |
|---|---|
| GLM | Key dari z.ai, diisi di Pengaturan > AI |
| Claude | Claude Code terpasang dan sudah login (`claude`) |
| Codex | Codex CLI terpasang dan sudah login (`codex`). Belum pernah diuji dengan program aslinya |

Claude dan Codex dikenali otomatis dari PATH dan `~/.local/bin`. Pemakaiannya mengikuti kuota akun masing-masing.

Model GLM dipilih di Pengaturan > AI. Nama lain bisa ditulis sebagai `ai_model` di berkas pengaturan.

## Apa yang dikirim

Semuanya dikirim ke layanan yang dipilih, hanya saat perintah dijalankan. Pada Alat lokal dan Tulis, isi teks tidak ikut.

Dengan **Sembunyikan password** menyala (bawaan), bagian ini diganti penanda seperti `[[R1]]` sebelum dikirim dan dikembalikan di hasilnya:

- semua kolom setelah email atau nama akun, misalnya `email|password|paket`, kecuali baris pertama berisi judul dan judulnya seperti harga, paket, stok, atau tanggal
- nilai setelah kata seperti `password:`, `pin:`, `token:`, `api key:`
- isi kolom yang mencampur huruf dan angka
- kode atau key yang berdiri sendiri di satu baris (10 karakter ke atas, huruf dan angka)

Email, nama akun, dan catatan status tetap terkirim. Pengenalannya tidak sempurna, jadi jangan mengandalkannya untuk data yang sangat rahasia. Supaya AI bisa membaca kolom paket atau harga, tulis judul kolom di baris pertama, atau pakai Alat lokal.

## Key

Key GLM disimpan di `ai.dat`, dikunci dengan DPAPI untuk akun Windows yang sedang dipakai, dan tidak ikut sinkron.

## Batas

Sekali kirim sekitar 48 KB teks. Alat lokal tidak punya batas ini. AI bisa salah, jadi periksa hasilnya sebelum mengganti teks.
