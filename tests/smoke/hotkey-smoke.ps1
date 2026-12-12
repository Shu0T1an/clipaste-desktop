#Requires -Version 5.1
<#
.SYNOPSIS
    Windows hotkey smoke test for Clipaste, built on qa-toolkit's QaSmoke module.

.DESCRIPTION
    Exercises the real application process:
      1. start Clipaste with an isolated LOCALAPPDATA (optionally seeded from an
         existing profile so the app binds the requested hotkey),
      2. create a WinForms "original window" that acts as the paste target,
      3. send the global hotkey and assert the panel appears, bottom-docked and
         spanning the monitor work area,
      4. press Enter and assert the panel hides and focus returns to the original
         window,
      5. put new text on the clipboard and assert it is persisted in the app's
         SQLite history.

    Output is tri-state: every check prints PASS or FAIL, and the run itself can
    end in SKIP when the environment cannot host the scenario (no executable, no
    interactive desktop, another Clipaste instance holding the single-instance
    mutex, or no profile that binds the requested hotkey). SKIP/FAIL both write
    $OutputDirectory\smoke-result.json plus a transcript.

    The hotkey is read from -Hotkey, then $env:QA_SMOKE_HOTKEY, then the app
    default Ctrl+Shift+V, and the effective chord is always printed. Clipaste
    binds the chord stored in its settings, so a non-default -Hotkey only works
    when the isolated profile can be seeded (-SeedProfileFrom or an existing
    %LOCALAPPDATA%\Clipaste* profile that already stores that chord).

.PARAMETER ExePath
    Path to the built Clipaste executable. Defaults to $env:QA_APP_EXE_PATH.

.PARAMETER OutputDirectory
    Folder for smoke-result.json and the transcript. Defaults to
    $env:QA_SMOKE_ARTIFACTS, then <script folder>\artifacts.

.PARAMETER Hotkey
    Hotkey chord to send, e.g. Ctrl+Shift+V or Ctrl+Shift+F9.

.PARAMETER SeedProfileFrom
    Optional path to an existing Clipaste data directory (the folder that holds
    clipaste.db) used to seed the isolated profile. Needed on machines where
    another paste utility owns Ctrl+Shift+V and Clipaste is configured with a
    different chord.

.PARAMETER TimeoutSeconds
    Timeout for window/clipboard/history waits. Defaults to 25 seconds.

.EXAMPLE
    powershell -NoProfile -ExecutionPolicy Bypass -File ./tests/smoke/hotkey-smoke.ps1

.EXAMPLE
    powershell -NoProfile -ExecutionPolicy Bypass -File ./tests/smoke/hotkey-smoke.ps1 -Hotkey 'Ctrl+Shift+F9' -SeedProfileFrom "$env:LOCALAPPDATA\Clipaste"
#>
[CmdletBinding()]
param(
    [string]$ExePath,

    [string]$OutputDirectory,

    [string]$Hotkey,

    [string]$SeedProfileFrom,

    [int]$TimeoutSeconds = 25
)

$ErrorActionPreference = 'Stop'

$script:Checks = New-Object System.Collections.ArrayList
$script:RepoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../..')).ProviderPath

function Add-Check {
    param(
        [Parameter(Mandatory = $true)]
        [ValidateSet('PASS', 'FAIL', 'SKIP')]
        [string]$State,

        [Parameter(Mandatory = $true)]
        [string]$Name,

        [string]$Detail = ''
    )

    [void]$script:Checks.Add([pscustomobject]@{
            state  = $State
            name   = $Name
            detail = $Detail
        })

    $color = switch ($State) {
        'PASS' { 'Green' }
        'FAIL' { 'Red' }
        default { 'Yellow' }
    }
    $suffix = if ($Detail) { " ($Detail)" } else { '' }
    Write-Host ("{0}  {1}{2}" -f $State, $Name, $suffix) -ForegroundColor $color
}

function Assert-Condition {
    param(
        [Parameter(Mandatory = $true)]
        [bool]$Condition,

        [Parameter(Mandatory = $true)]
        [string]$Name,

        [string]$Detail = ''
    )

    if ($Condition) {
        Add-Check -State 'PASS' -Name $Name -Detail $Detail
        return
    }

    Add-Check -State 'FAIL' -Name $Name -Detail $Detail
    if ($Detail) {
        throw "FAIL  $Name ($Detail)"
    }
    throw "FAIL  $Name"
}

