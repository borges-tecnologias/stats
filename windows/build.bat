@echo off
chcp 65001 >nul
setlocal EnableDelayedExpansion
cd /d "%~dp0"

where cargo >nul 2>nul
if errorlevel 1 (
  echo O Rust nao esta instalado. Baixe em https://rustup.rs e rode este arquivo de novo.
  pause
  exit /b 1
)

cargo build --release --locked
if errorlevel 1 (
  echo.
  echo A compilacao falhou. Veja a mensagem acima.
  pause
  exit /b 1
)

if not exist "..\dist" mkdir "..\dist"
set N=0
:proximo
set /a N+=1
set NN=0%N%
set NN=!NN:~-2!
if exist "..\dist\Stats-build.!NN!-windows-amd64.exe" goto proximo

copy /y "target\release\stats-overlay.exe" "..\dist\Stats-build.!NN!-windows-amd64.exe" >nul
echo.
echo Pronto: dist\Stats-build.!NN!-windows-amd64.exe
pause
