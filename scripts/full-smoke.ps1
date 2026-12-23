<#
.SYNOPSIS
Runs the whole smoke test of the app on Windows (apps/desktop/smoke/run.mjs) against
testing/docker for the checked-out branch, and leaves the machine as it found it (SSH-194).

.DESCRIPTION
  scripts\full-smoke.ps1 [-TestEnv <name>] [-NoBuild [-AllowStaleBuild]] [-KeepContainers]
                         [-KeepArtifacts] [-BuildJobs N] [-DryRun] [-RemoveKeptContainers]
                         [run.mjs arguments: --list, --from, --only, --skip...]

The app's windows are never shown and never take the focus, so the computer can be used meanwhile
(apps/desktop/smoke/offscreen.mjs, SSH-326). $env:SMOKE_SHOW_WINDOW = '1' shows them, to watch a run.

This script's parameters are named, never positional: -BuildJobs and -TestEnv take their value
only when written as -BuildJobs N, -TestEnv <name>. Every other argument goes to run.mjs as it is and in its order, written
as run.mjs takes it (--from "<step>", with two dashes), before or after this script's parameters.

Ported from SpelaionDB's scripts/full-smoke.ps1. In order:
 0. Takes the lock of the compose project it uses (a named mutex,
    Global\spelaionssh-testenv-<project>, which scripts\testenv.ps1's up and down take too): a
    second run on the same project stops at once, because both would use the same servers (a
    login's ~/.profile, the files a step leaves) and remove each other's containers, and nothing
    recreates them under it. Runs on other projects go on at the same time, from other
    checkouts (a second run in this checkout stops: it would share target/full-smoke). If
    target/full-smoke/run.json is there and the run that wrote it is gone (it was killed, so it
    never cleaned up), finishes that run's cleanup first, by the same rules as below, and says so.
 1. Checks the smoke's step names (run.mjs --list with the arguments), then builds the app the
    smoke drives (npm run smoke:build in apps/desktop), with CARGO_BUILD_JOBS=4 unless
    -BuildJobs or CARGO_BUILD_JOBS says otherwise. It records the commit and the state of the
    working tree it built in target/full-smoke/build.json.
    The build has WebView2's debugging port inside it (smoke/build.mjs), and run.mjs drives
    whatever answers there: every worktree building with the default would drive each other's
    app. So a build takes SMOKE_CDP_PORT when it is set, and otherwise a free port chosen from
    this worktree's path (9600-9899), recorded in build.json; the smoke gets the same one, and
    nothing starts while something else listens on it.
    -NoBuild reuses the app already built, and refuses when build.json says it was built from
    another commit or another working tree, or when the exe was written again since (built by
    hand), unless -AllowStaleBuild (then the summary warns).
 2. With -TestEnv (or SPELAION_TESTENV): an environment of scripts\testenv.ps1, which this
    script never starts, changes nor removes. It checks that the services the smoke reaches run
    there (those whose published host port run.mjs names: today target and dockerhost), and
    gives the smoke that environment's ports, keys and compose project (its test.env).
    Without it: records every container and the compose project's networks in
    target/full-smoke/run.json, then starts those services from this checkout's
    testing/docker, with what they depend on. It refuses when that project's containers were
    brought up from another folder: an `up` here would recreate them, with this checkout's keys,
    under whoever uses them (SSH-267).
 3. Runs node smoke/run.mjs from apps/desktop with every argument this script does not know,
    its screenshots and log in target/full-smoke/artifacts-<time>, its output in
    target/full-smoke/smoke-<time>.log.
    The build and the smoke get a temporary folder of their own, target/full-smoke/tmp-<time>
    (TEMP and TMP), where run.mjs makes the app's folders and WebView2's profile: other
    sessions make spelaion-smoke-* folders in %TEMP% at the same time, and this script never
    looks there.
 4. Always, also after a failure or Ctrl+C: removes only the containers this run created, by
    service name, and the networks it created; stops again the containers it started that
    were stopped; removes its own temporary folder, the run's artifacts when the smoke passed,
    and all but the last 10 build and smoke logs. It never runs `docker compose down`, and never touches another compose project (a
    session's spelaionssh-<item>, SpelaionDB's spelaion-test). Then it deletes run.json.
 5. Prints a summary, also written to target/full-smoke/last-summary.txt: build time, steps
    passed, the failing step and its error, the logs, and what was removed.

-KeepContainers leaves the containers this run created up and records them in
target/full-smoke/kept.json, so several runs in a row start nothing again. The next run
without -KeepContainers removes them too; -RemoveKeptContainers removes them and does nothing
else (besides finishing an interrupted run's cleanup).

-KeepArtifacts keeps the run's screenshots and log, and every build and smoke log.

-DryRun prints the plan (the build, the services, the removal rules, the smoke's command line
and, through run.mjs --list, the steps it would run) and changes nothing. It takes no lock.

Without -TestEnv, the compose project is testing/docker's own (name: in compose.yaml, or
COMPOSE_PROJECT_NAME), on its default ports, which run.mjs's defaults reach.
testing/docker/README.md ("Several environments at once") says which to use.

.EXAMPLE
powershell -NoProfile -File scripts\full-smoke.ps1
.EXAMPLE
powershell -NoProfile -File scripts\full-smoke.ps1 -NoBuild -KeepContainers --only "close the session"
.EXAMPLE
powershell -NoProfile -File scripts\full-smoke.ps1 -DryRun --from "open a team folder"
.EXAMPLE
powershell -NoProfile -File scripts\full-smoke.ps1 -TestEnv ssh-267
#>
# Pure ASCII on purpose: Windows PowerShell 5.1 reads a UTF-8 file without a BOM as the ANSI
# code page. Arguments are not affected: they arrive as UTF-16 and go to node through
# CreateProcessW, so a step name with a non-ASCII character reaches run.mjs intact.
# No parameter is positional: without PositionalBinding=$false, PowerShell gives the first
# unnamed argument (the `--from` of `full-smoke.ps1 --from "<step>"`) to -BuildJobs, the one
# parameter that is not a switch, and the run fails before it starts.
[CmdletBinding(PositionalBinding = $false)]
param(
    [switch]$NoBuild,
    [switch]$AllowStaleBuild,
    [switch]$KeepContainers,
    [switch]$KeepArtifacts,
    [switch]$DryRun,
    [switch]$RemoveKeptContainers,
    [int]$BuildJobs = $(if ($env:CARGO_BUILD_JOBS) { [int]$env:CARGO_BUILD_JOBS } else { 4 }),
    # An environment of scripts\testenv.ps1 to run against, used as it is.
    [string]$TestEnv = $env:SPELAION_TESTENV,
    # Everything else goes to run.mjs as it is, in any order with the parameters above.
    # PowerShell does not take `--from` for one of this script's parameters, so the smoke's
    # flags are written as run.mjs takes them.
    [Parameter(ValueFromRemainingArguments = $true)][string[]]$SmokeArgs = @()
)

Set-StrictMode -Version 2
$ErrorActionPreference = 'Stop'

. (Join-Path $PSScriptRoot 'testenv-lib.ps1')

$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$desktop = Join-Path $root 'apps\desktop'
$composeFile = Join-Path $root 'testing\docker\compose.yaml'
$smokeFile = Join-Path $desktop 'smoke\run.mjs'
# Where cargo builds: the app is the one run.mjs starts (SMOKE_APP below says so).
$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
$appExe = Join-Path $targetDir 'debug\spelaionssh-desktop.exe'
$stateDir = Join-Path $root 'target\full-smoke'
$keptFile = Join-Path $stateDir 'kept.json'
$runFile = Join-Path $stateDir 'run.json'
$buildFile = Join-Path $stateDir 'build.json'
$summaryFile = Join-Path $stateDir 'last-summary.txt'
$logsKept = 10                     # of each kind (build-*.log, smoke-*.log)

# What the run removed and what the summary should say. Defined before anything that may add
# to them (Invoke-Program does on Ctrl+C).
$removed = New-Object System.Collections.Generic.List[string]
$notes = New-Object System.Collections.Generic.List[string]

# Runs a program with its output to the console and a log, or captured. Done in C# because
# PowerShell 5.1 turns a native program's stderr into error records (and, with 2>&1, stops a
# script whose ErrorActionPreference is Stop), mangles UTF-8 output, and quotes arguments with
# embedded double quotes wrongly. Here both streams are read as UTF-8, written line by line as
# they come, and every argument is quoted by the rules CommandLineToArgvW reads. `env` adds
# variables to the program's environment only.
Add-Type -TypeDefinition @'
using System;
using System.Collections;
using System.Diagnostics;
using System.IO;
using System.Text;

public sealed class FullSmokeProcess : IDisposable {
    private readonly Process process = new Process();
    private readonly object gate = new object();
    private readonly StreamWriter log;
    private readonly bool echo;
    private readonly StringBuilder captured = new StringBuilder();

    public static string Quote(string arg) {
        if (arg.Length > 0 && arg.IndexOfAny(new[] { ' ', '\t', '\n', '\v', '"' }) < 0) return arg;
        var sb = new StringBuilder("\"");
        int slashes = 0;
        foreach (char c in arg) {
            if (c == '\\') { slashes++; continue; }
            if (c == '"') sb.Append('\\', slashes * 2 + 1);
            else sb.Append('\\', slashes);
            slashes = 0;
            sb.Append(c);
        }
        sb.Append('\\', slashes * 2).Append('"');
        return sb.ToString();
    }

    public static string CommandLine(string file, string[] args) {
        var parts = new string[args.Length + 1];
        parts[0] = Quote(file);
        for (int i = 0; i < args.Length; i++) parts[i + 1] = Quote(args[i]);
        return string.Join(" ", parts);
    }

    public FullSmokeProcess(string file, string[] args, string workDir, string logPath, bool echo, Hashtable env) {
        this.echo = echo;
        if (!string.IsNullOrEmpty(logPath)) log = new StreamWriter(logPath, true, new UTF8Encoding(false)) { AutoFlush = true };
        var info = process.StartInfo;
        info.FileName = file;
        var quoted = new string[args.Length];
        for (int i = 0; i < args.Length; i++) quoted[i] = Quote(args[i]);
        info.Arguments = string.Join(" ", quoted);
        info.WorkingDirectory = workDir;
        info.UseShellExecute = false;
        info.RedirectStandardOutput = true;
        info.RedirectStandardError = true;
        info.StandardOutputEncoding = Encoding.UTF8;
        info.StandardErrorEncoding = Encoding.UTF8;
        if (env != null) foreach (DictionaryEntry e in env) info.EnvironmentVariables[Convert.ToString(e.Key)] = Convert.ToString(e.Value);
        process.OutputDataReceived += (s, e) => Line(e.Data);
        process.ErrorDataReceived += (s, e) => Line(e.Data);
    }

    private void Line(string line) {
        if (line == null) return;
        lock (gate) {
            captured.AppendLine(line);
            if (log != null) log.WriteLine(line);
            if (echo) Console.WriteLine(line);
        }
    }

    public void Start() {
        process.Start();
        process.BeginOutputReadLine();
        process.BeginErrorReadLine();
    }

    public int Id { get { return process.Id; } }
    public bool HasExited { get { return process.HasExited; } }

    // Short waits, so that PowerShell can act on Ctrl+C between them.
    public bool Wait(int milliseconds) {
        if (!process.WaitForExit(milliseconds)) return false;
        process.WaitForExit(); // lets the output events finish
        return true;
    }

    public int ExitCode { get { return process.ExitCode; } }
    public string Output { get { lock (gate) return captured.ToString(); } }

    public void Dispose() {
        process.Dispose();
        if (log != null) log.Dispose();
    }
}
'@

function Write-Phase([string]$text) { Write-Host ''; Write-Host "== $text" -ForegroundColor Cyan }

# Runs a program to the end. -Log appends its output there and shows it; -Quiet only captures
# it. Returns @{ Code; Output; Seconds }.
function Invoke-Program {
    param([string]$File, [string[]]$Arguments = @(), [string]$WorkDir = $root, [string]$Log, [switch]$Quiet, [hashtable]$Environment = @{})
    if ($Log) { Add-Content -LiteralPath $Log -Encoding UTF8 -Value "`r`n> $([FullSmokeProcess]::CommandLine($File, $Arguments))" }
    $watch = [Diagnostics.Stopwatch]::StartNew()
    # PowerShell passes $null to a string parameter as "": the class treats both as no log.
    $p = New-Object FullSmokeProcess -ArgumentList $File, ([string[]]$Arguments), $WorkDir, $Log, (-not $Quiet), $Environment
    try {
        $p.Start()
        while (-not $p.Wait(250)) { }
        return @{ Code = $p.ExitCode; Output = $p.Output; Seconds = $watch.Elapsed.TotalSeconds }
    } finally {
        # Reached with the program still running only on Ctrl+C. The console sent it Ctrl+C
        # too: give it a moment to end on its own, then end it and what it started.
        if (-not $p.HasExited -and -not $p.Wait(10000)) {
            & taskkill.exe /T /F /PID $p.Id 2>&1 | Out-Null
            $notes.Add("interrupted: stopped $File and what it started")
        }
        $p.Dispose()
    }
}

function Invoke-Checked {
    param([string]$What, [string]$File, [string[]]$Arguments = @(), [string]$WorkDir = $root, [string]$Log, [switch]$Quiet, [hashtable]$Environment = @{})
    $r = Invoke-Program -File $File -Arguments $Arguments -WorkDir $WorkDir -Log $Log -Quiet:$Quiet -Environment $Environment
    if ($r.Code -ne 0) { throw "$What failed (exit code $($r.Code))$(if ($Quiet) { ":`n$($r.Output)" })" }
    return $r
}

function Format-Duration([double]$seconds) {
    $t = [TimeSpan]::FromSeconds([math]::Round($seconds))
    if ($t.TotalHours -ge 1) { return '{0}h {1:D2}m {2:D2}s' -f [int][math]::Floor($t.TotalHours), $t.Minutes, $t.Seconds }
    return '{0}m {1:D2}s' -f $t.Minutes, $t.Seconds
}

# npm and npx by their full path: started by bare name, npm.cmd resolves npm-cli.js against the
# working directory (SpelaionDB's 2b206ac1).
function Get-NodeTool([string]$name) {
    $c = Get-Command "$name.cmd" -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $c) { throw "not on the PATH: $name" }
    return $c.Source
}

# --- testing/docker ---------------------------------------------------------------------------

# The services of compose.yaml with their profiles and published host ports, the default ones
# (run.mjs's defaults). A line-based read of the file's own layout (two-space service keys,
# "127.0.0.1:${SPELAION_TESTENV_PORTS:-242}22:<container>" ports) is enough here and needs
# neither Docker nor a YAML module, so -DryRun works without them.
function Get-ComposeServices {
    $services = @()
    $current = $null
    $inServices = $false
    foreach ($line in [IO.File]::ReadAllLines($composeFile)) {
        if ($line -match '^\s*#') { continue }
        if ($line -match '^(\S[^:]*):') {
            $inServices = ($Matches[1] -eq 'services')
            $current = $null
            continue
        }
        if (-not $inServices) { continue }
        if ($line -match '^  ([A-Za-z0-9_.-]+):\s*$') {
            $current = [pscustomobject]@{ Name = $Matches[1]; Profiles = @(); Ports = @() }
            $services += $current
            continue
        }
        if ($null -eq $current) { continue }
        if ($line -match '^\s+profiles:\s*\[([^\]]*)\]') {
            $current.Profiles = @($Matches[1] -split ',' | ForEach-Object { $_.Trim(" '`"") } | Where-Object { $_ })
        }
        foreach ($m in [regex]::Matches($line, '127\.0\.0\.1:(?:\$\{SPELAION_TESTENV_PORTS:-(\d{3})\})?(\d+):\d+')) {
            $current.Ports += "$($m.Groups[1].Value)$($m.Groups[2].Value)"
        }
    }
    return $services
}

