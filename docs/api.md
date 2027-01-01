# API lokal

Sejak 0.5.0, bot dan skrip di PC yang sama bisa membaca dan mengubah tab RustyPad lewat HTTP. Semua isi memakai JSON (UTF-8).

## Menyalakan

1. Buka Pengaturan (Ctrl+,) lalu bagian **API**, dan nyalakan **API lokal**.
2. Salin tokennya, atau baca dari `%APPDATA%\rustypad\api.json`:

```json
{ "alamat": "http://127.0.0.1:47800", "token": "..." }
```

RustyPad harus terbuka selama API dipakai. Setiap permintaan butuh header `Authorization: Bearer <token>`.

## Contoh

PowerShell:

```powershell
$api = Get-Content "$env:APPDATA\rustypad\api.json" | ConvertFrom-Json
$head = @{ Authorization = "Bearer $($api.token)" }
Invoke-RestMethod "$($api.alamat)/tab" -Headers $head
Invoke-RestMethod "$($api.alamat)/akun/Stok/ambil" -Method Post -Headers $head
```

Python:

```python
import json, os, urllib.request

api = json.load(open(os.path.expandvars(r"%APPDATA%\rustypad\api.json"), encoding="utf-8"))

def panggil(metode, alamat, isi=None):
    data = None if isi is None else json.dumps(isi).encode()
    permintaan = urllib.request.Request(api["alamat"] + alamat, data, {"Authorization": "Bearer " + api["token"]}, method=metode)
    return json.load(urllib.request.urlopen(permintaan))

print(panggil("POST", "/alat", {"alat": "urutkan", "teks": "b\na"})["teks"])
```

Node.js:

```js
import { readFileSync } from 'node:fs'

const api = JSON.parse(readFileSync(`${process.env.APPDATA}/rustypad/api.json`, 'utf8'))
const jawaban = await fetch(`${api.alamat}/akun/Stok/ambil`, { method: 'POST', headers: { Authorization: `Bearer ${api.token}` } })
console.log(await jawaban.json())
```

## Alamat

`{tab}` adalah `id` dari `GET /tab`, nama tab (spasi ditulis `%20`), atau `aktif` untuk tab yang sedang dibuka. `id` berubah setiap RustyPad dibuka ulang, jadi untuk bot lebih aman beri nama tabnya.

### Tab

| Permintaan | Isi | Hasil |
|---|---|---|
| `GET /tab` | | Daftar tab |
| `GET /tab/{tab}` | | Satu tab dengan `teks` |
| `POST /tab` | `nama`, `teks`, `tampilkan` (semua opsional) | Tab baru. Tidak pindah ke tab itu kecuali `tampilkan: true` |
| `PUT /tab/{tab}` | `teks` | Ganti seluruh isi |
| `POST /tab/{tab}/tambah` | `teks` | Tambah di baris terakhir |
| `POST /tab/{tab}/alat` | `alat` | Jalankan alat pada seluruh isi |

Perubahan lewat API bisa diurungkan dengan Ctrl+Z dan tidak langsung menyimpan berkasnya, kecuali Simpan otomatis menyala.

### Akun

Untuk tab berisi satu akun per baris, misalnya `email|password`.

| Permintaan | Isi | Hasil |
|---|---|---|
| `GET /akun/{tab}` | | Jumlah `sisa`, `digunakan`, `mati`, `aktif`, `dobel` |
| `POST /akun/{tab}/ambil` | `jumlah` (opsional, 1 sampai 100) | Akun yang belum ditandai, lalu ditandai digunakan |
| `POST /akun/{tab}/tandai` | `email`, `status`: `digunakan`, `mati`, `aktif`, `kosong` | Jumlah baris yang ditandai |

Jawaban `ambil`:

```json
{
  "akun": [{ "baris": 1, "teks": "satu@contoh.com|abc", "email": "satu@contoh.com", "kolom": ["satu@contoh.com", "abc"], "pesan": "Email: satu@contoh.com\nPassword: abc" }],
  "sisa": 24
}
```

Kalau jawaban tidak sampai ke skrip (misalnya koneksi terputus), akunnya tetap sudah ditandai. Cek tabnya sebelum mengulang.

### Alat teks

`POST /alat` dengan `alat` dan `teks` mengolah teks tanpa menyentuh tab. `GET /alat` memberi daftar namanya.

| Kelompok | Nama |
|---|---|
| Urutan | `urutkan`, `urutkan-turun`, `urutkan-kolom`, `balik`, `acak` |
| Baris | `hapus-dobel`, `hapus-kosong`, `hapus-spasi`, `gabungkan`, `nomori`, `hitung` |
| Kolom | `kolom-pertama`, `titik-dua-ke-garis`, `garis-ke-excel`, `excel-ke-garis` |
| Ambil | `ambil-email`, `ambil-tautan`, `ambil-nomor`, `ambil-dobel`, `jumlah-sama` |
| Ubah | `huruf-besar`, `huruf-kecil`, `rapikan-json`, `padatkan-json`, `base64-encode`, `base64-decode`, `url-encode`, `url-decode` |

`urutkan-kolom` butuh `kolom` (mulai dari 1) dan bisa memakai `turun: true`. Baris judul tetap di atas, dan harga seperti `Rp1.500.000` diurutkan sebagai angka.

## Kesalahan

Jawabannya `{ "kesalahan": "..." }` dengan kode: 400 isi salah, 401 token salah, 403 dari halaman web, 404 tidak ada, 409 nama tab kembar, 413 lebih dari 10 MB, 422 tidak bisa diolah, 423 tab dikunci, 503 RustyPad sibuk.

## Keamanan

- Mati sampai dinyalakan, dan hanya mendengarkan di `127.0.0.1`. PC lain tidak bisa menjangkaunya.
- Halaman web ditolak, walaupun tahu tokennya.
- Yang punya token bisa membaca semua tab, termasuk saat mode sensor aktif. Ganti token di Pengaturan kalau pernah terlihat orang lain.
- Setelan API tidak ikut sinkron ke PC lain.
- Kalau port 47800 terpakai, ganti `api_port` di `settings.toml`.