function Write-Section {
    param([Parameter(Mandatory = $true)][string]$Name)
    Write-Host ''
    Write-Host "--- $Name" -ForegroundColor Cyan
}

function Wait-Until {
    param(
        [Parameter(Mandatory = $true)][scriptblock]$Condition,
        [int]$TimeoutSeconds = 10,
        [int]$PollMilliseconds = 150
    )

    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while ((Get-Date) -lt $deadline) {
        if (& $Condition) { return $true }
        Start-Sleep -Milliseconds $PollMilliseconds
    }
    return [bool](& $Condition)
}

# --- Win32 helpers the QaSmoke module does not expose (PID-scoped window lookup) ---
$script:ClipasteSmokeNativeSource = @'
using System;
using System.Runtime.InteropServices;
using System.Text;

namespace ClipasteSmoke
{
    public static class Native
    {
        public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);

        [DllImport("user32.dll")]
        public static extern bool EnumWindows(EnumWindowsProc lpEnumFunc, IntPtr lParam);

        [DllImport("user32.dll")]
        public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint lpdwProcessId);

        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        public static extern int GetWindowTextW(IntPtr hWnd, StringBuilder lpString, int nMaxCount);

        [DllImport("user32.dll")]
        public static extern bool IsWindow(IntPtr hWnd);

        [DllImport("user32.dll")]
        public static extern bool IsWindowVisible(IntPtr hWnd);

        [DllImport("user32.dll")]
        public static extern bool SetProcessDPIAware();

        [DllImport("user32.dll")]
        public static extern uint GetClipboardSequenceNumber();

        [DllImport("user32.dll")]
        public static extern IntPtr GetForegroundWindow();

        [DllImport("user32.dll")]
        public static extern bool SetForegroundWindow(IntPtr hWnd);

        [DllImport("user32.dll")]
        public static extern bool BringWindowToTop(IntPtr hWnd);

        [DllImport("user32.dll")]
        public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);

        [DllImport("user32.dll")]
        public static extern bool AttachThreadInput(uint idAttach, uint idAttachTo, bool fAttach);

        [DllImport("kernel32.dll")]
        public static extern uint GetCurrentThreadId();

        /// <summary>Best-effort activation, matching what a user click does.</summary>
        public static bool Activate(IntPtr hWnd)
        {
            if (hWnd == IntPtr.Zero) return false;

            IntPtr foreground = GetForegroundWindow();
            uint foregroundProcessId = 0;
            uint foregroundThread = GetWindowThreadProcessId(foreground, out foregroundProcessId);
            uint currentThread = GetCurrentThreadId();
            bool attached = false;
            if (foregroundThread != 0 && foregroundThread != currentThread)
            {
                attached = AttachThreadInput(foregroundThread, currentThread, true);
            }
            try
            {
                ShowWindow(hWnd, 9 /* SW_RESTORE */);
                BringWindowToTop(hWnd);
                return SetForegroundWindow(hWnd);
            }
            finally
            {
                if (attached) AttachThreadInput(foregroundThread, currentThread, false);
            }
        }

        /// <summary>All processes that own a top-level window with exactly this title.</summary>
        public static int[] FindWindowProcessIdsByTitle(string title)
        {
            System.Collections.Generic.List<int> pids = new System.Collections.Generic.List<int>();
            EnumWindows(delegate(IntPtr hWnd, IntPtr lParam)
            {
                StringBuilder builder = new StringBuilder(512);
                GetWindowTextW(hWnd, builder, builder.Capacity);
                if (builder.ToString() == title)
                {
                    uint pid;
                    GetWindowThreadProcessId(hWnd, out pid);
                    int value = (int)pid;
                    if (!pids.Contains(value)) pids.Add(value);
                }
                return true;
            }, IntPtr.Zero);
            return pids.ToArray();
        }

        /// <summary>Finds a top-level window of one process by exact title. EnumWindows is
        /// used instead of FindWindowW because a second Clipaste instance (or the
        /// developer's running app) may own the same title.
        /// </summary>
        public static IntPtr FindTopLevelWindow(int processId, string title)
        {
            IntPtr found = IntPtr.Zero;
            EnumWindows(delegate(IntPtr hWnd, IntPtr lParam)
            {
                uint pid;
                GetWindowThreadProcessId(hWnd, out pid);
                if (pid != (uint)processId) return true;

                StringBuilder builder = new StringBuilder(512);
                GetWindowTextW(hWnd, builder, builder.Capacity);
                string current = builder.ToString();
                if (string.IsNullOrEmpty(title) || current == title)
                {
                    found = hWnd;
                    return false;
                }
                return true;
            }, IntPtr.Zero);
            return found;
        }
    }
}
'@

