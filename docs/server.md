# Server sendiri

Folder [`share/`](../share) berisi satu Cloudflare Worker untuk dua hal: sinkron akun dan tautan berbagi. Paket gratis Cloudflare cukup untuk pemakaian kecil.

## Pasang

Perlu Node.js dan akun Cloudflare. Di folder `share/`:

```powershell
npx wrangler login
npx wrangler d1 create rustypad
```

1. Ganti `database_id` di `wrangler.jsonc` dengan id dari perintah terakhir.
2. Buat teks acak yang panjang untuk token unggah, lalu simpan di `.dev.vars` sebagai `UPLOAD_TOKEN=...`. Berkas ini sudah diabaikan git.
3. Pasang tabel, token, dan Worker-nya:

```powershell
npx wrangler d1 migrations apply rustypad --remote
npx wrangler secret put UPLOAD_TOKEN
npx wrangler deploy
```

Semua alamatnya berada di bawah `/t`.

## Sambungkan aplikasi

- **Berbagi:** `powershell -File share/hubungkan.ps1 -Address https://<alamat-worker>/t`. Hanya pemegang token yang bisa membuat tautan; membukanya tidak perlu apa-apa.
- **Sinkron:** ganti `ADDRESS` di `crates/rustypad/src/sync.rs`, lalu build ulang.

## Tes

Jalankan server lokal dulu di `share/`:

```powershell
npx wrangler d1 migrations apply rustypad --local
npx wrangler dev
```

Lalu dari folder utama, di terminal lain:

```powershell
$env:RUSTYPAD_SYNC_TEST = 'http://127.0.0.1:8787/t'; cargo test -p rustypad two_computers -- --ignored
```
