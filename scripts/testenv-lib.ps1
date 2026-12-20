# What scripts\testenv.ps1 and scripts\full-smoke.ps1 agree on about an environment of
# testing/docker: where it lives, its compose project, its record and variables, and its lock.
# Dot-sourced by both; it defines functions and runs nothing.
#
# Pure ASCII on purpose: Windows PowerShell 5.1 reads a UTF-8 file without a BOM as the ANSI
# code page.

# The folder every environment lives in: SPELAION_TESTENV_HOME, or .spelaionssh-testenv in the
# home folder. Never inside a worktree, which archiving a session deletes with its ignored
# files; never under AppData, which a packaged app may see a private copy of, and Docker
# Desktop then could not mount.
function Get-TestEnvHome {
    if ($env:SPELAION_TESTENV_HOME) { return $env:SPELAION_TESTENV_HOME }
    $userHome = [Environment]::GetFolderPath('UserProfile')
    if (-not $userHome) { $userHome = $HOME }
    return (Join-Path $userHome '.spelaionssh-testenv')
}

# A name is lowercase letters, digits and dashes, as a compose project's is: "testing" (the
# shared one, compose project spelaionssh-testing) or a worktree's ("ssh-267").
function Assert-TestEnvName([string]$name) {
    if ($name -notmatch '^[a-z0-9][a-z0-9-]{0,39}$') {
        throw "an environment's name is 1 to 40 lowercase letters, digits and dashes, starting with a letter or digit: '$name' is not"
    }
}

function Get-TestEnvDir([string]$name) {
    Assert-TestEnvName $name
    return (Join-Path (Get-TestEnvHome) $name)
}

function Get-TestEnvProject([string]$name) {
    Assert-TestEnvName $name
    return "spelaionssh-$name"
}

# Its copy of testing/docker, and the generated keys in it.
function Get-TestEnvDockerDir([string]$name) { return (Join-Path (Join-Path (Get-TestEnvDir $name) 'testing') 'docker') }
function Get-TestEnvKeysDir([string]$name) { return (Join-Path (Get-TestEnvDockerDir $name) 'keys') }
function Get-TestEnvVariablesFile([string]$name) { return (Join-Path (Get-TestEnvDir $name) 'test.env') }

# environment.json: Name, Project, Ports, Kube, Source, Commit, Updated; $null when there is none.
function Read-TestEnv([string]$name) {
    $file = Join-Path (Get-TestEnvDir $name) 'environment.json'
    if (-not (Test-Path -LiteralPath $file)) { return $null }
    try { return Get-Content -LiteralPath $file -Raw | ConvertFrom-Json }
    catch { throw "cannot read $file ($($_.Exception.Message)): look at it, or bring the environment down with -Force and up again" }
}

# Every environment recorded under the home folder.
function Get-TestEnvs {
    $dir = Get-TestEnvHome
    if (-not (Test-Path -LiteralPath $dir)) { return }
    foreach ($d in @(Get-ChildItem -LiteralPath $dir -Directory | Sort-Object Name)) {
        if ($d.Name -notmatch '^[a-z0-9][a-z0-9-]{0,39}$') { continue }
        $record = Read-TestEnv $d.Name
        if ($record) { $record }
    }
}

# test.env of an environment, as an ordered table of variable to value.
function Read-TestEnvVariables([string]$name) {
    $file = Get-TestEnvVariablesFile $name
    if (-not (Test-Path -LiteralPath $file)) { throw "$file is missing: bring the environment up (scripts\testenv.ps1 up -Name $name)" }
    $vars = [ordered]@{}
    foreach ($line in [IO.File]::ReadAllLines($file)) {
        if ($line -match '^\s*(#|$)') { continue }
        $k, $v = $line -split '=', 2
        $vars[$k.Trim()] = $v
    }
    return $vars
}