function Get-ComposeProject {
    if ($TestEnv) { return Get-TestEnvProject $TestEnv }
    # Compose reads COMPOSE_PROJECT_NAME before the file's name:.
    if ($env:COMPOSE_PROJECT_NAME) { return $env:COMPOSE_PROJECT_NAME }
    foreach ($line in [IO.File]::ReadAllLines($composeFile)) {
        if ($line -match '^name:\s*(\S+)') { return $Matches[1].Trim("'`"") }
    }
    throw "compose.yaml names no project (name:); the removal rules need it"
}

# The services a smoke run reaches: those whose published host port run.mjs names. Deriving
# them keeps this list right when a step reaching another service is added.
function Get-SmokeServices([object[]]$services) {
    $smoke = [IO.File]::ReadAllText($smokeFile)
    foreach ($s in $services) {
        $hit = @($s.Ports | Where-Object { $smoke -match "\b$_\b" })
        if ($hit.Count) { [pscustomobject]@{ Name = $s.Name; Profiles = $s.Profiles; Port = $hit[0] } }
    }
}

# Every container on this machine, with the compose labels the removal rules read.
function Get-Containers {
    $format = '{{.ID}}|{{.Names}}|{{.State}}|{{.Label "com.docker.compose.project"}}|{{.Label "com.docker.compose.service"}}|{{.Label "com.docker.compose.project.working_dir"}}'
    $r = Invoke-Checked -What 'docker ps' -File 'docker' -Arguments @('ps', '-a', '--no-trunc', '--format', $format) -Quiet
    foreach ($line in ($r.Output -split "`r?`n")) {
        if (-not $line) { continue }
        $f = $line.Split('|')
        [pscustomobject]@{ Id = $f[0]; Name = $f[1]; State = $f[2]; Project = $f[3]; Service = $f[4]; WorkingDir = $f[5] }
    }
}

function Get-ProjectNetworks([string]$project) {
    $r = Invoke-Checked -What 'docker network ls' -File 'docker' -Arguments @('network', 'ls', '--no-trunc', '--filter', "label=com.docker.compose.project=$project", '--format', '{{.ID}}|{{.Name}}') -Quiet
    foreach ($line in ($r.Output -split "`r?`n")) {
        if (-not $line) { continue }
        $f = $line.Split('|')
        [pscustomobject]@{ Id = $f[0]; Name = $f[1] }
    }
}

function Read-Kept {
    if (-not (Test-Path -LiteralPath $keptFile)) { return [pscustomobject]@{ Containers = @(); Networks = @() } }
    $k = Get-Content -LiteralPath $keptFile -Raw | ConvertFrom-Json
    return [pscustomobject]@{ Containers = @($k.Containers | Where-Object { $_ }); Networks = @($k.Networks | Where-Object { $_ }) }
}

# --- temporary folders ------------------------------------------------------------------------

# A run's own temporary folder, target/full-smoke/tmp-<time>, given to the build and the smoke as
# TEMP and TMP: node's os.tmpdir() reads TEMP first, so run.mjs's spelaion-smoke-* folders (the
# app's personal folder, WebView2's profile) and smoke/build.mjs's are made there, and the app
# inherits it. Removing that folder removes them and nothing of another session's.
function Remove-RunTempFolder([string]$dir) {
    if (-not $dir -or -not (Test-Path -LiteralPath $dir)) { return }
    # WebView2 lets go of its profile a moment after the app exits.
    for ($i = 0; $i -lt 20 -and (Test-Path -LiteralPath $dir); $i++) {
        try { Remove-Item -LiteralPath $dir -Recurse -Force -ErrorAction Stop } catch { Start-Sleep -Milliseconds 500 }
    }
    if (Test-Path -LiteralPath $dir) { $notes.Add("could not remove $dir (still in use): the next run removes it") } else { $removed.Add("folder: $dir") }
}

# The temporary folders earlier runs of this worktree could not remove (WebView2 still held
# them): this checkout's run lock says no other run is going here, so none of them is in use.
function Remove-OldTempFolders([string]$current) {
    foreach ($d in @(Get-ChildItem -LiteralPath $stateDir -Directory -Filter 'tmp-*' -ErrorAction SilentlyContinue)) {
        if ($d.FullName -ne $current) { Remove-RunTempFolder $d.FullName }
    }
}

# --- what the app was built from ---------------------------------------------------------------

# The commit and the working tree: every file that differs from HEAD or is untracked (and not
# ignored), with a hash of its content, so an edit after the build shows even when the list of
# changed files stays the same.
function Get-TreeState {
    $head = (Invoke-Checked -What 'git rev-parse' -File 'git' -Arguments @('-C', $root, 'rev-parse', 'HEAD') -Quiet).Output.Trim()
    $changed = (Invoke-Checked -What 'git diff' -File 'git' -Arguments @('-C', $root, '-c', 'core.safecrlf=false', 'diff', 'HEAD', '--name-only', '-z') -Quiet).Output
    $untracked = (Invoke-Checked -What 'git ls-files' -File 'git' -Arguments @('-C', $root, 'ls-files', '--others', '--exclude-standard', '-z') -Quiet).Output
    # The captured output holds stderr too: git's warnings (CRLF, safecrlf) are not file names.
    $files = @(("$changed`0$untracked") -split "`0" | ForEach-Object { $_ -split "`r?`n" } |
        Where-Object { $_ -and $_ -notmatch '^(warning|hint|error|fatal): ' } | Sort-Object -Unique)
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        $lines = @(foreach ($f in $files) {
            $path = Join-Path $root $f
            if (Test-Path -LiteralPath $path -PathType Leaf) {
                "$f $([BitConverter]::ToString($sha.ComputeHash([IO.File]::ReadAllBytes($path))))"
            } else {
                "$f absent"
            }
        })
        $digest = [BitConverter]::ToString($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes(($lines -join "`n")))) -replace '-', ''
    } finally { $sha.Dispose() }
    return [pscustomobject]@{ Head = $head; Dirty = ($files.Count -gt 0); DirtyFiles = $files; DirtyHash = $digest }
}

