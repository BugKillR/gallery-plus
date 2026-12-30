# Makes dist\GalleryPlusSetup.exe, one file with everything the app needs.
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

# Without this, the program would tell everybody the name of the folder, and so of the user, it was made in.
$packages = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
$private = "target.x86_64-pc-windows-msvc.rustflags=['--remap-path-prefix=$packages=cargo', '--remap-path-prefix=$PSScriptRoot=gallery-plus']"
function Invoke-Cargo { & cargo --config $private @args; if ($LASTEXITCODE -ne 0) { throw "cargo $args failed" } }

Invoke-Cargo build --release --locked -p gallery-plus -p gallery-plus-setup

# What is installed, in a folder of its own.
$files = Join-Path $PSScriptRoot 'target\files'
if (Test-Path $files) { Remove-Item $files -Recurse }
New-Item $files -ItemType Directory | Out-Null
Copy-Item target\release\GalleryPlus.exe, target\release\Uninstall.exe, models\*.onnx, THIRD-PARTY.txt $files
Copy-Item LICENSE (Join-Path $files 'LICENSE.txt')

$env:GALLERY_FILES = $files
Invoke-Cargo build --release --locked -p gallery-plus-setup --features package --bin GalleryPlusSetup
New-Item dist -ItemType Directory -Force | Out-Null
Copy-Item target\release\GalleryPlusSetup.exe dist

$setup = Get-Item dist\GalleryPlusSetup.exe
'{0}, {1:N1} MB, SHA-256 {2}' -f $setup.FullName, ($setup.Length / 1MB), (Get-FileHash $setup).Hash.ToLower()
