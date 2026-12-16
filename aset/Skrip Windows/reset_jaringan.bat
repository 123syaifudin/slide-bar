@echo off
title Slide Bar - Perbaiki koneksi internet
net session >nul 2>&1
if %errorlevel% neq 0 (
  echo Skrip ini perlu hak Administrator.
  echo Klik kanan file ini lalu pilih "Run as administrator".
  pause
  goto :eof
)
echo ============================================
echo   Perbaiki koneksi internet
echo ============================================
echo Langkah: hapus cache DNS, perbarui IP, reset Winsock.
echo Koneksi akan terputus sebentar.
echo.
choice /c YT /m "Lanjutkan? (Y = ya, T = tidak)"
if errorlevel 2 goto :eof
ipconfig /flushdns
ipconfig /release >nul
ipconfig /renew >nul
netsh winsock reset
echo.
echo Selesai. Mulai ulang (restart) laptop agar perubahan berlaku penuh.
pause
