# Install and smoke-test the Windows release artifacts in out/ exactly as a user would (never the
# build tree). Env: VERSION OS ARCH. Optional: OUT_DIR, SMOKE_SECONDS (default 10).
# Runs under pwsh. The runner account is an administrator with UAC effectively off, so the
# all-users installer's elevation prompt cannot be exercised.
$ErrorActionPreference = 'Stop'
$version = $env:VERSION; $os = if ($env:OS) { $env:OS } else { 'windows' }; $arch = $env:ARCH
if (-not $version -or -not $arch) { throw 'VERSION and ARCH are required' }
$outDir = if ($env:OUT_DIR) { $env:OUT_DIR } else { Join-Path $PWD 'out' }
$seconds = if ($env:SMOKE_SECONDS) { [int]$env:SMOKE_SECONDS } else { 10 }
$summary = if ($env:GITHUB_STEP_SUMMARY) { $env:GITHUB_STEP_SUMMARY } else { [System.IO.Path]::GetTempFileName() }
$work = Join-Path ([System.IO.Path]::GetTempPath()) ("prism-smoke-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $work | Out-Null
$script:failed = $false
$appId = 'local.prism.desktop'
$uninstKey = "Software\Microsoft\Windows\CurrentVersion\Uninstall\$appId"

function Artifact([string]$name) {
  $f = Join-Path $outDir $name
  if (-not (Test-Path $f)) { Get-ChildItem $outDir | Out-String | Write-Host; throw "missing artifact $f" }
  return $f
}

function Assert([bool]$cond, [string]$msg) { if (-not $cond) { throw $msg } }

function Run-Native([string]$exe, [string[]]$arguments) {
  $o = & $exe @arguments 2>&1 | Out-String
  if ($LASTEXITCODE -ne 0) { throw "$exe $arguments exited $LASTEXITCODE`n$o" }
  return $o
}

function Test-PrismCli([string]$prism) {
  Assert ((Run-Native $prism @('--help')) -match 'PRISM') '--help does not mention PRISM'
  $repo = Join-Path $work ("repo-" + [guid]::NewGuid()); New-Item -ItemType Directory $repo | Out-Null
  git init -q $repo
  Push-Location $repo
  try { $o = & $prism init 2>&1 | Out-String; $rc = $LASTEXITCODE } finally { Pop-Location }
  Write-Host $o
  Assert ($rc -eq 1) "prism init exited $rc, expected 1"
  Assert ($o -match '(?i)config') 'prism init error does not mention the config'
  Assert ($o -notmatch '(?i)panicked') 'prism init panicked'
  Assert ((Run-Native $prism @('scaffold', 'list', '--workspace', $repo)) -match 'rust-cli') 'scaffold list is missing rust-cli'
}

function Test-Launch([string]$exe) {
  $log = Join-Path $work ("launch-" + [guid]::NewGuid() + ".err")
  $p = Start-Process -FilePath $exe -PassThru -RedirectStandardError $log -RedirectStandardOutput "$log.out"
  try {
    Start-Sleep -Seconds $seconds
    $p.Refresh()
    if ($p.HasExited) { throw "app exited (code $($p.ExitCode)) before ${seconds}s`n$(Get-Content $log -Raw)" }
  } finally {
    if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force }
    # WebView2 child processes are left to exit with the parent; make sure none survive.
    Get-Process -Name 'prism-desktop' -ErrorAction SilentlyContinue | Stop-Process -Force
  }
  $err = Get-Content $log -Raw
  Assert ($err -notmatch '(?i)panicked') "panic in app stderr`n$err"
  Write-Host "app still running after ${seconds}s, no panic"
}

