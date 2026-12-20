<#
.SYNOPSIS
Brings up, shows and removes environments of testing/docker: copies of it with a name, a compose
project, host ports and keys of their own, which live outside every worktree (SSH-267).

.DESCRIPTION
  scripts\testenv.ps1 up     -Name <name> [-Ports <three digits>] [-Kube] [-Force]
  scripts\testenv.ps1 down   -Name <name> [-Purge] [-Force]
  scripts\testenv.ps1 status [-Name <name>]
  scripts\testenv.ps1 env    [-Name <name>]
  scripts\testenv.ps1 list

An environment lives in <home>\<name> (home: SPELAION_TESTENV_HOME, or .spelaionssh-testenv in
the home folder), never inside a worktree: archiving a session deletes its worktree with its
ignored files, and the containers would lose the keys they mount. It holds:
  testing\docker\     a copy of this checkout's testing/docker, made by `up`, with its keys\
  crates\...\ppk\     the public halves of the transport's PuTTY test keys, which keys\ lets in
  environment.json    its name, compose project, ports, and the checkout and commit of its last `up`
  test.env            the variables of the tests (testing/docker/README.md) and of the smoke test
                      (SMOKE_*) for this environment, ready to load

Its compose project is spelaionssh-<name>. "testing" is the shared one: compose project
spelaionssh-testing, on testing/docker's default ports (242xx), which test.env in the repository
names. Any other name is a copy of its own (a worktree's, named after its item: "ssh-267"), on
ports 250xx to 299xx unless -Ports says which: -Ports 251 puts bastion1 on 127.0.0.1:25121 and
the target on 127.0.0.1:25122.

up      Copies testing/docker (the files git tracks or would add, never keys\), then
        `docker compose up -d --build --wait` in the copy, with --profile kube when -Kube (or
        when an earlier `up` of it had -Kube). Keys are made once and kept by every later `up`.
        Refused when the environment was last brought up from another checkout that still
        exists and its containers are there, unless -Force: `up` from another checkout is what
        recreated the servers, with other keys, under a running smoke test.
down    `docker compose down -v --rmi local` of its project: its containers, networks, volumes
        and the images built for it. Its folder and keys stay unless -Purge. "testing", and an
        environment last brought up from another checkout that still exists, need -Force.
status  Its record and each container's state and health, and the k3s pods stuck Pending when
        it has the cluster. Exit code 1 when a service is not running and healthy.
env     The path of its test.env and how to load it.
list    Every environment, with its ports and how many of its containers run.

up and down take the environment's lock, which a smoke run of it (full-smoke.ps1 -TestEnv)
holds: neither starts while a smoke test uses the environment. status, env and list take the
name from -Name, else SPELAION_TESTENV, else "testing".

.EXAMPLE
powershell -NoProfile -File scripts\testenv.ps1 up -Name ssh-267
.EXAMPLE
powershell -NoProfile -File scripts\testenv.ps1 up -Name testing -Kube
.EXAMPLE
powershell -NoProfile -File scripts\testenv.ps1 down -Name ssh-267 -Purge
#>
# Pure ASCII on purpose: Windows PowerShell 5.1 reads a UTF-8 file without a BOM as the ANSI
# code page.
[CmdletBinding(PositionalBinding = $false)]
param(
    [Parameter(Position = 0, Mandatory = $true)][ValidateSet('up', 'down', 'status', 'env', 'list')][string]$Action,
    [string]$Name,
    [string]$Ports,
    [switch]$Kube,
    [switch]$Purge,
    [switch]$Force
)

Set-StrictMode -Version 2
$ErrorActionPreference = 'Stop'

. (Join-Path $PSScriptRoot 'testenv-lib.ps1')

$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$sharedName = 'testing'
$defaultPorts = '242'
# Where a copy of its own looks for free ports: 250xx to 299xx.
$firstAutoPorts = 250
$lastAutoPorts = 299
$ppkPath = 'crates/spelaion-transport/tests/fixtures/ppk'

function Write-Phase([string]$text) { Write-Host ''; Write-Host "== $text" -ForegroundColor Cyan }

# The host ports compose.yaml publishes, as their last two digits and protocol: "21/tcp",
# "42/udp". Read from this checkout's compose.yaml, so a port added there is checked too.
function Get-PortSuffixes {
    $file = Join-Path $root 'testing\docker\compose.yaml'
    $found = foreach ($m in [regex]::Matches([IO.File]::ReadAllText($file), '\$\{SPELAION_TESTENV_PORTS:-\d{3}\}(\d\d):\d+(/udp|/tcp)?')) {
        $proto = 'tcp'
        if ($m.Groups[2].Value -eq '/udp') { $proto = 'udp' }
        "$($m.Groups[1].Value)/$proto"
    }
    return @($found | Sort-Object -Unique)
}

function Assert-Ports([string]$value) {
    if ($value -notmatch '^[1-6]\d\d$' -or [int]$value -gt 654) {
        throw "-Ports is the first three digits of the host's ports, 100 to 654 (242 is testing/docker's default): '$value' is not"
    }
}

# The ports Windows keeps for itself (Hyper-V, WinNAT): `netsh` lists them, in the system's
# language, as lines of two numbers.
$script:excludedRanges = @{}
function Get-ExcludedPortRanges([string]$proto) {
    if ($script:excludedRanges.ContainsKey($proto)) { return $script:excludedRanges[$proto] }
    $script:excludedRanges[$proto] = @(Read-ExcludedPortRanges $proto)
    return $script:excludedRanges[$proto]
}

function Read-ExcludedPortRanges([string]$proto) {
    if (-not (Get-Command netsh -ErrorAction SilentlyContinue)) { return }
    $r = Invoke-NativeCaptured -File 'netsh' -Arguments @('interface', 'ipv4', 'show', 'excludedportrange', "protocol=$proto")
    foreach ($line in ($r.Output -split "`r?`n")) {
        if ($line -match '^\s*(\d+)\s+(\d+)') { [pscustomobject]@{ Start = [int]$Matches[1]; End = [int]$Matches[2] } }
    }
}

# Why a prefix's ports cannot be used, or $null when they all can: one is listened on, or one
# is in a range Windows keeps.
function Get-PortsProblem([string]$prefix) {
    $excluded = @{ tcp = @(Get-ExcludedPortRanges 'tcp'); udp = @(Get-ExcludedPortRanges 'udp') }
    foreach ($suffix in Get-PortSuffixes) {
        $two, $proto = $suffix -split '/'
        $port = [int]"$prefix$two"
        foreach ($range in $excluded[$proto]) {
            if ($port -ge $range.Start -and $port -le $range.End) { return "$port/$proto is in a range Windows keeps ($($range.Start)-$($range.End))" }
        }
        if ($proto -eq 'tcp') {
            if (Get-Command Get-NetTCPConnection -ErrorAction SilentlyContinue) {
                $c = @(Get-NetTCPConnection -State Listen -LocalPort $port -ErrorAction SilentlyContinue)
                if ($c.Count) { return "something listens on $port/tcp (pid $($c[0].OwningProcess))" }
            }
        } elseif (Get-Command Get-NetUDPEndpoint -ErrorAction SilentlyContinue) {
            $c = @(Get-NetUDPEndpoint -LocalPort $port -ErrorAction SilentlyContinue)
            if ($c.Count) { return "something listens on $port/udp (pid $($c[0].OwningProcess))" }
        }
    }
    return $null
}

# The ports another environment has, by prefix.
function Get-PortsInUseByOthers([string]$name) {
    $taken = @{}
    foreach ($e in @(Get-TestEnvs)) { if ($e.Name -ne $name) { $taken["$($e.Ports)"] = "environment '$($e.Name)'" } }
    if ($name -ne $sharedName -and -not $taken.ContainsKey($defaultPorts)) { $taken[$defaultPorts] = "the shared environment '$sharedName' (testing/docker's default ports)" }
    return $taken
}

function Select-Ports([string]$name) {
    $taken = Get-PortsInUseByOthers $name
    for ($p = $firstAutoPorts; $p -le $lastAutoPorts; $p++) {
        if ($taken.ContainsKey("$p")) { continue }
        if ($null -eq (Get-PortsProblem "$p")) { return "$p" }
    }
    throw "no free ports from $($firstAutoPorts)xx to $($lastAutoPorts)xx: give -Ports"
}

# The checkout an environment was last brought up from, when it is not this one and still
# exists: another session may be using that environment.
function Get-OtherSource($record) {
    if ($null -eq $record -or -not $record.Source) { return $null }
    if ((Get-ComparablePath $record.Source) -eq (Get-ComparablePath $root)) { return $null }
    if (-not (Test-Path -LiteralPath $record.Source)) { return $null }
    return $record.Source
}

function Get-Name([switch]$Required) {
    if ($Name) { Assert-TestEnvName $Name; return $Name }
    if ($Required) { throw "$Action needs -Name: `"testing`" for the shared environment, or a name of its own (the item's, such as ssh-267)" }
    if ($env:SPELAION_TESTENV) { Assert-TestEnvName $env:SPELAION_TESTENV; return $env:SPELAION_TESTENV }
    return $sharedName
}

function Enter-Lock([string]$name) {
    $project = Get-TestEnvProject $name
    $lock = Enter-TestEnvLock $project
    if ($null -eq $lock) {
        throw "a smoke test is using environment '$name' (it holds the lock spelaionssh-testenv-$project): wait for it to end"
    }
    if ($lock.Abandoned) { Write-Host "  (the lock was abandoned: an earlier run ended without its cleanup)" }
    return $lock
}

function Invoke-Compose([string]$name, [string]$prefix, [string[]]$Arguments) {
    $dockerDir = Get-TestEnvDockerDir $name
    $file = Join-Path $dockerDir 'compose.yaml'
    $all = @('compose', '-f', $file, '-p', (Get-TestEnvProject $name)) + $Arguments
    Write-Host "> docker $($all -join ' ')" -ForegroundColor DarkGray
    $old = $env:SPELAION_TESTENV_PORTS
    $env:SPELAION_TESTENV_PORTS = $prefix
    $ErrorActionPreference = 'Continue'
    try {
        & docker @all | Out-Host
        return $LASTEXITCODE
    } finally {
        $env:SPELAION_TESTENV_PORTS = $old
    }
}

function Write-Record([string]$name, [string]$prefix, [bool]$withKube) {
    $commit = (Invoke-NativeCaptured -File 'git' -Arguments @('-C', $root, 'rev-parse', 'HEAD')).Output.Trim()
    $record = [pscustomobject]@{
        Name = $name
        Project = Get-TestEnvProject $name
        Ports = $prefix
        Kube = $withKube
        Source = $root
        Commit = $commit
        Updated = (Get-Date).ToString('o')
    }
    $file = Join-Path (Get-TestEnvDir $name) 'environment.json'
    [IO.File]::WriteAllText($file, (ConvertTo-Json $record), (New-Object System.Text.UTF8Encoding($false)))
}

# test.env of the environment: the repository's, with its ports and its keys' folder, and the
# smoke test's variables after them.
function Write-Variables([string]$name, [string]$prefix) {
    $keys = Get-TestEnvKeysDir $name
    $lines = New-Object System.Collections.Generic.List[string]
    foreach ($line in [IO.File]::ReadAllLines((Join-Path $root 'testing\docker\test.env'))) {
        if ($line -match '^SPELAION_TEST_KEYS=') { $lines.Add("SPELAION_TEST_KEYS=$keys"); continue }
        $lines.Add(($line -replace '^([A-Z0-9_]+=127\.0\.0\.1:)242(\d\d)$', "`${1}$prefix`${2}"))
    }
    $lines.Add("SMOKE_PORT=$($prefix)22")
    $lines.Add("SMOKE_HYBRID=127.0.0.1:$($prefix)70")
    $lines.Add("SMOKE_DOCKER=127.0.0.1:$($prefix)50")
    $lines.Add("SMOKE_KUBE=127.0.0.1:$($prefix)61")
    $lines.Add("SMOKE_K3S=127.0.0.1:$($prefix)60")
    $lines.Add("SMOKE_KEYS=$keys")
    $lines.Add("SMOKE_COMPOSE_PROJECT=$(Get-TestEnvProject $name)")
    [IO.File]::WriteAllLines((Get-TestEnvVariablesFile $name), [string[]]$lines, (New-Object System.Text.UTF8Encoding($false)))
}

# The copy of testing/docker: every file git tracks or would add there, written over the copy's
# own in place (a running container's bind mounts keep pointing at them), and the files the copy
# has that this checkout no longer has removed. keys\ is never copied nor removed.
function Copy-DockerFolder([string]$name) {
    $envDir = Get-TestEnvDir $name
    $r = Invoke-NativeCaptured -File 'git' -Arguments @('-C', $root, 'ls-files', '--cached', '--others', '--exclude-standard', '--', 'testing/docker', $ppkPath)
    if ($r.Code -ne 0) { throw "git ls-files failed: $($r.Output)" }
    $files = @($r.Output -split "`r?`n" | Where-Object { $_ } | Where-Object {
            ($_ -like 'testing/docker/*' -and $_ -notlike 'testing/docker/keys/*') -or ($_ -like "$ppkPath/*.pub")
        } | Where-Object { Test-Path -LiteralPath (Join-Path $root $_) -PathType Leaf })
    if (-not ($files -contains 'testing/docker/compose.yaml')) { throw "git lists no testing/docker/compose.yaml in $root" }
    $wanted = @{}
    foreach ($f in $files) {
        $to = Join-Path $envDir $f
        $wanted[(Get-ComparablePath $to)] = $true
        New-Item -ItemType Directory -Force -Path (Split-Path -Parent $to) | Out-Null
        Copy-Item -LiteralPath (Join-Path $root $f) -Destination $to -Force
    }
    $keys = Get-ComparablePath (Get-TestEnvKeysDir $name)
    foreach ($top in @((Get-TestEnvDockerDir $name), (Join-Path $envDir $ppkPath))) {
        if (-not (Test-Path -LiteralPath $top)) { continue }
        foreach ($f in @(Get-ChildItem -LiteralPath $top -Recurse -File)) {
            $p = Get-ComparablePath $f.FullName
            if ($p.StartsWith("$keys\") -or $p.StartsWith("$keys/")) { continue }
            if (-not $wanted.ContainsKey($p)) { Remove-Item -LiteralPath $f.FullName -Force }
        }
    }
    return $files.Count
}

# --- the actions ------------------------------------------------------------------------------

function Invoke-Up {
    $n = Get-Name -Required
    $project = Get-TestEnvProject $n
    $record = Read-TestEnv $n
    $containers = @(Get-ProjectContainers $project)

    $other = Get-OtherSource $record
    if ($other -and $containers.Count -and -not $Force) {
        throw "environment '$n' was brought up from ${other}, and its containers are there: another checkout's up would recreate them under whoever uses them. Use it as it is (scripts\testenv.ps1 env -Name $n), bring up one of your own with another name, or take it over with -Force"
    }
    # Containers of the project that `docker compose up` made in another folder: the shared
    # project brought up from a checkout before this script, or by hand.
    $envDocker = Get-ComparablePath (Get-TestEnvDockerDir $n)
    $foreign = @($containers | Where-Object { $_.WorkingDir -and (Get-ComparablePath $_.WorkingDir) -ne $envDocker })
    if ($foreign.Count -and -not $Force) {
        throw "compose project $project has containers brought up from $($foreign[0].WorkingDir), not from this environment's folder: an up here would recreate them, with other keys, under whoever uses them. -Force does it (testing/docker/README.md says how to move the shared one without changing its keys)"
    }

    if ($Ports) { Assert-Ports $Ports; $prefix = $Ports }
    elseif ($record) { $prefix = "$($record.Ports)" }
    elseif ($n -eq $sharedName) { $prefix = $defaultPorts }
    else { $prefix = Select-Ports $n }
    Assert-Ports $prefix
    $taken = Get-PortsInUseByOthers $n
    if ($taken.ContainsKey($prefix) -and $n -ne $sharedName) { throw "ports $($prefix)xx belong to $($taken[$prefix]): give -Ports another three digits" }
    # A running copy listens on its own ports: those are checked only before its first start.
    $running = @($containers | Where-Object { $_.State -eq 'running' })
    if ($running.Count -eq 0) {
        $problem = Get-PortsProblem $prefix
        if ($problem) { throw "ports $($prefix)xx cannot be used: $problem. Give -Ports another three digits" }
    }
    $withKube = [bool]$Kube
    if ($record -and $record.Kube) { $withKube = $true }

    $lock = Enter-Lock $n
    try {
        Write-Phase "Environment '$n': compose project $project, ports $($prefix)xx, in $(Get-TestEnvDir $n)"
        New-Item -ItemType Directory -Force -Path (Get-TestEnvDir $n) | Out-Null
        $count = Copy-DockerFolder $n
        Write-Host "  copied $count files of testing/docker from $root"
        # Recorded before `up`, so that a failed one can still be brought down.
        Write-Record $n $prefix $withKube
        Write-Variables $n $prefix
        $profileArgs = @()
        if ($withKube) { $profileArgs = @('--profile', 'kube') }
        $code = Invoke-Compose $n $prefix ($profileArgs + @('up', '-d', '--build', '--wait', '--wait-timeout', '300'))
        if ($code -ne 0) { throw "docker compose up failed (exit code $code): scripts\testenv.ps1 status -Name $n shows which service" }
    } finally {
        Exit-TestEnvLock $lock
    }
    Write-Phase 'Ready'
    Show-Env $n
}

function Invoke-Down {
    $n = Get-Name -Required
    $project = Get-TestEnvProject $n
    $record = Read-TestEnv $n
    if ($null -eq $record) { throw "no environment '$n' in $(Get-TestEnvHome) (scripts\testenv.ps1 list)" }
    if ($n -eq $sharedName -and -not $Force) { throw "'$sharedName' is the environment every session shares: bringing it down needs -Force" }
    $other = Get-OtherSource $record
    if ($other -and -not $Force) { throw "environment '$n' was brought up from ${other}: another session may be using it. -Force brings it down anyway" }
    $lock = Enter-Lock $n
    try {
        Write-Phase "Bringing down environment '$n' (compose project $project)"
        if (Test-Path -LiteralPath (Join-Path (Get-TestEnvDockerDir $n) 'compose.yaml')) {
            $code = Invoke-Compose $n "$($record.Ports)" @('--profile', 'kube', 'down', '-v', '--rmi', 'local', '--remove-orphans')
            if ($code -ne 0) { throw "docker compose down failed (exit code $code)" }
        } else {
            throw "$(Get-TestEnvDockerDir $n) has no compose.yaml: remove its containers by hand (docker ps -a --filter label=com.docker.compose.project=$project)"
        }
        if ($Purge) {
            Remove-Item -LiteralPath (Get-TestEnvDir $n) -Recurse -Force
            Write-Host "  removed $(Get-TestEnvDir $n), its keys too"
        } else {
            Write-Host "  its folder and keys stay in $(Get-TestEnvDir $n) (-Purge removes them)"
        }
    } finally {
        Exit-TestEnvLock $lock
    }
}

function Show-Env([string]$n) {
    $file = Get-TestEnvVariablesFile $n
    if (-not (Test-Path -LiteralPath $file)) { throw "environment '$n' has no test.env: bring it up (scripts\testenv.ps1 up -Name $n)" }
    Write-Host "Variables of environment '$n': $file"
    Write-Host 'Load them in PowerShell:'
    Write-Host "  Get-Content '$file' | ForEach-Object { `$k, `$v = `$_ -split '=', 2; Set-Item `"env:`$k`" `$v }"
    Write-Host 'The smoke test of the app, against it:'
    Write-Host "  powershell -NoProfile -File scripts\full-smoke.ps1 -TestEnv $n"
}

function Invoke-Status {
    $n = Get-Name
    $project = Get-TestEnvProject $n
    $record = Read-TestEnv $n
    if ($record) {
        Write-Host "Environment '$n': compose project $project, ports $($record.Ports)xx$(if ($record.Kube) { ', with k3s' })"
        Write-Host "  last up from $($record.Source) at $($record.Commit), $($record.Updated)"
    } else {
        Write-Host "No record of environment '$n' in $(Get-TestEnvHome); its compose project would be $project."
    }
    $containers = @(Get-ProjectContainers $project)
    $bad = 0
    foreach ($c in ($containers | Sort-Object Service)) {
        $ok = $c.State -eq 'running' -and ($c.Health -eq '' -or $c.Health -eq 'healthy')
        # The services that run once and end (the keys) are fine exited with 0.
        if ($c.Service -in @('keys', 'hybrid-keys') -and $c.State -eq 'exited') { $ok = $true }
        if (-not $ok) { $bad++ }
        $health = ''
        if ($c.Health) { $health = " ($($c.Health))" }
        Write-Host ('  {0,-14} {1}{2}' -f $c.Service, $c.State, $health) -ForegroundColor $(if ($ok) { 'Gray' } else { 'Yellow' })
        if ($c.WorkingDir -and $record -and (Get-ComparablePath $c.WorkingDir) -ne (Get-ComparablePath (Get-TestEnvDockerDir $n))) {
            Write-Host "                 brought up from $($c.WorkingDir), not from this environment's folder" -ForegroundColor Yellow
        }
    }
    if ($containers.Count -eq 0) { Write-Host '  no containers'; $bad++ }
    $k3s = @($containers | Where-Object { $_.Service -eq 'k3s' -and $_.State -eq 'running' } | Select-Object -First 1)
    if ($k3s.Count) {
        $r = Invoke-NativeCaptured -File 'docker' -Arguments @('exec', $k3s[0].Id, 'kubectl', 'get', 'pods', '-A', '--field-selector=status.phase=Pending', '-o', 'name')
        $pending = @($r.Output -split "`r?`n" | Where-Object { $_ -like 'pod/*' })
        if ($r.Code -ne 0) {
            Write-Host "  k3s does not answer kubectl: $($r.Output)" -ForegroundColor Yellow; $bad++
        } elseif ($pending.Count) {
            Write-Host "  k3s has $($pending.Count) pods Pending: $($pending -join ' ')" -ForegroundColor Yellow
            Write-Host "  If they stay so, restart the cluster: docker restart $($k3s[0].Name)" -ForegroundColor Yellow
            $bad++
        }
    }
    if ($bad) { exit 1 }
}

function Invoke-List {
    $all = @(Get-TestEnvs)
    if ($all.Count -eq 0) { Write-Host "No environments in $(Get-TestEnvHome)."; return }
    foreach ($e in $all) {
        $running = @(Get-ProjectContainers $e.Project | Where-Object { $_.State -eq 'running' }).Count
        Write-Host ('{0,-20} ports {1}xx  {2,2} running  last up from {3}' -f $e.Name, $e.Ports, $running, $e.Source)
    }
}

if ($Action -in @('up', 'down', 'status', 'list') -and -not (Get-Command docker -ErrorAction SilentlyContinue)) { throw 'docker is not on the PATH' }
switch ($Action) {
    'up' { Invoke-Up }
    'down' { Invoke-Down }
    'status' { Invoke-Status }
    'env' { Show-Env (Get-Name) }
    'list' { Invoke-List }
}
