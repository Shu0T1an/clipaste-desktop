#Requires -Version 5.1
<#
.SYNOPSIS
    Local end-to-end test for the Clipaste auto-updater (no GitHub release needed).

.DESCRIPTION
    Builds a "current" (0.1.0) and a "new" (0.2.0) signed NSIS bundle from the
    working tree, serves a local latest.json, installs the current build into an
    isolated folder, and drives the real settings window over the WebView2
    DevTools protocol:

        check for update -> download -> install -> installer restarts the app

    It asserts the installed executable reports the new version and, when the
    restarted app exposes DevTools, that the settings window shows it too.

    WINDOWS VISIBILITY: this test is NOT headless. The in-app updater uses the
    NSIS passive mode required by the product spec, so a small installer window
    appears, and the restarted Clipaste starts with its panel. Run it only on an
    interactive desktop with the owner's permission (about 2-3 minutes).

    A silent install of the same signed package (`/S /NS`) is NOT a substitute:
    it proves the installer applies, not the in-app flow.

.PARAMETER TamperSignature
    Flip one character in latest.json's signature first. The app must reject the
    package with the Chinese "签名校验失败" error, stay running, and launch no
    installer.

.PARAMETER KeepInstall
    Do not uninstall the isolated test installation at the end (for debugging).

.EXAMPLE
    $env:TAURI_SIGNING_PRIVATE_KEY = 'C:\keys\clipaste-updater.key'
    powershell -NoProfile -ExecutionPolicy Bypass -File ./tests/updater/run-local-update-e2e.ps1

.EXAMPLE
    powershell -NoProfile -ExecutionPolicy Bypass -File ./tests/updater/run-local-update-e2e.ps1 -TamperSignature
#>
[CmdletBinding()]
param(
    [int]$Port = 18765,
    [string]$WorkDir = (Join-Path $env:TEMP 'clipaste-update-e2e'),
    [string]$CurrentVersion = '0.1.0',
    [string]$NewVersion = '0.2.0',
    [switch]$TamperSignature,
    [switch]$KeepInstall
)

$ErrorActionPreference = 'Stop'

$repo = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$configPath = Join-Path $repo 'src-tauri\tauri.conf.json'
$configBackup = Join-Path $WorkDir 'tauri.conf.json.original'
$installDir = Join-Path $WorkDir 'app'
$serveDir = Join-Path $WorkDir 'serve'
$serverProcess = $null
$appProcess = $null

if (-not $env:TAURI_SIGNING_PRIVATE_KEY) {
    throw 'Set TAURI_SIGNING_PRIVATE_KEY (path to the minisign private key) before running this test.'
}
if ($WorkDir -match '\s') {
    throw "WorkDir must not contain spaces (NSIS /D and argument forwarding): $WorkDir"
}

function Write-ConfigVersion([string]$version) {
    $text = [System.IO.File]::ReadAllText($configPath)
    $updated = [regex]::Replace($text, '"version":\s*"[^"]+"', '"version": "' + $version + '"', 1)
    [System.IO.File]::WriteAllText($configPath, $updated, (New-Object System.Text.UTF8Encoding($false)))
}

function Build-NsisBundle([string]$version, [string]$destination) {
    Write-ConfigVersion $version
    Push-Location $repo
    try {
        & npm run tauri build -- --debug --bundles nsis | Out-Host
        if ($LASTEXITCODE -ne 0) {
            throw "npm run tauri build failed for version $version"
        }
    }
    finally {
        Pop-Location
    }
    $installer = Join-Path $repo "src-tauri\target\debug\bundle\nsis\Clipaste_${version}_x64-setup.exe"
    if (-not (Test-Path $installer)) {
        throw "expected installer not found: $installer"
    }
    if (-not (Test-Path "$installer.sig")) {
        throw "expected updater signature not found: $installer.sig"
    }
    Copy-Item $installer $destination -Force
    Copy-Item "$installer.sig" "$destination.sig" -Force
    return $destination
}

function Stop-TestApp {
    Get-Process -Name 'clipaste-desktop' -ErrorAction SilentlyContinue | ForEach-Object {
        if ($_.Path -and $_.Path.StartsWith($installDir, [System.StringComparison]::OrdinalIgnoreCase)) {
            Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue
        }
    }
    Start-Sleep -Milliseconds 800
}

function Get-CdpPort([int]$appPid, [int]$timeoutSeconds = 40) {
    $deadline = (Get-Date).AddSeconds($timeoutSeconds)
    while ((Get-Date) -lt $deadline) {
        $line = Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" -ErrorAction SilentlyContinue |
            Where-Object { $_.CommandLine -match "--mojo-named-platform-channel-pipe=$appPid\." } |
            Select-Object -First 1 -ExpandProperty CommandLine
        if ($line -and ($line -match '--remote-debugging-port=(\d+)')) {
            return [int]$Matches[1]
        }
        Start-Sleep -Milliseconds 500
    }
    return 0
}