function Test-Installer([string]$file, [string]$hive, [string]$root, [string]$startMenuRoot) {
  $script:uninstallFailed = $false
  $reg = "${hive}:\$uninstKey"
  Assert (-not (Test-Path $reg)) "uninstall key $reg already present before install"
  $p = Start-Process -FilePath $file -ArgumentList '/S' -Wait -PassThru
  Assert ($p.ExitCode -eq 0) "installer exited $($p.ExitCode)"
  try {
    Assert (Test-Path $reg) "uninstall registry key $reg missing"
    $props = Get-ItemProperty $reg
    Write-Host ($props | Format-List DisplayName, DisplayVersion, InstallLocation, UninstallString | Out-String)
    $dir = ([string]$props.InstallLocation).Trim('"')
    Assert ($dir -and (Test-Path $dir)) "InstallLocation '$dir' missing"
    Assert ($dir.StartsWith($root, [System.StringComparison]::OrdinalIgnoreCase)) "install dir '$dir' is not under $root"
    $app = Join-Path $dir 'prism-desktop.exe'
    Assert (Test-Path $app) "$app missing"
    $link = Get-ChildItem -Path $startMenuRoot -Filter '*.lnk' -Recurse -ErrorAction SilentlyContinue |
      Where-Object { $_.Name -like 'PRISM*' } | Select-Object -First 1
    Assert ($null -ne $link) "no PRISM Start-menu shortcut under $startMenuRoot"
    Write-Host "shortcut: $($link.FullName)"
    $cli = Join-Path $dir 'prism.exe'
    Assert (Test-Path $cli) 'installer does not install prism.exe next to prism-desktop.exe'
    Test-PrismCli $cli
    Test-Launch $app
  } finally {
    # Uninstall silently. `_?=` makes the NSIS uninstaller run in-process so -Wait works; it then
    # cannot delete itself, so the leftover folder is removed here.
    $dir2 = (Get-ItemProperty $reg -ErrorAction SilentlyContinue).InstallLocation
    if ($dir2) {
      $dir2 = $dir2.Trim('"')
      $un = Join-Path $dir2 'uninstall.exe'
      if (Test-Path $un) {
        $u = Start-Process -FilePath $un -ArgumentList '/S', "_?=$dir2" -Wait -PassThru
        if ($u.ExitCode -ne 0) { Write-Host "::error::uninstaller exited $($u.ExitCode)"; $script:uninstallFailed = $true }
        Remove-Item -Recurse -Force $dir2 -ErrorAction SilentlyContinue
      }
    }
  }
  Assert (-not $script:uninstallFailed) 'uninstall failed'
  Assert (-not (Test-Path $reg)) "uninstall key $reg still present after uninstall"
  Assert (-not (Test-Path (Join-Path $dir 'prism-desktop.exe'))) 'prism-desktop.exe still present after uninstall'
  $left = Get-ChildItem -Path $startMenuRoot -Filter 'PRISM*.lnk' -Recurse -ErrorAction SilentlyContinue
  Assert ($null -eq $left) 'Start-menu shortcut still present after uninstall'
}

function Case([string]$label, [scriptblock]$body) {
  Write-Host "::group::$label"
  try {
    & $body
    Add-Content $summary "| $label | PASS |"
  } catch {
    Write-Host "::error::smoke test failed: $label"
    Write-Host $_
    Add-Content $summary "| $label | **FAIL**: $($_.Exception.Message.Split("`n")[0]) |"
    $script:failed = $true
  }
  Write-Host '::endgroup::'
}

Add-Content $summary "### Windows ${arch}: install and smoke test`n`n| Artifact / check | Result |`n| --- | --- |"

Case "CLI zip: extract, --help, init, scaffold list" {
  $d = Join-Path $work 'cli'
  Expand-Archive -Path (Artifact "prism-$version-$os-$arch.zip") -DestinationPath $d
  Test-PrismCli (Join-Path $d 'prism.exe')
}

Case "Portable zip: extract, prism --help, launch ${seconds}s" {
  $d = Join-Path $work 'portable'
  Expand-Archive -Path (Artifact "prism-desktop-$version-$os-$arch-portable.zip") -DestinationPath $d
  $dir = (Get-ChildItem $d -Directory | Select-Object -First 1).FullName
  foreach ($f in 'prism-desktop.exe', 'prism.exe', 'README.txt') { Assert (Test-Path (Join-Path $dir $f)) "$f missing from portable zip" }
  Assert ((Run-Native (Join-Path $dir 'prism.exe') @('--help')) -match 'PRISM') 'prism.exe --help does not mention PRISM'
  Test-Launch (Join-Path $dir 'prism-desktop.exe')
}

Case "Per-user setup (/S): HKCU, LOCALAPPDATA, Start menu, launch, prism.exe, uninstall" {
  Test-Installer (Artifact "prism-desktop-$version-$os-$arch-user-setup.exe") 'HKCU' $env:LOCALAPPDATA `
    (Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs')
}

Case "All-users setup (/S): HKLM, Program Files, Start menu, launch, prism.exe, uninstall" {
  Test-Installer (Artifact "prism-desktop-$version-$os-$arch-allusers-setup.exe") 'HKLM' $env:ProgramFiles `
    (Join-Path $env:ProgramData 'Microsoft\Windows\Start Menu\Programs')
}

Add-Content $summary ''
Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
if ($script:failed) { Write-Host 'Install smoke test FAILED'; exit 1 }
Write-Host 'Install smoke test passed'