function Format-TreeState($state) {
    $short = if ("$($state.Head)".Length -ge 10) { "$($state.Head)".Substring(0, 10) } else { "$($state.Head)" }
    if ($state.Dirty) { return "$short with $(@($state.DirtyFiles).Count) changed or untracked files" }
    return "$short, clean"
}

# When the exe was last written, as UTC ticks (a whole number), or $null when there is none.
# build.json records it as a number: a time written as text comes back from ConvertFrom-Json
# as a string in Windows PowerShell 5.1 but as a DateTime in pwsh 7, so text compared as text
# never matched there.
function Get-AppWriteTicks {
    if (Test-Path -LiteralPath $appExe) { return [long](Get-Item -LiteralPath $appExe).LastWriteTimeUtc.Ticks }
    return $null
}

# A recorded write time as UTC ticks, or $null when it cannot be read: build.json's
# AppWriteTicks (a number), or AppWriteTime from a build.json of before it (round-trip text
# ending in Z, which pwsh 7 hands back as a DateTime and 5.1 as a string).
function ConvertTo-UtcTicks($value) {
    if ($null -eq $value) { return $null }
    if ($value -is [DateTimeOffset]) { return [long]$value.UtcTicks }
    if ($value -is [DateTime]) {
        if ($value.Kind -eq [DateTimeKind]::Unspecified) { return $null }
        return [long]$value.ToUniversalTime().Ticks
    }
    if ($value -is [long] -or $value -is [int] -or $value -is [decimal] -or $value -is [double]) { return [long]$value }
    $text = "$value"
    if ($text -match '^\d+$') { return [long]$text }
    $parsed = [DateTime]::MinValue
    $styles = [Globalization.DateTimeStyles]::RoundtripKind
    if ([DateTime]::TryParseExact($text, 'o', [Globalization.CultureInfo]::InvariantCulture, $styles, [ref]$parsed) -and $parsed.Kind -ne [DateTimeKind]::Unspecified) {
        return [long]$parsed.ToUniversalTime().Ticks
    }
    return $null
}

# The write time build.json recorded, as UTC ticks, or $null when it has none it can read.
function Get-RecordedAppWriteTicks($built) {
    foreach ($name in 'AppWriteTicks', 'AppWriteTime') {
        $field = $built.PSObject.Properties[$name]
        if ($field -and $null -ne $field.Value) { return ConvertTo-UtcTicks $field.Value }
    }
    return $null
}

# --- WebView2's debugging port -------------------------------------------------------------

# Who listens on a local TCP port: "<process> (pid <n>)", or $null when nobody does.
function Get-PortListener([int]$port) {
    $c = @(Get-NetTCPConnection -State Listen -LocalPort $port -ErrorAction SilentlyContinue) | Select-Object -First 1
    if ($null -eq $c) { return $null }
    $p = Get-Process -Id $c.OwningProcess -ErrorAction SilentlyContinue
    return "$(if ($p) { $p.ProcessName } else { 'a process' }) (pid $($c.OwningProcess))"
}