function Initialize-SmokeNative {
    if (-not ('ClipasteSmoke.Native' -as [type])) {
        Add-Type -TypeDefinition $script:ClipasteSmokeNativeSource -Language CSharp
    }
    # Keep GetWindowRect and WinForms work-area coordinates in the same space.
    try { [void][ClipasteSmoke.Native]::SetProcessDPIAware() } catch { }
}

function Get-AppWindowHandle {
    param(
        [Parameter(Mandatory = $true)][int]$ProcessId,
        [string]$Title = 'Clipaste',
        [int]$TimeoutSeconds = 15
    )

    Initialize-SmokeNative
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    do {
        $handle = [ClipasteSmoke.Native]::FindTopLevelWindow($ProcessId, $Title)
        if ($handle -ne [IntPtr]::Zero) { return $handle }
        Start-Sleep -Milliseconds 100
    } while ((Get-Date) -lt $deadline)
    return [IntPtr]::Zero
}

function Test-WindowVisibleByHandle {
    param([Parameter(Mandatory = $true)][IntPtr]$Handle)
    Initialize-SmokeNative
    if ($Handle -eq [IntPtr]::Zero) { return $false }
    if (-not [ClipasteSmoke.Native]::IsWindow($Handle)) { return $false }
    return [ClipasteSmoke.Native]::IsWindowVisible($Handle)
}

function Wait-QuietClipboard {
    <#
      Waits until nothing else changes the clipboard for a short window.
      Other clipboard tools on the machine would otherwise overwrite the smoke
      payload before the application under test can read it.
    #>
    param(
        [int]$QuietMilliseconds = 2000,
        [int]$TimeoutSeconds = 10
    )

    Initialize-SmokeNative
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while ((Get-Date) -lt $deadline) {
        $first = [ClipasteSmoke.Native]::GetClipboardSequenceNumber()
        $quietDeadline = (Get-Date).AddMilliseconds($QuietMilliseconds)
        $changed = $false
        while ((Get-Date) -lt $quietDeadline) {
            Start-Sleep -Milliseconds 100
            if ([ClipasteSmoke.Native]::GetClipboardSequenceNumber() -ne $first) {
                $changed = $true
                break
            }
        }
        if (-not $changed) { return $true }
    }
    return $false
}

function Read-FileShared {
    param([Parameter(Mandatory = $true)][string]$Path)

    $stream = $null
    try {
        $share = [System.IO.FileShare]::ReadWrite -bor [System.IO.FileShare]::Delete
        $stream = New-Object System.IO.FileStream($Path, [System.IO.FileMode]::Open, [System.IO.FileAccess]::Read, $share)
        $length = [int]$stream.Length
        if ($length -le 0) { return , ([byte[]]@()) }
        $buffer = New-Object byte[] $length
        $offset = 0
        while ($offset -lt $length) {
            $read = $stream.Read($buffer, $offset, $length - $offset)
            if ($read -le 0) { break }
            $offset += $read
        }
        if ($offset -eq $length) { return , $buffer }
        return , ([byte[]]$buffer[0..($offset - 1)])
    }
    catch {
        return $null
    }
    finally {
        if ($stream) { $stream.Dispose() }
    }
}

function Find-ByteSequence {
    param(
        [byte[]]$Haystack,
        [byte[]]$Needle
    )

    if ($null -eq $Haystack -or $null -eq $Needle) { return $false }
    if ($Haystack.Length -eq 0 -or $Needle.Length -eq 0) { return $false }

    $limit = $Haystack.Length - $Needle.Length
    for ($i = 0; $i -le $limit; $i++) {
        if ($Haystack[$i] -ne $Needle[0]) { continue }
        $matched = $true
        for ($j = 1; $j -lt $Needle.Length; $j++) {
            if ($Haystack[$i + $j] -ne $Needle[$j]) {
                $matched = $false
                break
            }
        }
        if ($matched) { return $true }
    }
    return $false
}