# A folder's path as compared with another: full, without a trailing separator, lowercase
# (Windows' paths ignore case; Docker writes the labels' paths as it was given them).
function Get-ComparablePath([string]$path) {
    if (-not $path) { return '' }
    try { $full = [IO.Path]::GetFullPath($path) } catch { $full = $path }
    return $full.TrimEnd('\', '/').ToLowerInvariant()
}

# The lock of a compose project: a named mutex that a smoke run (full-smoke.ps1) holds while it
# uses the project's servers, and that testenv.ps1 holds while it brings it up or down. So one
# smoke at a time uses an environment (they share its servers' state: a login's ~/.profile, the
# files a step leaves), smokes of different environments run at once, and nothing recreates an
# environment under a running smoke. Windows releases it when the process ends, also when it is
# killed. Global\ covers every session of this machine; Local\ is the fallback where Global\ is
# refused. Returns @{ Mutex; Abandoned; Name }, or $null when another process holds it.
function Enter-TestEnvLock([string]$project) { return (Enter-NamedLock "spelaionssh-testenv-$project") }

# A named mutex as Enter-TestEnvLock describes, under any name.
function Enter-NamedLock([string]$base) {
    foreach ($name in "Global\$base", "Local\$base") {
        try { $m = New-Object System.Threading.Mutex($false, $name) } catch [System.UnauthorizedAccessException] { continue }
        try {
            if ($m.WaitOne(0)) { return @{ Mutex = $m; Abandoned = $false; Name = $name } }
        } catch [System.Threading.AbandonedMutexException] {
            # Ours now; its last owner ended without releasing it (killed).
            return @{ Mutex = $m; Abandoned = $true; Name = $name }
        }
        $m.Dispose()
        return $null
    }
    throw "could not create the lock $base"
}

function Exit-TestEnvLock($lock) {
    if ($null -eq $lock) { return }
    $lock.Mutex.ReleaseMutex()
    $lock.Mutex.Dispose()
}

# A native program run to the end with its output captured, stdout and stderr together. Under
# ErrorActionPreference Stop, Windows PowerShell 5.1 turns a redirected stderr line into a
# terminating error: here the preference is Continue and those records become text.
function Invoke-NativeCaptured {
    param([string]$File, [string[]]$Arguments = @())
    $ErrorActionPreference = 'Continue'
    $out = & $File @Arguments 2>&1 | ForEach-Object { if ($_ -is [System.Management.Automation.ErrorRecord]) { $_.Exception.Message } else { "$_" } }
    return @{ Code = $LASTEXITCODE; Output = (@($out) -join "`n") }
}

# The containers of a compose project: Id, Name, State, Service, Health ("" without a check),
# WorkingDir (the folder `up` ran in). Read as JSON: Windows PowerShell 5.1 passes a native
# program's argument with double quotes in it wrongly, so no {{.Label "..."}} template.
function Get-ProjectContainers([string]$project) {
    $r = Invoke-NativeCaptured -File 'docker' -Arguments @('ps', '-a', '--no-trunc', '--filter', "label=com.docker.compose.project=$project", '--format', '{{json .}}')
    if ($r.Code -ne 0) { throw "docker ps failed (exit code $($r.Code)): $($r.Output)" }
    foreach ($line in ($r.Output -split "`r?`n")) {
        if ($line -notmatch '^\s*\{') { continue }
        $c = $line | ConvertFrom-Json
        # "key=value,key=value"; a value may hold a comma, a key never holds "=".
        $labels = @{}
        foreach ($pair in ("$($c.Labels)" -split ',(?=[A-Za-z0-9._-]+=)')) {
            $k, $v = $pair -split '=', 2
            if ($k) { $labels[$k] = "$v" }
        }
        $health = ''
        if ("$($c.Status)" -match '\((healthy|unhealthy|health: starting)\)') { $health = $Matches[1] }
        $service = ''; if ($labels.ContainsKey('com.docker.compose.service')) { $service = $labels['com.docker.compose.service'] }
        $dir = ''; if ($labels.ContainsKey('com.docker.compose.project.working_dir')) { $dir = $labels['com.docker.compose.project.working_dir'] }
        [pscustomobject]@{ Id = "$($c.ID)"; Name = "$($c.Names)"; State = "$($c.State)"; Service = $service; Health = $health; WorkingDir = $dir }
    }
}