# The port a build gets: SMOKE_CDP_PORT when set, otherwise the first free one from a start
# that this worktree's path decides, so that a worktree keeps its port from build to build.
function Select-CdpPort {
    if ($env:SMOKE_CDP_PORT) { return [int]$env:SMOKE_CDP_PORT }
    $sha = [Security.Cryptography.SHA256]::Create()
    $hash = $sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($root.ToLowerInvariant()))
    $offset = ([int]$hash[0] * 256 + [int]$hash[1]) % 300
    for ($i = 0; $i -lt 300; $i++) {
        $port = 9600 + (($offset + $i) % 300)
        if ($null -eq (Get-PortListener $port)) { return $port }
    }
    throw 'no free port between 9600 and 9899 for WebView2'
}

# The port the built app has: build.json's, or smoke/build.mjs's default for an app built
# before this script recorded it (or by hand).
function Get-BuiltCdpPort {
    if (Test-Path -LiteralPath $buildFile) {
        $built = Get-Content -LiteralPath $buildFile -Raw | ConvertFrom-Json
        $recorded = $built.PSObject.Properties['CdpPort']
        if ($recorded -and $recorded.Value) { return [int]$recorded.Value }
    }
    return 9555
}

# Whether the built app is the build of what is checked out now. Returns @{ State; Message }
# with State one of: same, stale, unknown.
function Test-BuildRecord {
    if (-not (Test-Path -LiteralPath $buildFile)) {
        return @{ State = 'unknown'; Message = "no record of what $appExe was built from ($buildFile is missing: built by hand)" }
    }
    $built = Get-Content -LiteralPath $buildFile -Raw | ConvertFrom-Json
    $now = Get-TreeState
    if ($built.Head -ne $now.Head -or $built.DirtyHash -ne $now.DirtyHash) {
        return @{ State = 'stale'; Message = "the app was built from $(Format-TreeState $built), but the tree is now $(Format-TreeState $now)" }
    }
    if ($env:SMOKE_CDP_PORT -and "$(Get-BuiltCdpPort)" -ne "$env:SMOKE_CDP_PORT") {
        return @{ State = 'stale'; Message = "the app was built with WebView2's port $(Get-BuiltCdpPort), but SMOKE_CDP_PORT is $env:SMOKE_CDP_PORT" }
    }
    $recorded = Get-RecordedAppWriteTicks $built
    if ($null -eq $recorded) {
        return @{ State = 'unknown'; Message = "$buildFile does not say when this script wrote spelaionssh-desktop.exe, so whether it was built again since cannot be told" }
    }
    if ($recorded -ne (Get-AppWriteTicks)) {
        return @{ State = 'stale'; Message = "spelaionssh-desktop.exe was written again since this script built it (built by hand?): build.json no longer says what it is" }
    }
    return @{ State = 'same'; Message = "the app was built from $(Format-TreeState $now), as checked out now" }
}

# --- the run's own record (run.json) ----------------------------------------------------------

function Read-RunFile {
    if (-not (Test-Path -LiteralPath $runFile)) { return $null }
    try { return Get-Content -LiteralPath $runFile -Raw | ConvertFrom-Json }
    catch { throw "cannot read $runFile ($($_.Exception.Message)); look at it, clean up by hand what that run left, and delete it" }
}

# Whether the run that wrote run.json still runs: its pid is a powershell started no later than
# the run (a pid Windows gave to a later process is not that run).
function Test-RunAlive($run) {
    $p = Get-Process -Id ([int]$run.Pid) -ErrorAction SilentlyContinue
    if (-not $p) { return $false }
    if (@('powershell', 'pwsh') -notcontains $p.ProcessName.ToLowerInvariant()) { return $false }
    try { return $p.StartTime -le ([datetime]$run.Start).AddSeconds(1) } catch { return $true }
}

# --- cleanup ----------------------------------------------------------------------------------

# Removes the containers and networks a run created. -Before and -BeforeNetworks are what
# existed before its compose up; -Keep records them in kept.json instead.
function Remove-RunContainers {
    param([object[]]$Before = @(), [object[]]$BeforeNetworks = @(), [bool]$Keep, [string]$Log)
    $kept = Read-Kept
    $keptIds = @($kept.Containers | ForEach-Object { $_.Id })
    $after = @(Get-Containers | Where-Object { $_.Project -eq $project })
    $existedIds = @($Before | Where-Object { $keptIds -notcontains $_.Id } | ForEach-Object { $_.Id })
    $existedServices = @($Before | Where-Object { $_.Project -eq $project -and $keptIds -notcontains $_.Id } | ForEach-Object { $_.Service })
    $ours = @($after | Where-Object { $existedIds -notcontains $_.Id })
    # compose up may recreate a container that existed (a changed configuration): the service
    # was the tester's before this run, so it stays.
    foreach ($c in @($ours | Where-Object { $existedServices -contains $_.Service })) {
        $notes.Add("left $($c.Service): it had a container before the run")
    }
    $ours = @($ours | Where-Object { $existedServices -notcontains $_.Service })
    $names = @($ours | ForEach-Object { $_.Service } | Where-Object { $_ } | Sort-Object -Unique)

    if ($Keep) {
        $networks = @(Get-ProjectNetworks $project | Where-Object { @($BeforeNetworks | ForEach-Object { $_.Id }) -notcontains $_.Id })
        $state = [pscustomobject]@{
            Containers = @($ours | ForEach-Object { [pscustomobject]@{ Id = $_.Id; Service = $_.Service } })
            Networks = @(@($kept.Networks) + @($networks | ForEach-Object { [pscustomobject]@{ Id = $_.Id; Name = $_.Name } }) | Sort-Object Id -Unique)
        }
        ConvertTo-Json $state -Depth 4 | Set-Content -LiteralPath $keptFile -Encoding UTF8
        $notes.Add("kept $($names.Count) containers for the next run (-KeepContainers): $($names -join ' ')")
    } elseif ($names.Count -eq 0) {
        # `rm` with no service names would remove every service of the project.
        $notes.Add('no containers of this run left to remove')
        if (Test-Path -LiteralPath $keptFile) { Remove-Item -LiteralPath $keptFile }
    } else {
        $ourIds = @($ours | ForEach-Object { $_.Id })
        $foreign = @($after | Where-Object { $names -contains $_.Service -and $ourIds -notcontains $_.Id })
        $preexisting = @($ours | Where-Object { $existedIds -contains $_.Id })
        if ($foreign.Count -or $preexisting.Count) {
            $notes.Add("REFUSED to remove containers: services $(($foreign + $preexisting | ForEach-Object { $_.Service }) -join ' ') have containers this run did not create. Remove by hand what is yours: docker compose -f testing/docker/compose.yaml rm -s -f -v <service>")
        } else {
            $profiles = @($services | Where-Object { $names -contains $_.Name } | ForEach-Object { $_.Profiles } | Sort-Object -Unique)
            $profileArgs = @($profiles | ForEach-Object { '--profile', $_ })
            # -v removes the anonymous volumes of these containers only, which they created.
            $r = Invoke-Program -File 'docker' -Arguments ($composeBase + $profileArgs + @('rm', '-s', '-f', '-v') + $names) -Log $Log
            if ($r.Code -eq 0) { $removed.Add("containers: $($names -join ' ')") } else { $notes.Add("docker compose rm failed (exit code $($r.Code)) for: $($names -join ' ')") }
            if (Test-Path -LiteralPath $keptFile) { Remove-Item -LiteralPath $keptFile }
        }
        $beforeNetIds = @($BeforeNetworks | ForEach-Object { $_.Id })
        $keptNetIds = @($kept.Networks | ForEach-Object { $_.Id })
        foreach ($n in @(Get-ProjectNetworks $project | Where-Object { $beforeNetIds -notcontains $_.Id -or $keptNetIds -contains $_.Id })) {
            $r = Invoke-Program -File 'docker' -Arguments @('network', 'rm', $n.Id) -Quiet
            if ($r.Code -eq 0) { $removed.Add("network: $($n.Name)") } else { $notes.Add("network $($n.Name) left: still in use") }
        }
    }

    # Containers that were there but stopped, and that `up` started: stopped again, by id.
    $wereStopped = @($Before | Where-Object { $_.Project -eq $project -and $_.State -ne 'running' -and $keptIds -notcontains $_.Id } | ForEach-Object { $_.Id })
    $nowRunning = @($after | Where-Object { $wereStopped -contains $_.Id -and $_.State -eq 'running' })
    if ($nowRunning.Count) {
        $r = Invoke-Program -File 'docker' -Arguments (@('stop') + @($nowRunning | ForEach-Object { $_.Id })) -Quiet
        if ($r.Code -eq 0) { $notes.Add("stopped again (they were stopped before): $(($nowRunning | ForEach-Object { $_.Service }) -join ' ')") }
    }
}

