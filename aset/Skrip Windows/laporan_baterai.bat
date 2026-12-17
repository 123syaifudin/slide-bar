@echo off
title Slide Bar - Laporan kesehatan baterai
echo Membuat laporan kesehatan baterai...
powercfg /batteryreport /output "%USERPROFILE%\Desktop\laporan-baterai.html" >nul
if exist "%USERPROFILE%\Desktop\laporan-baterai.html" (
  echo Laporan tersimpan di Desktop: laporan-baterai.html
  echo Lihat bagian "Battery capacity history":
  echo   DESIGN CAPACITY  = kapasitas baru
  echo   FULL CHARGE CAPACITY = kapasitas sekarang
  start "" "%USERPROFILE%\Desktop\laporan-baterai.html"
) else (
  echo Gagal membuat laporan. Laptop ini mungkin tidak memakai baterai.
)
pause
