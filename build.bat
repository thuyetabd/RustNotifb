@echo off
chcp 65001 >nul
echo === Dang bien dich RustNotifb (.exe cho Windows x64) ===
where cargo >nul 2>&1
if errorlevel 1 (
    echo [LOI] Khong tim thay Rust/Cargo.
    echo Hay cai Rust tu https://rustup.rs/ roi mo lai Terminal va chay build.bat.
    pause
    exit /b 1
)

cargo test
if errorlevel 1 (
    echo [LOI] Unit test that bai.
    pause
    exit /b 1
)

cargo build --release
if errorlevel 1 (
    echo [LOI] Bien dich that bai.
    pause
    exit /b 1
)

echo.
echo === THANH CONG! ===
echo File EXE nam tai: target\release\rustnotifb.exe
echo Copy rustnotifb.exe, config.json va cookies.json vao cung thu muc de chay.
pause
