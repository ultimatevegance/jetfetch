$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")
$env:JETFETCH_VERSION = (Get-Content Cargo.toml | Where-Object { $_ -match '^version = ' } | Select-Object -First 1).Split('"')[1]
$root = Join-Path $env:RUNNER_TEMP 'jetfetch-package'
$env:JETFETCH_STAGE = Join-Path $root JetFetch
New-Item -Path $env:JETFETCH_STAGE -ItemType Directory -Force | Out-Null
New-Item -Path dist -ItemType Directory -Force | Out-Null
Copy-Item target/release/jetfetch.exe "$env:JETFETCH_STAGE/JetFetch.exe"
Copy-Item target/engines $env:JETFETCH_STAGE -Recurse -Force
Copy-Item packaging/*.txt "$env:JETFETCH_STAGE/engines/licenses"
Compress-Archive -Path $env:JETFETCH_STAGE -DestinationPath dist/JetFetch-Windows-x64-Portable.zip -Force
$compiler = Join-Path ${env:ProgramFiles(x86)} "Inno Setup 6/ISCC.exe"
if (-not (Test-Path $compiler)) {
    choco install innosetup --yes --no-progress
    if ($LASTEXITCODE -ne 0) { throw "Inno Setup installation failed" }
}
& $compiler packaging/JetFetch.iss
if ($LASTEXITCODE -ne 0) { throw "Inno Setup packaging failed" }
$installed = Join-Path $env:RUNNER_TEMP 'jetfetch-installed'
$process = Start-Process 'dist/JetFetch-Windows-x64-Setup.exe' -ArgumentList @('/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART',"/DIR=`"$installed`"") -Wait -PassThru
if ($process.ExitCode -ne 0) { throw "Smoke install failed" }
foreach ($name in @('JetFetch.exe','engines/aria2c.exe','engines/ffmpeg.exe','engines/ffprobe.exe')) {
    if ((Get-FileHash "$installed/$name").Hash -ne (Get-FileHash "$env:JETFETCH_STAGE/$name").Hash) { throw $name }
}
python scripts/test_package.py "$installed/JetFetch.exe"
if ($LASTEXITCODE -ne 0) { throw "Installed app test failed" }
# Give the engine time to observe that the test application has exited.
Start-Sleep -Seconds 3
$uninstall = Start-Process "$installed/unins000.exe" -ArgumentList '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART' -Wait -PassThru
if ($uninstall.ExitCode -ne 0 -or (Test-Path "$installed/JetFetch.exe")) { throw "Smoke uninstall failed" }
