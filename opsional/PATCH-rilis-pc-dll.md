# Opsional: hentikan build bila WebView2Loader.dll tidak ada

Berkas ini sengaja ada di luar `.github/workflows` karena workflow tidak saya ubah.
Di `.github/workflows/rilis-pc.yml`, ganti baris yang membuat DLL kosong:

```yaml
          L=$(find PC/src-tauri/target/release -maxdepth 2 -name WebView2Loader.dll | head -n1 || true)
          if [ -n "$L" ]; then cp "$L" dist/WebView2Loader.dll; else echo "WebView2Loader.dll tidak dihasilkan; dibuat berkas kosong agar NSIS tidak gagal"; : > dist/WebView2Loader.dll; fi
```

dengan:

```yaml
          L=$(find PC/src-tauri/target/release -maxdepth 2 -name WebView2Loader.dll | head -n1 || true)
          if [ -z "$L" ]; then echo "::error::WebView2Loader.dll tidak ditemukan, build dihentikan"; exit 1; fi
          cp "$L" dist/WebView2Loader.dll
```

Peringatan: bila build Anda memang tidak menghasilkan DLL itu (linking statis), patch ini akan
menggagalkan build. Karena installer 0.17.0 sudah berjalan baik dengan cara sekarang, pasang
patch ini hanya jika setup.nsi benar-benar memakai DLL tersebut. Cek dulu isi `setup.nsi`.