# Removes a run's artifacts folder (its screenshots and run.mjs's own log).
function Remove-Artifacts([string]$dir) {
    if (-not $dir -or -not (Test-Path -LiteralPath $dir)) { return }
    try { Remove-Item -LiteralPath $dir -Recurse -Force -ErrorAction Stop; $removed.Add("artifacts: $dir") }
    catch { $notes.Add("could not remove $dir") }
}

# Keeps the newest $logsKept logs of each kind, and the artifacts of the runs whose smoke log
# stays.
function Remove-OldLogs {
    foreach ($kind in 'build', 'smoke') {
        $old = @(Get-ChildItem -LiteralPath $stateDir -File -Filter "$kind-*.log" -ErrorAction SilentlyContinue | Sort-Object Name -Descending | Select-Object -Skip $logsKept)
        foreach ($f in $old) { Remove-Item -LiteralPath $f.FullName -Force -ErrorAction SilentlyContinue }
        if ($old.Count) { $removed.Add("logs: the $($old.Count) oldest $kind-*.log (the last $logsKept stay)") }
    }
    $old = @(Get-ChildItem -LiteralPath $stateDir -Directory -Filter 'artifacts-*' -ErrorAction SilentlyContinue | Sort-Object Name -Descending | Select-Object -Skip $logsKept)
    foreach ($d in $old) { Remove-Item -LiteralPath $d.FullName -Recurse -Force -ErrorAction SilentlyContinue }
    if ($old.Count) { $removed.Add("artifacts: the $($old.Count) oldest artifacts-* folders (the last $logsKept stay)") }
}

# This build's app, started since -Since, still running: after Ctrl+C node exits without
# run.mjs's own cleanup, and the app may still hold its temporary folder.
function Stop-LeftoverApp([datetime]$Since) {
    $exe = $appExe.ToLowerInvariant()
    foreach ($p in @(Get-CimInstance Win32_Process -Filter "Name = 'spelaionssh-desktop.exe'")) {
        if ("$($p.ExecutablePath)".ToLowerInvariant() -eq $exe -and $p.CreationDate -ge $Since) {
            Stop-Process -Id $p.ProcessId -Force -ErrorAction SilentlyContinue
            $notes.Add("stopped the app the interrupted smoke left (pid $($p.ProcessId))")
        }
    }
}

# A killed run's children keep going (node and the app, a build, a compose up): each process
# whose parent was that run and that started after it, with what it started. Skipped when the
# pid now belongs to another process, whose children are not the run's.
function Stop-OrphanedProcesses([int]$ParentId, [datetime]$Since) {
    if (-not (Get-Process -Id $ParentId -ErrorAction SilentlyContinue)) {
        foreach ($p in @(Get-CimInstance Win32_Process -Filter "ParentProcessId = $ParentId")) {
            if ($p.CreationDate -ge $Since) {
                & taskkill.exe /T /F /PID $p.ProcessId 2>&1 | Out-Null
                $notes.Add("stopped $($p.Name) (pid $($p.ProcessId)) and what it started: the interrupted run left it running")
            }
        }
    }
    Stop-LeftoverApp $Since
}

# Finishes the cleanup of a run that was killed before its own (run.json is still there).
function Complete-InterruptedRun {
    $run = Read-RunFile
    if ($null -eq $run) { return }
    if (Test-RunAlive $run) {
        throw "$runFile belongs to a run that is still going (powershell pid $($run.Pid)) without the run lock. If no such run is going, delete that file."
    }
    $since = [datetime]$run.Start
    Write-Phase "Finishing the cleanup of an interrupted run (started $($since.ToString('yyyy-MM-dd HH:mm:ss')), pid $($run.Pid))"
    $notes.Add("an earlier run (started $($since.ToString('yyyy-MM-dd HH:mm:ss')), pid $($run.Pid)) was killed before its cleanup: its cleanup was finished first")
    Stop-OrphanedProcesses ([int]$run.Pid) $since
    if ($run.Started) {
        # Its own compose project (a record of before it was written is testing/docker's).
        $recorded = $run.PSObject.Properties['Project']
        $ownProject = $project
        if ($recorded -and $recorded.Value) { $script:project = "$($recorded.Value)" }
        try {
            Remove-RunContainers -Before @($run.Containers | Where-Object { $_ }) -BeforeNetworks @($run.Networks | Where-Object { $_ }) -Keep ([bool]$run.KeepContainers) -Log $smokeLog
        } finally {
            $script:project = $ownProject
        }
    }
    Remove-RunTempFolder "$($run.TempDir)"
    # The summary tells the earlier run's removals from this run's.
    for ($i = 0; $i -lt $removed.Count; $i++) { $removed[$i] = "(the earlier run's) $($removed[$i])" }
    # Its verdict is unknown: its artifacts stay, as a failed run's do.
    Remove-Item -LiteralPath $runFile -Force
}

# The run locks, held until the end of the cleanup: the compose project's (testenv-lib.ps1,
# Enter-TestEnvLock), and this checkout's, because two runs here would share target/full-smoke
# (run.json, the build, the temporary folders) even against two environments.
function Get-CheckoutLockName {
    $sha = [Security.Cryptography.SHA256]::Create()
    try { $hash = $sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($root.ToLowerInvariant())) } finally { $sha.Dispose() }
    return "spelaionssh-full-smoke-$((([BitConverter]::ToString($hash)) -replace '-', '').Substring(0, 16).ToLowerInvariant())"
}

# The containers of the project that `docker compose up` made in another folder than this
# checkout's testing/docker: an `up` here would recreate them, with this checkout's keys, under
# whoever uses them.
function Get-ForeignContainers([object[]]$containers) {
    $here = Get-ComparablePath (Split-Path -Parent $composeFile)
    @($containers | Where-Object { $_.Project -eq $project -and $_.WorkingDir -and (Get-ComparablePath $_.WorkingDir) -ne $here })
}

# The services the smoke reaches that do not run in the environment, by name.
function Get-MissingEnvServices {
    $running = @(Get-ProjectContainers $project | Where-Object { $_.State -eq 'running' } | ForEach-Object { $_.Service })
    @($smokeServices | Where-Object { $running -notcontains $_.Name } | ForEach-Object { $_.Name })
}

# What run.mjs printed: a "STEP i/n #k <name>" line as each step starts, "SMOKE TEST FAILED at
# "<step>": <error>" and its stack, or "SMOKE TEST PASSED".
function Get-SmokeSummary([string]$output) {
    $lines = @($output -split "`r?`n")
    $steps = @($lines | Where-Object { $_ -match '^\[[^\]]+\] STEP \d+/\d+ ' })
    $failedAt = $null; $errorText = $null; $where = $null
    for ($i = 0; $i -lt $lines.Count; $i++) {
        if ($lines[$i] -match '^\[[^\]]+\] SMOKE TEST FAILED at "(.*?)": (.*)$') {
            $failedAt = $Matches[1]
            $errorText = $Matches[2]
            $rest = if ($i + 1 -lt $lines.Count) { @($lines[($i + 1)..($lines.Count - 1)]) } else { @() }
            $where = @($rest | Where-Object { $_ -match 'smoke[\\/]run\.mjs:\d+' } | Select-Object -First 1)
            break
        }
    }
    [pscustomobject]@{
        Started = $steps.Count
        Passed = $(if ($failedAt -and $steps.Count) { $steps.Count - 1 } else { $steps.Count })
        FailedAt = $failedAt
        Error = $errorText
        Where = $(if ($where) { $where[0].Trim() })
        Ok = [bool]($lines | Where-Object { $_ -match '\] SMOKE TEST PASSED$' })
    }
}

# --- the plan ---------------------------------------------------------------------------------

