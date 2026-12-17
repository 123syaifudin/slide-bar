@echo off
title Slide Bar - Bersihkan file sementara
echo ============================================
echo   Bersihkan file sementara (TEMP) Windows
echo ============================================
echo.
echo Folder yang dibersihkan:
echo   %TEMP%
echo.
echo File yang sedang dipakai aplikasi akan dilewati otomatis.
echo Tutup aplikasi lain dulu agar hasilnya maksimal.
echo.
choice /c YT /m "Lanjutkan? (Y = ya, T = tidak)"
if errorlevel 2 goto :eof
echo.
echo Membersihkan...
del /q /f /s "%TEMP%\*" >nul 2>&1
for /d %%D in ("%TEMP%\*") do rd /s /q "%%D" >nul 2>&1
echo.
echo Selesai. File sementara sudah dibersihkan.
pause