function Test-FileContainsText {
    param(
        [Parameter(Mandatory = $true)][string]$Path,
        [Parameter(Mandatory = $true)][string]$Text
    )

    if (-not (Test-Path -LiteralPath $Path)) { return $false }
    $bytes = Read-FileShared -Path $Path
    if ($null -eq $bytes) { return $false }
    $needle = [System.Text.Encoding]::UTF8.GetBytes($Text)
    return (Find-ByteSequence -Haystack $bytes -Needle $needle)
}

function Test-ProfileStoresHotkey {
    <#
      True when a Clipaste data directory already stores exactly this hotkey in
      its serialized app_settings row. Lets the script prove up front that the
      app under test will bind -Hotkey.
    #>
    param(
        [Parameter(Mandatory = $true)][string]$DataDir,
        [Parameter(Mandatory = $true)][string]$Hotkey
    )

    $needle = '"hotkey":"' + $Hotkey + '"'
    foreach ($name in @('clipaste.db', 'clipaste.db-wal')) {
        if (Test-FileContainsText -Path (Join-Path $DataDir $name) -Text $needle) { return $true }
    }
    return $false
}

function Test-ProfileHasSettings {
    param([Parameter(Mandatory = $true)][string]$DataDir)
    foreach ($name in @('clipaste.db', 'clipaste.db-wal')) {
        if (Test-FileContainsText -Path (Join-Path $DataDir $name) -Text '"hotkey":"') { return $true }
    }
    return $false
}

function Test-ProfileEnablesAutostart {
    param([Parameter(Mandatory = $true)][string]$DataDir)
    foreach ($name in @('clipaste.db', 'clipaste.db-wal')) {
        if (Test-FileContainsText -Path (Join-Path $DataDir $name) -Text '"launchAtLogin":true') { return $true }
    }
    return $false
}

function Copy-ProfileSeed {
    param(
        [Parameter(Mandatory = $true)][string]$SourceDataDir,
        [Parameter(Mandatory = $true)][string]$TargetDataDir
    )

    New-Item -ItemType Directory -Path $TargetDataDir -Force | Out-Null
    foreach ($name in @('clipaste.db', 'clipaste.db-wal')) {
        $from = Join-Path $SourceDataDir $name
        if (Test-Path -LiteralPath $from) {
            Copy-Item -LiteralPath $from -Destination (Join-Path $TargetDataDir $name) -Force
        }
    }
}

function Resolve-SeedProfile {
    <#
      Returns the data directory to seed the isolated profile from, or $null when
      a fresh profile is enough (fresh profiles use the built-in default hotkey).
    #>
    param(
        [Parameter(Mandatory = $true)][string]$Hotkey,
        [string]$ExplicitSeed
    )

    if ($ExplicitSeed) {
        $resolved = (Resolve-Path -LiteralPath $ExplicitSeed -ErrorAction SilentlyContinue)
        if (-not $resolved) { return [pscustomobject]@{ Path = $null; Reason = "SeedProfileFrom not found: $ExplicitSeed" } }
        $path = $resolved.ProviderPath
        if (Test-ProfileStoresHotkey -DataDir $path -Hotkey $Hotkey) {
            return [pscustomobject]@{ Path = $path; Reason = $null }
        }
        # A profile without any stored setting falls back to the built-in default.
        if ($Hotkey -eq 'Ctrl+Shift+V' -and -not (Test-ProfileHasSettings -DataDir $path)) {
            return [pscustomobject]@{ Path = $path; Reason = $null }
        }
        return [pscustomobject]@{ Path = $null; Reason = "SeedProfileFrom '$path' does not store hotkey '$Hotkey' in app_settings" }
    }

    if ($Hotkey -eq 'Ctrl+Shift+V') {
        # Built-in default: a fresh isolated profile binds it without seeding.
        return [pscustomobject]@{ Path = $null; Reason = $null }
    }

    $candidates = @()
    if ($env:LOCALAPPDATA) {
        foreach ($name in @('Clipaste', 'ClipasteDesktop', 'ClipasteWindows')) {
            $candidates += (Join-Path $env:LOCALAPPDATA $name)
        }
    }
    foreach ($candidate in $candidates) {
        if (Test-ProfileStoresHotkey -DataDir $candidate -Hotkey $Hotkey) {
            return [pscustomobject]@{ Path = $candidate; Reason = $null }
        }
    }

    return [pscustomobject]@{
        Path   = $null
        Reason = "no Clipaste profile stores hotkey '$Hotkey'; the app binds the hotkey from its settings, so pass -SeedProfileFrom <data dir> or use the default chord"
    }
}

