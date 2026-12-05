# gianni installer for Windows
#   irm https://raw.githubusercontent.com/emqnuele/gianni-cli/main/install.ps1 | iex
#
# Downloads the latest release (checksum-verified) to %LOCALAPPDATA%\gianni\bin,
# adds it to the user PATH and removes gianni 1.x (Node) if present.
# Set $env:GIANNI_VERSION = "v2.0.0" for a specific version.

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

$Repo = "emqnuele/gianni-cli"
$Target = "x86_64-pc-windows-msvc"
$BinDir = Join-Path $env:LOCALAPPDATA "gianni\bin"
$Name = "gianni-$Target.zip"
$Base = if ($env:GIANNI_VERSION) { "https://github.com/$Repo/releases/download/$($env:GIANNI_VERSION)" } else { "https://github.com/$Repo/releases/latest/download" }

function Info($m) { Write-Host "● $m" -ForegroundColor DarkYellow }
function Ok($m) { Write-Host "✓ $m" -ForegroundColor Green }
function Warn($m) { Write-Host "▲ $m" -ForegroundColor Yellow }

if ([Environment]::Is64BitOperatingSystem -eq $false) { throw "gianni richiede Windows a 64 bit" }

# gianni 1.x was a global npm package
if (Get-Command npm -ErrorAction SilentlyContinue) {
    npm ls -g --depth=0 gianni-cli *> $null
    if ($LASTEXITCODE -eq 0) {
        Info "trovato gianni 1.x (Node): lo disinstallo"
        npm uninstall -g gianni-cli *> $null
        Ok "gianni 1.x rimosso · configurazione e API key restano valide"
    }
}

$Tmp = Join-Path ([IO.Path]::GetTempPath()) ("gianni-" + [Guid]::NewGuid())
New-Item -ItemType Directory $Tmp | Out-Null
try {
    Info "scarico gianni per $Target…"
    Invoke-WebRequest "$Base/$Name" -OutFile (Join-Path $Tmp $Name)
    Invoke-WebRequest "$Base/SHA256SUMS" -OutFile (Join-Path $Tmp "SHA256SUMS")
    $line = Get-Content (Join-Path $Tmp "SHA256SUMS") | Where-Object { $_ -match "\s\*?$([regex]::Escape($Name))$" }
    if (-not $line) { throw "checksum di $Name mancante nella release" }
    $expected = ($line -split "\s+")[0].ToLower()
    $actual = (Get-FileHash (Join-Path $Tmp $Name) -Algorithm SHA256).Hash.ToLower()
    if ($expected -ne $actual) { throw "checksum non valido: download corrotto, riprova" }
    Ok "checksum verificato"

    Expand-Archive (Join-Path $Tmp $Name) -DestinationPath $Tmp -Force
    New-Item -ItemType Directory $BinDir -Force | Out-Null
    $Exe = Join-Path $BinDir "gianni.exe"
    if (Test-Path $Exe) {
        # a running gianni.exe can't be overwritten but can be renamed
        Move-Item $Exe "$Exe.old" -Force -ErrorAction SilentlyContinue
    }
    Copy-Item (Join-Path $Tmp "gianni.exe") $Exe -Force
}
finally {
    Remove-Item $Tmp -Recurse -Force -ErrorAction SilentlyContinue
}

$UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
if (-not ($UserPath -split ";" | Where-Object { $_ -eq $BinDir })) {
    [Environment]::SetEnvironmentVariable("Path", "$BinDir;$UserPath", "User")
    $env:Path = "$BinDir;$env:Path"
    Ok "aggiunto $BinDir al PATH (apri un nuovo terminale)"
}

$Version = & (Join-Path $BinDir "gianni.exe") --version
Ok "$Version installato in $BinDir"
Write-Host ""
Write-Host "  prossimo passo:  gianni setup   (API key, modello, permessi)"
Write-Host ""
