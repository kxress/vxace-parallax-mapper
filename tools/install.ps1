# Makes a copy of the RPG Maker VX Ace editor that shows parallax layers.
# The Steam install is only read, never changed. Close the editor first.
#
#   install.cmd                            copies the Steam editor and installs
#   install.ps1 -Target <editor copy>      installs into a copy you already made
#   install.ps1 -Source <editor folder>    copies from another editor folder
param(
    [string]$Source,
    [string]$Target = (Join-Path $env:LOCALAPPDATA 'Programs\RPGVXAce Parallax Mapper'),
    [string]$Dll,
    [switch]$NoShortcut
)
$ErrorActionPreference = 'Stop'

function Find-SteamEditor {
    $roots = @('C:\Program Files (x86)\Steam')
    $steam = Get-ItemProperty 'HKCU:\Software\Valve\Steam' -Name SteamPath -ErrorAction SilentlyContinue
    if ($steam) { $roots = @($steam.SteamPath) + $roots }
    foreach ($root in @($roots)) {
        $libraries = Join-Path $root 'steamapps\libraryfolders.vdf'
        if (Test-Path $libraries) {
            foreach ($m in [regex]::Matches((Get-Content $libraries -Raw), '"path"\s+"([^"]+)"')) {
                $roots += $m.Groups[1].Value.Replace('\\', '\')
            }
        }
    }
    foreach ($root in $roots) {
        $editor = Join-Path $root 'steamapps\common\RPGVXAce'
        if (Test-Path (Join-Path $editor 'RPGVXAce.exe')) { return $editor }
    }
    throw 'Could not find RPG Maker VX Ace in Steam. Pass the editor folder with -Source.'
}

if (-not $Dll) {
    $Dll = Join-Path $PSScriptRoot 'RGSS301.dll'
    if (-not (Test-Path $Dll)) {
        # Running from the repository, after cargo build --release.
        $Dll = Join-Path $PSScriptRoot '..\target\i686-pc-windows-msvc\release\vxace_parallax_mapper.dll'
    }
}
$Dll = (Resolve-Path $Dll).Path
$Target = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Target)
if ($Target -match '\\steamapps\\') {
    throw "Refusing to change the Steam install: $Target. Install into a copy of the editor."
}

if (-not (Test-Path (Join-Path $Target 'RPGVXAce.exe'))) {
    if (-not $Source) { $Source = Find-SteamEditor }
    Write-Output "Copying the editor from $Source to $Target"
    New-Item -ItemType Directory -Force $Target | Out-Null
    Copy-Item (Join-Path $Source '*') $Target -Recurse -Force
}

$proxy = Join-Path $Target 'RGSS301.dll'
$original = Join-Path $Target 'RGSS301_orig.dll'
if (-not (Test-Path $original)) {
    Move-Item $proxy $original
    Write-Output "Kept the original RGSS301.dll as $original"
}
Copy-Item $Dll $proxy -Force
Unblock-File $proxy
Write-Output "Installed $proxy"

if (-not $NoShortcut) {
    $programs = [Environment]::GetFolderPath('Programs')
    $link = (New-Object -ComObject WScript.Shell).CreateShortcut((Join-Path $programs 'RPG Maker VX Ace (Parallax Mapper).lnk'))
    $link.TargetPath = Join-Path $Target 'RPGVXAce.exe'
    $link.WorkingDirectory = $Target
    $link.Save()
    Write-Output "Added 'RPG Maker VX Ace (Parallax Mapper)' to the Start menu"
}