# --- Result bookkeeping -------------------------------------------------------
if (-not $OutputDirectory) {
    if ($env:QA_SMOKE_ARTIFACTS) { $OutputDirectory = $env:QA_SMOKE_ARTIFACTS }
    else { $OutputDirectory = Join-Path $PSScriptRoot 'artifacts' }
}
if (-not (Test-Path -LiteralPath $OutputDirectory)) {
    New-Item -ItemType Directory -Path $OutputDirectory -Force | Out-Null
}
$OutputDirectory = (Resolve-Path -LiteralPath $OutputDirectory).ProviderPath
$resultPath = Join-Path $OutputDirectory 'smoke-result.json'
$transcriptPath = Join-Path $OutputDirectory 'smoke-transcript.txt'

function Write-SmokeResult {
    param(
        [Parameter(Mandatory = $true)][string]$Status,
        [string]$Reason,
        [hashtable]$Extra = @{}
    )

    $result = [pscustomobject]@{
        status         = $Status
        reason         = $Reason
        hotkey         = $Hotkey
        checks         = @($script:Checks)
        powershell     = $PSVersionTable.PSVersion.ToString()
        os             = [System.Environment]::OSVersion.VersionString
        userInteractive = [System.Environment]::UserInteractive
        exePath        = $script:ResolvedExe
        appId          = $script:AppId
        localAppData   = $script:IsolatedLocalAppData
        seededFrom     = $script:SeededFrom
        panelTitle     = $script:PanelTitle
        panelRect      = $script:PanelRect
        workArea       = $script:WorkArea
        finishedAt     = (Get-Date).ToString('o')
    }

    foreach ($key in $Extra.Keys) {
        $result | Add-Member -NotePropertyName $key -NotePropertyValue $Extra[$key] -Force
    }

    $result | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $resultPath -Encoding UTF8
    Write-Host ''
    Write-Host "      result: $resultPath" -ForegroundColor DarkGray
}

# --- Effective hotkey ---------------------------------------------------------
if (-not $Hotkey) {
    if ($env:QA_SMOKE_HOTKEY) { $Hotkey = $env:QA_SMOKE_HOTKEY }
    else { $Hotkey = 'Ctrl+Shift+V' }
}

$script:ResolvedExe = $null
$script:AppId = $null
$script:IsolatedLocalAppData = $null
$script:SeededFrom = $null
$script:PanelTitle = $null
$script:PanelRect = $null
$script:WorkArea = $null

$transcriptStarted = $false
try {
    Start-Transcript -Path $transcriptPath -Force | Out-Null
    $transcriptStarted = $true
}
catch {
    Write-Warning "Could not start a transcript: $($_.Exception.Message)"
}

$app = $null
$target = $null
$status = 'FAIL'
$reason = $null
$exitCode = 1