$services = Get-ComposeServices
$project = Get-ComposeProject
$lockName = "spelaionssh-testenv-$project"
$smokeServices = @(Get-SmokeServices $services)
$composeBase = @('compose', '-f', $composeFile)
# The environment's variables (its test.env): its ports, keys and compose project, for run.mjs.
$envVariables = [ordered]@{}
if ($TestEnv) {
    if ($null -eq (Read-TestEnv $TestEnv)) {
        Write-Host "ERROR: no environment '$TestEnv' in $(Get-TestEnvHome): bring it up first (scripts\testenv.ps1 up -Name $TestEnv)" -ForegroundColor Red
        exit 2
    }
    $envVariables = Read-TestEnvVariables $TestEnv
    if ($KeepContainers -or $RemoveKeptContainers) {
        Write-Host 'ERROR: -KeepContainers and -RemoveKeptContainers are for the services this script starts; with -TestEnv it starts none (scripts\testenv.ps1 brings the environment up and down)' -ForegroundColor Red
        exit 2
    }
}

$smokeArguments = @($SmokeArgs | Where-Object { $null -ne $_ })
$listOnly = $smokeArguments -contains '--list'

$runStart = Get-Date
$runStamp = $runStart.ToString('yyyyMMdd-HHmmss')
$buildLog = Join-Path $stateDir "build-$runStamp.log"
$smokeLog = Join-Path $stateDir "smoke-$runStamp.log"
$artifacts = Join-Path $stateDir "artifacts-$runStamp"
$runTemp = Join-Path $stateDir "tmp-$runStamp"
$cdpPort = if ($NoBuild) { Get-BuiltCdpPort } else { Select-CdpPort }
$tempEnvironment = @{ TEMP = $runTemp; TMP = $runTemp; SMOKE_CDP_PORT = "$cdpPort" }
# What run.mjs is started with: the app this script built, the run's own artifacts folder, and
# the compose project whose target the local containers' step opens.
$smokeEnvironment = @{ SMOKE_APP = $appExe; SMOKE_ARTIFACTS = $artifacts; SMOKE_COMPOSE_PROJECT = $project; TEMP = $runTemp; TMP = $runTemp; SMOKE_CDP_PORT = "$cdpPort" }
# An environment's own servers: its SMOKE_* variables (ports, keys), over any of this shell's
# (another environment's test.env loaded here must not point the smoke at that one's servers).
foreach ($k in @($envVariables.Keys)) {
    if ($k -like 'SMOKE_*' -and -not $smokeEnvironment.ContainsKey($k)) { $smokeEnvironment[$k] = $envVariables[$k] }
}

# run.mjs prints UTF-8 (the interface's texts); the console shows it only in this code page.
$oldEncoding = [Console]::OutputEncoding
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)

if ($DryRun) {
    $branch = (Invoke-Program -File 'git' -Arguments @('-C', $root, 'rev-parse', '--abbrev-ref', 'HEAD') -Quiet).Output.Trim()
    $commit = (Invoke-Program -File 'git' -Arguments @('-C', $root, 'rev-parse', '--short', 'HEAD') -Quiet).Output.Trim()
    Write-Host "Dry run: nothing is built, started, run or removed, and no run lock is taken."
    Write-Host "Repository: $root ($branch at $commit)"
    Write-Phase 'Before anything'
    Write-Host "  takes the lock of compose project '$project' (mutex Global\$lockName) and this checkout's ($(Get-CheckoutLockName)): if another run holds either, stops at once."
    $earlier = Read-RunFile
    if ($null -eq $earlier) {
        Write-Host "  no $runFile`: no interrupted run to clean up."
    } elseif (Test-RunAlive $earlier) {
        Write-Host "  $runFile belongs to a run still going (pid $($earlier.Pid)): a real run now would stop."
    } else {
        Write-Host "  $runFile is from a run that was killed (pid $($earlier.Pid), started $($earlier.Start)):"
        Write-Host "    its cleanup is finished first: its leftover processes, the containers and networks it created"
        Write-Host "    (by the rules below, from its own record) and its temporary folder."
    }
    Write-Phase 'Build'
    if ($listOnly) {
        Write-Host "  none: --list only prints the steps"
    } elseif ($NoBuild) {
        Write-Host "  -NoBuild: reuse $appExe"
        $b = Test-BuildRecord
        switch ($b.State) {
            'same' { Write-Host "  $($b.Message)" }
            'stale' {
                if ($AllowStaleBuild) { Write-Host "  STALE: $($b.Message); -AllowStaleBuild: runs anyway and the summary warns" -ForegroundColor Yellow }
                else { Write-Host "  STALE: $($b.Message); a real run refuses (build again, or -AllowStaleBuild)" -ForegroundColor Red }
            }
            'unknown' { Write-Host "  WARNING: $($b.Message); a real run goes on and the summary warns" -ForegroundColor Yellow }
        }
    } else {
        Write-Host "  in apps\desktop, CARGO_BUILD_JOBS=$($BuildJobs): npm run smoke:build (the debug app, $appExe), SMOKE_CDP_PORT=$cdpPort"
        Write-Host "  records the commit and the working tree it built in $buildFile (now: $(Format-TreeState (Get-TreeState)))"
        Write-Host "  log: $buildLog"
    }
    if (-not $listOnly -and $TestEnv) {
        Write-Phase "Services: environment '$TestEnv' (compose project '$project', $(Get-TestEnvDir $TestEnv))"
        Write-Host "  starts, changes and removes nothing of it; checks that these run there:"
        foreach ($s in $smokeServices) { Write-Host "    $($s.Name): run.mjs names its port $($s.Port)" }
        Write-Host "  the smoke gets its variables: $(@($envVariables.Keys | Where-Object { $_ -like 'SMOKE_*' }) -join ' ')"
        if ((Get-Command docker -ErrorAction SilentlyContinue) -and ((Invoke-Program -File 'docker' -Arguments @('info', '--format', '{{.ServerVersion}}') -Quiet).Code -eq 0)) {
            $missing = @(Get-MissingEnvServices)
            if ($missing.Count) { Write-Host "  NOT RUNNING now: $($missing -join ' '): a real run stops (scripts\testenv.ps1 up -Name $TestEnv)" -ForegroundColor Red }
        } else {
            Write-Host "  Docker is not reachable now: a real run stops before starting anything."
        }
        Write-Phase 'Cleanup rules (always, also after a failure or Ctrl+C)'
        Write-Host "  no container or network is removed: the environment is scripts\testenv.ps1's."
        Write-Host "  temporary folder: the build and the smoke get $runTemp as TEMP and TMP, removed afterwards."
    }
    if (-not $listOnly -and -not $TestEnv) {
        Write-Phase "Services (compose project '$project')"
        Write-Host "  records what exists now in $runFile, so a killed run can be cleaned up by the next one"
        Write-Host "  docker compose -f testing/docker/compose.yaml up -d --build --wait $(($smokeServices | ForEach-Object { $_.Name }) -join ' ')"
        foreach ($s in $smokeServices) { Write-Host "    $($s.Name)$(if ($s.Profiles.Count) { " (profile $($s.Profiles -join ', '))" }): run.mjs names its port $($s.Port)" }
        Write-Host "  refused when the project's containers were brought up from another folder than $(Split-Path -Parent $composeFile)"
        Write-Phase 'Cleanup rules (always, also after a failure or Ctrl+C)'
        if ($KeepContainers) {
            Write-Host "  -KeepContainers: containers and networks this run creates stay, recorded in $keptFile"
        } else {
            Write-Host "  containers: every container is recorded before the start (docker ps -a). Afterwards only"
            Write-Host "    project '$project' containers that did not exist then (or that $keptFile lists"
            Write-Host "    with the same id) are removed, by service name: docker compose ... rm -s -f -v <names>."
            Write-Host "    A service that had a container before is never named. Nothing is removed when the list is"
            Write-Host "    empty, and the removal is refused if a named service has any container not created by"
            Write-Host "    this script. Never 'docker compose down'; no other project is ever touched."
            Write-Host "  containers that existed stopped and that the run started are stopped again (docker stop <id>)."
            Write-Host "  networks: project networks that did not exist before are removed (docker refuses one in use)."
        }
        Write-Host "  temporary folder: the build and the smoke get $runTemp as TEMP and TMP, removed afterwards;"
        Write-Host "    the tmp-* folders earlier runs here could not remove go too. %TEMP% is never looked at."
        if ($KeepArtifacts) {
            Write-Host "  -KeepArtifacts: the run's screenshots and logs stay."
        } else {
            Write-Host "  artifacts: $artifacts (screenshots, run.mjs's log) is removed when the smoke passes, kept when it does not."
            Write-Host "  logs: only the last $logsKept build-*.log, smoke-*.log and artifacts-* in $stateDir stay."
        }
        $ours = @((Read-Kept).Containers)
        if ($ours.Count) { Write-Host "  kept by an earlier -KeepContainers run: $(($ours | ForEach-Object { $_.Service }) -join ' ')" }
        $dockerUp = (Get-Command docker -ErrorAction SilentlyContinue) -and ((Invoke-Program -File 'docker' -Arguments @('info', '--format', '{{.ServerVersion}}') -Quiet).Code -eq 0)
        if ($dockerUp) {
            $now = @(Get-Containers)
            $mine = @($now | Where-Object { $_.Project -eq $project })
            Write-Host "  now: $($now.Count) containers on this machine, $($mine.Count) of them in '$project' (these would be kept)."
            $foreign = @(Get-ForeignContainers $now)
            if ($foreign.Count) { Write-Host "  REFUSED now: '$project' was brought up from $($foreign[0].WorkingDir); a real run stops (use -TestEnv)" -ForegroundColor Red }
        } else {
            Write-Host "  Docker is not reachable now: a real run stops before starting anything."
        }
    }
    Write-Phase 'Smoke'
    Write-Host "  in apps\desktop: $([FullSmokeProcess]::CommandLine('node', @('smoke/run.mjs') + $smokeArguments))"
    Write-Host "  with SMOKE_APP=$appExe SMOKE_ARTIFACTS=$artifacts SMOKE_COMPOSE_PROJECT=$project TEMP=TMP=$runTemp SMOKE_CDP_PORT=$cdpPort$(if ($TestEnv) { " and environment '$TestEnv''s SMOKE_* variables" })"
    $holder = Get-PortListener $cdpPort
    if ($holder) { Write-Host "  port $cdpPort is in use by $($holder): a real run refuses to start" -ForegroundColor Red }
    Write-Host "  log: $smokeLog; summary: $summaryFile"
    # run.mjs --list starts nothing: it checks the step names and prints what would run.
    $selection = @($smokeArguments | Where-Object { $_ -ne '--list' })
    $list = Invoke-Program -File 'node' -Arguments (@('smoke/run.mjs', '--list') + $selection) -WorkDir $desktop -Quiet
    if ($list.Code -ne 0) {
        Write-Host "  run.mjs --list failed (exit code $($list.Code)):" -ForegroundColor Red
        Write-Host $list.Output
        [Console]::OutputEncoding = $oldEncoding
        exit 2
    }
    if ($selection.Count) {
        Write-Host '  run.mjs --list with these arguments:'
        foreach ($line in ($list.Output.TrimEnd() -split "`r?`n")) { Write-Host "    $line" }
    } else {
        $count = @($list.Output -split "`r?`n" | Where-Object { $_ -match '^\s*\d+\s{2}' }).Count
        Write-Host "  all $count steps (node smoke/run.mjs --list prints them)"
    }
    [Console]::OutputEncoding = $oldEncoding
    exit 0
}

