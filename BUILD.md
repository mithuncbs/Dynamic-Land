# Build (Windows x64, PowerShell, in this folder)

    cargo build --release --locked

EXE: target\release\DynamicLand.exe

## Optional: package identity (needed for Windows notifications)
Needs the Windows SDK. Creates your own certificate and package.

    powershell -ExecutionPolicy Bypass -File scripts\make-package.ps1
    cargo build --release --locked --features identity
    Copy-Item target\release\DynamicLand.exe .\DynamicLand-setup.exe
    .\DynamicLand-setup.exe

Setup installs the app and asks for administrator rights to trust your certificate.
Then turn on notification access when Windows or the app asks.