try {
    Write-Host "Clipaste Windows hotkey smoke (PowerShell $($PSVersionTable.PSVersion))" -ForegroundColor White
    Write-Host "      hotkey: $Hotkey" -ForegroundColor White
    if ($env:CI) { Write-Host '      CI: true' }

    # 1. Environment: executable + module --------------------------------
    Write-Section 'Environment'

    if (-not $ExePath -and $env:QA_APP_EXE_PATH) { $ExePath = $env:QA_APP_EXE_PATH }
    if (-not $ExePath) {
        Add-Check -State 'SKIP' -Name 'application executable was provided'
        $status = 'SKIP'
        $reason = 'no -ExePath / $env:QA_APP_EXE_PATH provided; build the app and pass the exe path'
        return
    }
    $resolvedExe = (Resolve-Path -LiteralPath $ExePath -ErrorAction SilentlyContinue)
    if (-not $resolvedExe) {
        Add-Check -State 'FAIL' -Name 'application executable exists' -Detail $ExePath
        throw "executable not found: $ExePath"
    }
    $script:ResolvedExe = $resolvedExe.ProviderPath
    Add-Check -State 'PASS' -Name 'application executable exists' -Detail $script:ResolvedExe

    $modulePath = Join-Path $script:RepoRoot 'node_modules/qa-toolkit/smoke/windows/QaSmoke.psm1'
    if (-not (Test-Path -LiteralPath $modulePath)) {
        Add-Check -State 'FAIL' -Name 'qa-toolkit smoke module is installed' -Detail $modulePath
        throw "qa-toolkit smoke module not found: $modulePath (run npm ci)"
    }
    Import-Module $modulePath -Force
    Add-Check -State 'PASS' -Name 'qa-toolkit smoke module imported' -Detail $modulePath

    if (-not [System.Environment]::UserInteractive) {
        Add-Check -State 'SKIP' -Name 'an interactive Windows desktop is available'
        $status = 'SKIP'
        $reason = 'the session is not interactive, so no window/hotkey automation is possible'
        return
    }
    Add-Check -State 'PASS' -Name 'an interactive Windows desktop is available'

    # Another Clipaste instance (any executable name) owns both the single-instance
    # mutex and the shared WebView2 user data folder, so the app under test could not
    # even create its webview.
    Initialize-SmokeNative
    $otherInstancePids = @([ClipasteSmoke.Native]::FindWindowProcessIdsByTitle('Clipaste') | Where-Object { $_ -ne $PID })
    if ($otherInstancePids.Count -gt 0) {
        $detail = ($otherInstancePids | ForEach-Object {
                $proc = Get-Process -Id $_ -ErrorAction SilentlyContinue
                if ($proc) { "$($proc.ProcessName) pid $_" } else { "pid $_" }
            }) -join ', '
        Add-Check -State 'SKIP' -Name 'no other Clipaste instance is running' -Detail $detail
        $status = 'SKIP'
        $reason = "another Clipaste instance is already running ($detail); it owns Local\ClipasteSingleInstanceMutex and the shared WebView2 user data folder, so a second instance cannot start. Stop it and rerun."
        return
    }
    Add-Check -State 'PASS' -Name 'no other Clipaste instance is running'

    $seed = Resolve-SeedProfile -Hotkey $Hotkey -ExplicitSeed $SeedProfileFrom
    if (-not $seed.Path -and $seed.Reason) {
        Add-Check -State 'SKIP' -Name "a Clipaste profile binds the hotkey '$Hotkey'" -Detail $seed.Reason
        $status = 'SKIP'
        $reason = $seed.Reason
        return
    }
    $script:SeededFrom = $seed.Path
    if ($seed.Path) {
        if (Test-ProfileEnablesAutostart -DataDir $seed.Path) {
            Write-Warning "the seeded profile has launchAtLogin=true; the run may register the app under test for autostart"
        }
        Add-Check -State 'PASS' -Name "seed profile stores hotkey '$Hotkey'" -Detail $seed.Path
    }
    else {
        Add-Check -State 'PASS' -Name "fresh isolated profile uses the default hotkey '$Hotkey'"
    }

    # 2. Application under test ------------------------------------------
    Write-Section 'Application under test'

    $profileRoot = Join-Path $OutputDirectory ('localappdata-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
    New-Item -ItemType Directory -Path $profileRoot -Force | Out-Null
    if ($seed.Path) {
        Copy-ProfileSeed -SourceDataDir $seed.Path -TargetDataDir (Join-Path $profileRoot 'Clipaste')
    }

    $app = Start-AppUnderTest -ExePath $script:ResolvedExe -LocalAppDataPath $profileRoot
    $script:AppId = $app.Id
    $script:IsolatedLocalAppData = $app.LocalAppData
    Add-Check -State 'PASS' -Name 'application process started' -Detail "pid $($app.Id), LOCALAPPDATA $($app.LocalAppData)"

    Start-Sleep -Milliseconds 2500
    if ($app.Process.HasExited) {
        $exitCodeOfApp = $app.Process.ExitCode
        Add-Check -State 'FAIL' -Name 'application process stayed alive' -Detail "exit code $exitCodeOfApp"
        throw "the application exited during startup (exit code $exitCodeOfApp); the transcript keeps the panic output"
    }
    Add-Check -State 'PASS' -Name 'application process stayed alive'

    $panelHandle = Get-AppWindowHandle -ProcessId $app.Id -Title 'Clipaste' -TimeoutSeconds $TimeoutSeconds
    if ($panelHandle -eq [IntPtr]::Zero) {
        Add-Check -State 'FAIL' -Name 'panel window was created'
        throw 'the Clipaste panel window never appeared (single instance started, but no matching window was found)'
    }
    $panelRect = Get-WindowRect -Handle $panelHandle
    $script:PanelTitle = $panelRect.Title
    Add-Check -State 'PASS' -Name 'panel window was created' -Detail "'$($panelRect.Title)' (hwnd $panelHandle)"

    if (Test-WindowVisibleByHandle -Handle $panelHandle) {
        # Clipaste shows the panel from setup() on a normal launch.
        Add-Check -State 'PASS' -Name 'panel is shown on startup' -Detail 'the app shows the panel on first launch by design'
    }
    else {
        Add-Check -State 'PASS' -Name 'panel starts hidden'
    }

    # 3. Clipboard capture persists into the SQLite history ---------------
    # Capture a history entry first so the panel has something to paste on a
    # fresh profile.
    Write-Section 'Clipboard capture'

    Assert-Condition -Condition (-not $app.Process.HasExited) -Name 'application is still running before the clipboard check'

    if (-not (Wait-QuietClipboard)) {
        Add-Check -State 'SKIP' -Name 'the clipboard is quiet enough for the capture check' -Detail 'another process keeps writing the clipboard'
        $status = 'SKIP'
        $reason = 'another process is actively changing the clipboard, so the capture assertion cannot be trusted; rerun when the machine is idle'
        return
    }
    Add-Check -State 'PASS' -Name 'the clipboard is quiet enough for the capture check'

    $dataDir = Join-Path $app.LocalAppData 'Clipaste'
    $payload = 'clipaste-smoke-' + [guid]::NewGuid().ToString('N')
    $persisted = $false

    # Other clipboard owners may overwrite the payload right away, so retry the
    # write a few times before declaring the capture broken. The clipboard is
    # left alone for a moment after writing so the application can read it.
    for ($attempt = 1; $attempt -le 3; $attempt++) {
        Set-ClipboardText -Text $payload
        Start-Sleep -Milliseconds 1200

        $persisted = Wait-Until -Condition {
            foreach ($name in @('clipaste.db', 'clipaste.db-wal')) {
                if (Test-FileContainsText -Path (Join-Path $dataDir $name) -Text $payload) { return $true }
            }
            return $false
        } -TimeoutSeconds 8 -PollMilliseconds 500

        if ($persisted) { break }
        $currentClipboard = Get-ClipboardText
        Write-Host "      attempt $attempt : payload not in the history database yet (clipboard: '$currentClipboard', app alive: $(-not $app.Process.HasExited))" -ForegroundColor DarkGray
    }

    Assert-Condition -Condition ([bool]$persisted) -Name 'clipboard payload was stored in the history database' -Detail $dataDir

    # 4. Original window --------------------------------------------------
    Write-Section 'Original window and hotkey'

    $windowSuffix = [guid]::NewGuid().ToString('N').Substring(0, 8)
    $target = New-TargetWindow -Title "Clipaste smoke target $windowSuffix" -Text 'paste here' -Width 460 -Height 220
    if (-not (Wait-WindowVisible -Title $target.Title -TimeoutSeconds $TimeoutSeconds)) {
        Add-Check -State 'FAIL' -Name 'original window became visible'
        throw "target window '$($target.Title)' never became visible"
    }
    Add-Check -State 'PASS' -Name 'original window became visible' -Detail $target.Title

    Initialize-SmokeNative
    [void][ClipasteSmoke.Native]::Activate([IntPtr]$target.Handle)
    if (-not (Wait-Until -Condition { -not (Test-WindowVisibleByHandle -Handle $panelHandle) } -TimeoutSeconds $TimeoutSeconds)) {
        Add-Check -State 'FAIL' -Name 'panel hid when the original window took focus'
        throw 'the panel stayed visible after the original window took focus'
    }
    Add-Check -State 'PASS' -Name 'panel hid when the original window took focus'

    Send-Hotkey -Keys $Hotkey -Handle ([IntPtr]$target.Handle) -RequireForeground
    Add-Check -State 'PASS' -Name "hotkey '$Hotkey' was sent to the original window"

    if (-not (Wait-WindowVisible -Handle $panelHandle -TimeoutSeconds $TimeoutSeconds)) {
        Add-Check -State 'FAIL' -Name "panel appeared after '$Hotkey'" -Detail 'another process may own the chord; pass -Hotkey with a seeded profile'
        throw "panel did not become visible after sending '$Hotkey'"
    }
    Add-Check -State 'PASS' -Name "panel appeared after '$Hotkey'"

    # 5. Panel geometry: bottom-docked and spanning the monitor work area --
    Add-Type -AssemblyName System.Windows.Forms
    $screen = [System.Windows.Forms.Screen]::FromHandle($panelHandle)
    $work = $screen.WorkingArea
    $script:WorkArea = [pscustomobject]@{
        left   = $work.Left
        top    = $work.Top
        right  = $work.Right
        bottom = $work.Bottom
        width  = $work.Width
        height = $work.Height
    }

    $rect = Get-WindowRect -Handle $panelHandle
    $script:PanelRect = [pscustomobject]@{
        left   = $rect.Left
        top    = $rect.Top
        right  = $rect.Right
        bottom = $rect.Bottom
        width  = $rect.Width
        height = $rect.Height
    }
    Write-Host "      panel rect: $($rect.Left),$($rect.Top) $($rect.Width)x$($rect.Height)" -ForegroundColor DarkGray
    Write-Host "      work area:  $($work.Left),$($work.Top) $($work.Width)x$($work.Height)" -ForegroundColor DarkGray

    Assert-Condition -Condition ([bool]$rect.Visible) -Name 'panel is visible'
    Assert-Condition -Condition ([math]::Abs($rect.Bottom - $work.Bottom) -le 4) -Name 'panel is flush with the bottom of the work area' -Detail "bottom $($rect.Bottom) vs $($work.Bottom)"
    Assert-Condition -Condition ([math]::Abs($rect.Left - $work.Left) -le 8) -Name 'panel starts at the left edge of the work area' -Detail "left $($rect.Left) vs $($work.Left)"
    Assert-Condition -Condition ([math]::Abs($rect.Width - $work.Width) -le 8) -Name 'panel spans the work area width' -Detail "width $($rect.Width) vs $($work.Width)"
    Assert-Condition -Condition ($rect.Height -ge 100) -Name 'panel height is plausible' -Detail "$($rect.Height)px"

    # 6. Enter pastes the captured item and closes the panel --------------
    Write-Section 'Enter pastes and restores focus'

    Send-Hotkey -Keys 'Enter' -SkipActivate

    if (-not (Wait-Until -Condition { -not (Test-WindowVisibleByHandle -Handle $panelHandle) } -TimeoutSeconds $TimeoutSeconds)) {
        Add-Check -State 'FAIL' -Name 'panel hid after Enter'
        throw 'panel stayed visible after pressing Enter'
    }
    Add-Check -State 'PASS' -Name 'panel hid after Enter'

    $foreground = $null
    if (-not (Wait-Until -Condition { (Get-ForegroundWindowTitle) -eq $target.Title } -TimeoutSeconds $TimeoutSeconds)) {
        $foreground = Get-ForegroundWindowTitle
        Add-Check -State 'FAIL' -Name 'focus returned to the original window' -Detail "foreground is '$foreground'"
        throw "focus did not return to '$($target.Title)' (foreground: '$foreground')"
    }
    $foreground = Get-ForegroundWindowTitle
    Add-Check -State 'PASS' -Name 'focus returned to the original window' -Detail $foreground

    # 7. Paste round trip: Enter copied the captured item to the clipboard and
    #    sent Ctrl+V to the original window.
    $pasted = Get-ClipboardText
    Assert-Condition -Condition ($pasted -eq $payload) -Name 'pasting put the captured payload on the clipboard' -Detail "clipboard: '$pasted'"

    $status = 'PASS'
    $exitCode = 0
    Write-Host ''
    Write-Host "PASS  hotkey-smoke finished with $($script:Checks.Count) checks (hotkey: $Hotkey)" -ForegroundColor Green
}
catch {
    $message = $_.Exception.Message
    if ($status -eq 'SKIP') {
        Write-Host ''
        Write-Host "SKIP  $reason" -ForegroundColor Yellow
        $exitCode = 0
    }
    else {
        $status = 'FAIL'
        $reason = $message
        $exitCode = 1
        Write-Host ''
        Write-Host "FAIL  $message" -ForegroundColor Red
    }
}
finally {
    if ($target) {
        try { Stop-TargetWindow -Window $target } catch { Write-Warning "Target window cleanup failed: $($_.Exception.Message)" }
    }
    if ($app) {
        try {
            if ($status -eq 'FAIL') { Stop-AppUnderTest -App $app -KeepLocalAppData }
            else { Stop-AppUnderTest -App $app }
        }
        catch { Write-Warning "App cleanup failed: $($_.Exception.Message)" }
    }
    try {
        Write-SmokeResult -Status $status -Reason $reason
    }
    catch { Write-Warning "Could not write smoke-result.json: $($_.Exception.Message)" }
    if ($transcriptStarted) {
        try { Stop-Transcript | Out-Null } catch { }
    }
    exit $exitCode
}