# --- the run ----------------------------------------------------------------------------------

New-Item -ItemType Directory -Force -Path $stateDir | Out-Null
$checkoutLock = Enter-NamedLock (Get-CheckoutLockName)
if ($null -eq $checkoutLock) {
    Write-Host "ERROR: another full-smoke run is going in this checkout ($root): two would share target\full-smoke. Wait for it to end." -ForegroundColor Red
    [Console]::OutputEncoding = $oldEncoding
    exit 3
}
$lock = Enter-TestEnvLock $project
if ($null -eq $lock) {
    Exit-TestEnvLock $checkoutLock
    Write-Host "ERROR: compose project '$project' is in use: a full-smoke run on it, or scripts\testenv.ps1 bringing it up or down (it holds the lock $lockName)." -ForegroundColor Red
    Write-Host "Two runs would use the same servers and remove each other's containers. Wait for it to end, or run against an environment of your own (-TestEnv, testing/docker/README.md)." -ForegroundColor Red
    [Console]::OutputEncoding = $oldEncoding
    exit 3
}
if ($lock.Abandoned) { $notes.Add('the run lock was abandoned: an earlier run ended without its cleanup') }

$times = [ordered]@{}
$summary = New-Object System.Collections.Generic.List[string]
$smokeResult = $null
$exitCode = 1
$started = $false            # whether this run may have created or started containers
$recordWritten = $false      # whether run.json is this run's
$before = @()
$beforeNetworks = @()
$failedEarly = $false        # whether the catch below ran: not a Ctrl+C
$smokeStart = $null
$oldJobs = $env:CARGO_BUILD_JOBS

# run.json: what existed before this run, so that the next run can finish this one's cleanup
# if this one is killed (a killed process never reaches `finally`).
function Save-RunFile {
    $state = [pscustomobject]@{
        Pid = $PID
        Start = $runStart.ToString('o')
        Project = $project
        KeepContainers = [bool]$KeepContainers
        Started = $started
        Containers = @($before)
        Networks = @($beforeNetworks)
        TempDir = $runTemp
    }
    ConvertTo-Json $state -Depth 4 | Set-Content -LiteralPath $runFile -Encoding UTF8
    $script:recordWritten = $true
}

function Write-Summary([string]$text, [string]$color = 'Gray') {
    $summary.Add($text)
    Write-Host $text -ForegroundColor $color
}