function Wait-InstalledVersion([string]$expected, [int]$timeoutSeconds = 180) {
    $exe = Join-Path $installDir 'clipaste-desktop.exe'
    $deadline = (Get-Date).AddSeconds($timeoutSeconds)
    while ((Get-Date) -lt $deadline) {
        if (Test-Path $exe) {
            $version = (Get-Item $exe).VersionInfo.ProductVersion
            if ($version -eq $expected) { return $version }
        }
        Start-Sleep -Seconds 2
    }
    return $null
}

New-Item -ItemType Directory -Force -Path $WorkDir, $serveDir | Out-Null
Copy-Item $configPath $configBackup -Force

try {
    # 1. Build both versions from the same tree; the config version is restored
    #    in the finally block.
    Write-Host "[e2e] building signed $CurrentVersion installer..."
    $oldInstaller = Build-NsisBundle $CurrentVersion (Join-Path $WorkDir "Clipaste_${CurrentVersion}_x64-setup.exe")
    Write-Host "[e2e] building signed $NewVersion installer..."
    $newInstaller = Build-NsisBundle $NewVersion (Join-Path $WorkDir "Clipaste_${NewVersion}_x64-setup.exe")

    # 2. Serve the new package plus its manifest from 127.0.0.1 only.
    Copy-Item $newInstaller (Join-Path $serveDir (Split-Path $newInstaller -Leaf)) -Force
    Copy-Item "$newInstaller.sig" (Join-Path $serveDir ((Split-Path $newInstaller -Leaf) + '.sig')) -Force
    $downloadUrl = "http://127.0.0.1:$Port/$((Split-Path $newInstaller -Leaf))"
    & node (Join-Path $repo 'scripts/generate-latest-json.mjs') `
        --bundle $newInstaller `
        --signature "$newInstaller.sig" `
        --version $NewVersion `
        --repo 'Shu0T1an/clipaste-desktop' `
        --download-url $downloadUrl `
        --out (Join-Path $serveDir 'latest.json')
    if ($LASTEXITCODE -ne 0) { throw 'generate-latest-json.mjs failed' }

    if ($TamperSignature) {
        $manifestPath = Join-Path $serveDir 'latest.json'
        $manifest = Get-Content $manifestPath -Raw | ConvertFrom-Json
        $signature = $manifest.platforms.'windows-x86_64'.signature
        $index = [int]($signature.Length / 2)
        $replacement = if ($signature[$index] -ne 'A') { 'A' } else { 'B' }
        $manifest.platforms.'windows-x86_64'.signature =
            $signature.Substring(0, $index) + $replacement + $signature.Substring($index + 1)
        [System.IO.File]::WriteAllText(
            $manifestPath,
            ($manifest | ConvertTo-Json -Depth 6),
            (New-Object System.Text.UTF8Encoding($false))
        )
        Write-Host '[e2e] signature in latest.json has been tampered with on purpose'
    }

    $serverProcess = Start-Process -FilePath (Get-Command node).Source `
        -ArgumentList @((Join-Path $repo 'tests\updater\serve-static.mjs'), $serveDir, $Port) `
        -PassThru -WindowStyle Hidden
    $ready = $false
    for ($i = 0; $i -lt 30 -and -not $ready; $i++) {
        Start-Sleep -Milliseconds 500
        try {
            $null = Invoke-WebRequest -UseBasicParsing "http://127.0.0.1:$Port/latest.json" -TimeoutSec 2
            $ready = $true
        }
        catch { }
    }
    if (-not $ready) { throw "latest.json server did not start on port $Port" }

    # 3. Silent install of the current build into an isolated folder (no UI).
    if (Test-Path $installDir) {
        $uninstaller = Join-Path $installDir 'uninstall.exe'
        if (Test-Path $uninstaller) {
            Start-Process -FilePath $uninstaller -ArgumentList '/S' -Wait
            Start-Sleep -Seconds 2
        }
        Remove-Item -Recurse -Force $installDir -ErrorAction SilentlyContinue
    }
    Write-Host "[e2e] installing $CurrentVersion silently into $installDir"
    Start-Process -FilePath $oldInstaller -ArgumentList @('/S', '/NS', "/D=$installDir") -Wait

    $installedVersion = (Get-Item (Join-Path $installDir 'clipaste-desktop.exe')).VersionInfo.ProductVersion
    if ($installedVersion -ne $CurrentVersion) {
        throw "installed build reports $installedVersion, expected $CurrentVersion"
    }

    # 4. Start the old build against the local manifest.
    $env:LOCALAPPDATA = Join-Path $WorkDir 'localappdata'
    $env:CLIPASTE_UPDATER_ENDPOINT = "http://127.0.0.1:$Port/latest.json"
    $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--remote-debugging-port=0'
    # Redirect stderr so the silent startup check leaves its one-line reason
    # even though the app is a windowed executable.
    $appProcess = Start-Process -FilePath (Join-Path $installDir 'clipaste-desktop.exe') -PassThru `
        -RedirectStandardError (Join-Path $WorkDir 'app-stderr.log')
    $cdpPort = Get-CdpPort $appProcess.Id
    if (-not $cdpPort) { throw 'WebView2 DevTools port was not discovered; cannot drive the settings window' }
    Write-Host "[e2e] old build pid $($appProcess.Id), DevTools on 127.0.0.1:$cdpPort"

    # 5. Drive 关于 → 检查更新 → 下载并安装.
    $screenPrefix = Join-Path $WorkDir 'updater'
    $driver = Join-Path $repo 'tests\updater\drive-updater-e2e.mjs'
    if ($TamperSignature) {
        & node $driver --port $cdpPort --current-version $CurrentVersion --expect-version $NewVersion --expect-signature-error --screenshot $screenPrefix
        if ($LASTEXITCODE -ne 0) { throw 'tampered signature was NOT rejected with the expected Chinese error' }
        if (Get-Process -Name 'clipaste-desktop' -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$installDir*" }) {
            Write-Host '[e2e] PASS: tampered signature rejected, app still running, no installer launched'
        }
        else {
            throw 'app exited after a tampered signature; it must stay running'
        }
    }
    else {
        & node $driver --port $cdpPort --current-version $CurrentVersion --expect-version $NewVersion --screenshot $screenPrefix
        if ($LASTEXITCODE -ne 0) { throw 'in-app update flow did not reach a successful install' }

        $newInstalled = Wait-InstalledVersion $NewVersion
        if (-not $newInstalled) {
            throw "installed executable never reached version $NewVersion (passive installer may still be running)"
        }
        Write-Host "[e2e] $(Get-Date -Format o) installed executable now reports $newInstalled"

        # The installer restarts Clipaste; read the version back from the UI.
        $restarted = $null
        for ($i = 0; $i -lt 60 -and -not $restarted; $i++) {
            Start-Sleep -Seconds 1
            $restarted = Get-Process -Name 'clipaste-desktop' -ErrorAction SilentlyContinue |
                Where-Object { $_.Path -like "$installDir*" } |
                Select-Object -First 1
        }
        if ($restarted) {
            Write-Host "[e2e] $(Get-Date -Format o) installer restarted Clipaste (pid $($restarted.Id))"
            $restartedPort = Get-CdpPort $restarted.Id
            if ($restartedPort) {
                & node $driver --port $restartedPort --current-version $NewVersion --expect-version $NewVersion --read-only
                if ($LASTEXITCODE -ne 0) { throw 'restarted app does not display the new version in settings' }
                Write-Host "[e2e] PASS: restarted app shows v$NewVersion in 设置 → 关于 → 更新"
            }
            else {
                Write-Host '[e2e] WARN: restarted app did not expose DevTools; version was verified from the exe metadata only'
            }
        }
        else {
            Write-Host '[e2e] WARN: installer did not restart the app; version was verified from the exe metadata only'
        }
    }
}
finally {
    Stop-TestApp
    if ($serverProcess -and -not $serverProcess.HasExited) {
        Stop-Process -Id $serverProcess.Id -Force -ErrorAction SilentlyContinue
    }
    if (-not $KeepInstall) {
        $uninstaller = Join-Path $installDir 'uninstall.exe'
        if (Test-Path $uninstaller) {
            Start-Process -FilePath $uninstaller -ArgumentList '/S' -Wait -ErrorAction SilentlyContinue
        }
        Start-Sleep -Seconds 1
        Remove-Item -Recurse -Force $installDir -ErrorAction SilentlyContinue
        foreach ($shortcut in @(
            (Join-Path $env:USERPROFILE 'Desktop\Clipaste.lnk'),
            (Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\Clipaste.lnk')
        )) {
            if (Test-Path $shortcut) {
                $target = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut).TargetPath
                if ($target -like "$installDir*") { Remove-Item $shortcut -Force -ErrorAction SilentlyContinue }
            }
        }
    }
    if (Test-Path $configBackup) {
        Copy-Item $configBackup $configPath -Force
    }
    Write-Host '[e2e] cleanup done; tauri.conf.json version restored'
}