try {
    # A killed run's leftovers first, or this run would count its containers as existing.
    Complete-InterruptedRun

    if ($RemoveKeptContainers) {
        # Everything there now counts as existing before, except what kept.json lists.
        Write-Phase 'Removing the containers earlier -KeepContainers runs left'
        Remove-RunContainers -Before @(Get-Containers) -BeforeNetworks @(Get-ProjectNetworks $project) -Keep $false -Log $smokeLog
        $exitCode = 0
        return
    }

    # Everything a run needs, checked before anything is built or started.
    $missing = @('node', 'docker', 'git' | Where-Object { -not (Get-Command $_ -ErrorAction SilentlyContinue) })
    if (-not $NoBuild) { $missing += @('npm', 'cargo' | Where-Object { -not (Get-Command $_ -ErrorAction SilentlyContinue) }) }
    if ($missing.Count) { throw "not on the PATH: $($missing -join ', ')" }

    # Step names are checked before the build: a typo should not cost one. --list starts nothing.
    if (-not $listOnly -and $smokeArguments.Count) {
        $check = Invoke-Program -File 'node' -Arguments (@('smoke/run.mjs', '--list') + $smokeArguments) -WorkDir $desktop -Quiet
        if ($check.Code -ne 0) {
            Write-Host $check.Output
            $exitCode = $check.Code
            throw "run.mjs --list rejected the arguments (exit code $($check.Code))"
        }
    }

    if ($NoBuild -and -not $listOnly) {
        if (-not (Test-Path -LiteralPath $appExe)) { throw "-NoBuild, but there is no $appExe" }
        $b = Test-BuildRecord
        switch ($b.State) {
            'same' { Add-Content -LiteralPath $smokeLog -Encoding UTF8 -Value $b.Message }
            'stale' {
                if (-not $AllowStaleBuild) { throw "-NoBuild, but $($b.Message). Build again (without -NoBuild), or add -AllowStaleBuild to test that build anyway" }
                $notes.Add("WARNING, STALE BUILD (-AllowStaleBuild): $($b.Message)")
            }
            'unknown' { $notes.Add("WARNING: $($b.Message)") }
        }
    }

    if (-not $listOnly) {
        $holder = Get-PortListener $cdpPort
        if ($holder) { throw "WebView2's debugging port $cdpPort is in use by $($holder): the smoke would drive that app instead of its own. Close it, or build with another SMOKE_CDP_PORT" }
        Save-RunFile
        Remove-OldTempFolders $runTemp
        New-Item -ItemType Directory -Force -Path $runTemp | Out-Null
    }

    if (-not $NoBuild -and -not $listOnly) {
        # A build that fails or is stopped leaves the app in between: no record.
        if (Test-Path -LiteralPath $buildFile) { Remove-Item -LiteralPath $buildFile -Force }
        $treeBefore = Get-TreeState
        Write-Phase "The app the smoke drives: npm run smoke:build (CARGO_BUILD_JOBS=$BuildJobs)"
        # The jobs cap keeps Windows' paging file from running out while other sessions build.
        $env:CARGO_BUILD_JOBS = "$BuildJobs"
        $times['app (npm run smoke:build)'] = (Invoke-Checked -What 'npm run smoke:build' -File (Get-NodeTool 'npm') -Arguments @('run', 'smoke:build') -WorkDir $desktop -Log $buildLog -Environment $tempEnvironment).Seconds
        $treeAfter = Get-TreeState
        if ($treeAfter.Head -ne $treeBefore.Head -or $treeAfter.DirtyHash -ne $treeBefore.DirtyHash) {
            $notes.Add("WARNING: the working tree changed during the build (from $(Format-TreeState $treeBefore) to $(Format-TreeState $treeAfter)); build.json records the second")
        }
        $record = [pscustomobject]@{
            Head = $treeAfter.Head
            Dirty = $treeAfter.Dirty
            DirtyFiles = @($treeAfter.DirtyFiles)
            DirtyHash = $treeAfter.DirtyHash
            AppWriteTicks = Get-AppWriteTicks
            CdpPort = $cdpPort
            Built = (Get-Date).ToString('o')
        }
        ConvertTo-Json $record -Depth 3 | Set-Content -LiteralPath $buildFile -Encoding UTF8
    }

    if (-not $listOnly -and $TestEnv) {
        Write-Phase "Services: environment '$TestEnv' (compose project '$project'), used as it is"
        if ((Invoke-Program -File 'docker' -Arguments @('info', '--format', '{{.ServerVersion}}') -Quiet).Code -ne 0) { throw 'Docker is not running' }
        $missing = @(Get-MissingEnvServices)
        if ($missing.Count) { throw "environment '$TestEnv' does not run $($missing -join ' '): scripts\testenv.ps1 status -Name $TestEnv says why, and up -Name $TestEnv starts it" }
        Add-Content -LiteralPath $smokeLog -Encoding UTF8 -Value "Environment '$TestEnv' (compose project $project, $(Get-TestEnvDir $TestEnv)), its services running: $(($smokeServices | ForEach-Object { $_.Name }) -join ' ')"
    }
    if (-not $listOnly -and -not $TestEnv) {
        Write-Phase "Services (compose project '$project'): $(($smokeServices | ForEach-Object { $_.Name }) -join ' ')"
        if ((Invoke-Program -File 'docker' -Arguments @('info', '--format', '{{.ServerVersion}}') -Quiet).Code -ne 0) { throw 'Docker is not running' }
        $before = @(Get-Containers)
        $foreign = @(Get-ForeignContainers $before)
        if ($foreign.Count) {
            throw "compose project '$project' was brought up from $($foreign[0].WorkingDir): an up here would recreate its containers, with this checkout's keys, under whoever uses them. Run against an environment instead: -TestEnv <name> (scripts\testenv.ps1, testing/docker/README.md)"
        }
        $beforeNetworks = @(Get-ProjectNetworks $project)
        Add-Content -LiteralPath $smokeLog -Encoding UTF8 -Value (@('Containers before the run:') + @($before | ForEach-Object { "  $($_.Id.Substring(0, 12)) $($_.Name) $($_.State) $($_.Project)/$($_.Service)" }))
        $started = $true
        # Recorded before `up`, so that a run killed during it is cleaned up by the next one.
        Save-RunFile
        $watch = [Diagnostics.Stopwatch]::StartNew()
        if ($smokeServices.Count) {
            # Named services are started whatever their profile, with what they depend on.
            Invoke-Checked -What 'docker compose up' -File 'docker' -Log $smokeLog -Arguments ($composeBase + @('up', '-d', '--build', '--wait') + @($smokeServices | ForEach-Object { $_.Name })) | Out-Null
        }
        $times['services (compose up)'] = $watch.Elapsed.TotalSeconds
    }

    $shown = @($smokeArguments | ForEach-Object { if ($_ -match '\s') { '"' + $_ + '"' } else { $_ } }) -join ' '
    Write-Phase "Smoke: node smoke/run.mjs $shown"
    $smokeStart = Get-Date
    $smokeResult = Invoke-Program -File 'node' -Arguments (@('smoke/run.mjs') + $smokeArguments) -WorkDir $desktop -Log $smokeLog -Environment $smokeEnvironment
    $times['smoke'] = $smokeResult.Seconds
    $exitCode = $smokeResult.Code
} catch {
    $failedEarly = $true
    Write-Host ''
    Write-Host "ERROR: $($_.Exception.Message)" -ForegroundColor Red
    $notes.Add("stopped early: $($_.Exception.Message)")
} finally {
    # Also reached on Ctrl+C. A second Ctrl+C here would stop the cleanup itself.
    Write-Phase 'Cleaning up (do not press Ctrl+C)'
    $env:CARGO_BUILD_JOBS = $oldJobs
    if ($null -eq $smokeResult -and $smokeStart) { Stop-LeftoverApp $smokeStart }
    # Ctrl+C leaves Invoke-Program without a result: say so, or the summary reads like a stop for
    # another reason.
    if ($null -eq $smokeResult -and $smokeStart -and -not $failedEarly) { $notes.Add('interrupted during the smoke (Ctrl+C): no verdict') }
    $containersClean = $true
    if ($started) {
        try { Remove-RunContainers -Before $before -BeforeNetworks $beforeNetworks -Keep ([bool]$KeepContainers) -Log $smokeLog }
        catch { $containersClean = $false; $notes.Add("container cleanup failed: $($_.Exception.Message)") }
    }
    if (-not $RemoveKeptContainers -and -not $listOnly) { Remove-RunTempFolder $runTemp }
    $passed = $false
    $s = $null
    if ($smokeResult) {
        $s = Get-SmokeSummary $smokeResult.Output
        $passed = [bool]($s.Ok -and $smokeResult.Code -eq 0 -and -not $s.FailedAt)
    }
    if (-not $KeepArtifacts -and -not $RemoveKeptContainers) {
        if ($passed -or ($listOnly -and $smokeResult -and $smokeResult.Code -eq 0)) { Remove-Artifacts $artifacts }
        Remove-OldLogs
    }
    # The record goes only once the containers are dealt with: if their cleanup failed, the next
    # run tries again from it.
    if ($recordWritten) {
        if ($containersClean) { Remove-Item -LiteralPath $runFile -Force -ErrorAction SilentlyContinue }
        else { $notes.Add("kept $runFile`: the next run finishes this cleanup (start Docker first)") }
    }

    Write-Phase 'Summary'
    foreach ($k in $times.Keys) { Write-Summary ('  {0,-36} {1}' -f $k, (Format-Duration $times[$k])) }
    if ($s -and -not $listOnly) {
        if ($s.FailedAt) {
            Write-Summary "  FAILED: $($s.Passed) steps passed, then `"$($s.FailedAt)`" failed" 'Red'
            if ($s.Error) { Write-Summary "    $($s.Error)" }
            if ($s.Where) { Write-Summary "    $($s.Where)" }
            Write-Summary "    screenshots and run.mjs's log: $artifacts"
        } elseif ($passed) {
            Write-Summary "  PASSED: $($s.Passed) steps" 'Green'
        } else {
            Write-Summary "  run.mjs ended with exit code $($smokeResult.Code) after $($s.Started) steps" $(if ($smokeResult.Code) { 'Red' } else { 'Gray' })
        }
    }
    if (Test-Path -LiteralPath $buildLog) { Write-Summary "  build log: $buildLog" }
    if (Test-Path -LiteralPath $smokeLog) { Write-Summary "  smoke log: $smokeLog" }
    if ($removed.Count) { Write-Summary '  removed:'; foreach ($r in $removed) { Write-Summary "    $r" } } else { Write-Summary '  removed: nothing' }
    foreach ($n in $notes) { Write-Summary "  $n" $(if ($n -like 'WARNING*' -or $n -like 'REFUSED*') { 'Yellow' } else { 'Gray' }) }
    try {
        $head = @("full-smoke.ps1 run of $($runStart.ToString('yyyy-MM-dd HH:mm:ss')), exit code $exitCode",
            "arguments: $(@($PSBoundParameters.Keys | Where-Object { $_ -ne 'SmokeArgs' } | ForEach-Object { "-$_" }) -join ' ') $([FullSmokeProcess]::CommandLine('run.mjs', $smokeArguments))", '')
        [IO.File]::WriteAllLines($summaryFile, [string[]]($head + $summary), (New-Object System.Text.UTF8Encoding($false)))
        Write-Host "  (this summary is also in $summaryFile)"
    } catch { Write-Host "  could not write $summaryFile`: $($_.Exception.Message)" }
    [Console]::OutputEncoding = $oldEncoding
    Exit-TestEnvLock $lock
    Exit-TestEnvLock $checkoutLock
}
exit $exitCode
