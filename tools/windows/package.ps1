# Builds Banana for Windows and packs it into one installer file. It publishes nothing. See docs/windows-installer.md.
#   powershell -ExecutionPolicy Bypass -File tools\windows\package.ps1
# Needs Git, Rust with the MSVC tools, Node.js 22 and internet access. Everything else is fetched into target\ and checked.
#Requires -Version 5.1 -PSEdition Desktop
param(
    # Signs one file; $f stands for its path, for example: signtool sign /fd sha256 /tr <timestamp address> /td sha256 $f
    [string]$SignCommand = '',
    # Signs the Apple helper with castLabs EVS. Needs `pip install castlabs-evs` and a signed-in EVS account.
    [switch]$EvsSign,
    # An existing EVS signature (BananaMusicPlayer.exe.sig) made for exactly the BananaMusicPlayer.exe of this build. For a build without -SignCommand.
    [string]$VmpSignature = '',
    # Builds without a backup token server. Otherwise BANANA_APPLE_TOKEN_SERVER must hold its address.
    [switch]$NoTokenServer,
    # Another name gives a test build its own folder, shortcuts and uninstall entry.
    [string]$AppName = 'Banana',
    [string]$Output = (Join-Path $PSScriptRoot '..\..\target\installer'),
    # Libraries write their source path into the program, so they are fetched outside the user profile. Removed afterwards.
    # A folder of your own is kept. Only you may have write access to it: Cargo runs what it finds there.
    [string]$CargoHome = ($env:SystemDrive + '\BananaBuild-' + [guid]::NewGuid().ToString('N'))
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$innoUrl = 'https://api.nuget.org/v3-flatcontainer/tools.innosetup/6.7.3/tools.innosetup.6.7.3.nupkg'
$innoSha256 = 'F780898E402FF80612CC8D9FCB8C6E02932BD1CB4C900FFDAA31F9341CFB49F4'
# Checked against rceditSha256 in apps/apple-player/lib/pins.js before it runs.
$rceditUrl = 'https://github.com/electron/rcedit/releases/download/v2.0.0/rcedit-x64.exe'
$bootstrapperUrl = 'https://go.microsoft.com/fwlink/p/?LinkId=2124703'
# esbuild 0.28.2 for Windows, its official package. It joins the page's code files (join-ui.mjs); nothing of it goes into Banana.
$esbuildUrl = 'https://registry.npmjs.org/@esbuild/win32-x64/-/win32-x64-0.28.2.tgz'
$esbuildSha256 = '7286C3611B6F1F4C4D9EC90ADCBC478407FF0D28EAD96567F361D53E67613E19'
# Cargo builds banana.exe, and the installer puts it in as this name. Discord's list of games has "banana/banana.exe" for
# another app, which an installed banana.exe in the folder Banana matched.
$program = 'BananaMusic.exe'
# The Cargo features of banana-desktop that a public build has. Nothing else: cdp-test and apple-dev are for test copies.
$features = 'accounts,listen-together,listen-apple'
# A test key and a stand-in release folder must never reach a public build.
if (($features -split ',') -contains 'update-test') { throw 'update-test is for test copies only.' }

function Step([string]$text) { Write-Host "==> $text" }
function Invoke-Checked([string]$what, [scriptblock]$run) {
    & $run
    if ($LASTEXITCODE) { throw "$what failed ($LASTEXITCODE)." }
}
function Set-Signature([string]$file) {
    if (!$SignCommand) { return }
    Invoke-Checked "Signing $file" { cmd.exe /d /s /c ('"' + $SignCommand.Replace('$f', '"' + $file + '"') + '"') }
}
# Every Windows account may write to a plain new folder on C:, so this one is made for the current user only, in one step.
function New-PrivateFolder([string]$path) {
    if (Test-Path -LiteralPath $path) { throw "$path already exists." }
    $acl = New-Object Security.AccessControl.DirectorySecurity
    $acl.SetAccessRuleProtection($true, $false)
    $me = [Security.Principal.WindowsIdentity]::GetCurrent().User
    $acl.AddAccessRule((New-Object Security.AccessControl.FileSystemAccessRule($me, 'FullControl', 'ContainerInherit, ObjectInherit', 'None', 'Allow')))
    [IO.Directory]::CreateDirectory($path, $acl).FullName
}
# npm runs programs from node_modules\.bin and Cargo reads .cargo\config in every folder above the one they work in, and any
# Windows account can make those at the top of C:. npm's cache is in the user profile, so the folders above that count too.
function Assert-CleanParents {
    foreach ($start in $PWD.Path, $env:USERPROFILE) {
        for ($folder = Split-Path $start; $folder; $folder = Split-Path $folder) {
            if ("$folder\".StartsWith("$env:USERPROFILE\", [StringComparison]::OrdinalIgnoreCase)) { continue }
            foreach ($name in 'node_modules', '.cargo\config', '.cargo\config.toml') {
                $found = Join-Path $folder $name
                if (Test-Path -LiteralPath $found) { throw "$found could change the build. Check who made it, then remove it." }
            }
        }
    }
}

$removeCargoHome = $false
$savedEnvironment = @{}
foreach ($name in 'CARGO_HOME', 'CARGO_ENCODED_RUSTFLAGS', 'RUSTFLAGS', 'CARGO_TARGET_DIR', 'CARGO_BUILD_TARGET', 'BANANA_APPLE_HELPER_FILES', 'BANANA_JOINED_UI', 'npm_config_ignore_scripts') {
    $savedEnvironment[$name] = [Environment]::GetEnvironmentVariable($name)
}
# The helper ignores an address it doesn't like and says so only in its log, so a wrong one must stop the build here.
$tokenServer = "$env:BANANA_APPLE_TOKEN_SERVER".Trim()
if (!$tokenServer -and !$NoTokenServer) { throw 'BANANA_APPLE_TOKEN_SERVER is not set. An installed Banana keeps the address it was built with, so set it, or pass -NoTokenServer for a build without the backup.' }
if ($tokenServer -and $NoTokenServer) { throw 'BANANA_APPLE_TOKEN_SERVER is set. Clear it for a build with -NoTokenServer.' }
if ($tokenServer -and ($tokenServer.Length -gt 200 -or $tokenServer -cnotmatch '^https://[a-z0-9-]+(\.[a-z0-9-]+)*\.[a-z]{2,}$' -or $tokenServer -cmatch '[/.]apple\.com$')) { throw 'BANANA_APPLE_TOKEN_SERVER must look like https://tokens.example.com, with nothing after the name, at most 200 characters and not a name of Apple.' }
if ($VmpSignature) {
    # A code signature changes BananaMusicPlayer.exe, and then an older EVS signature no longer fits it.
    if ($SignCommand -or $EvsSign) { throw '-VmpSignature is for a build without code signing. Use -EvsSign with -SignCommand.' }
    $VmpSignature = (Resolve-Path -LiteralPath $VmpSignature).Path
}
Push-Location (Join-Path $PSScriptRoot '..\..')
try {
    $changes = git status --porcelain
    if ($LASTEXITCODE) { throw "git status failed ($LASTEXITCODE)." }
    if ($changes) { throw 'The checkout has uncommitted changes. An installer must match a commit.' }
    $commit = git rev-parse HEAD
    if ($LASTEXITCODE) { throw "git rev-parse failed ($LASTEXITCODE)." }
    if ((Get-Content -Raw Cargo.toml) -notmatch '(?ms)^\[workspace\.package\]\s+version = "(\d+\.\d+\.\d+)"') { throw 'No version in Cargo.toml.' }
    $version = $Matches[1]
    if ([IO.Path]::GetFullPath($CargoHome).StartsWith($env:USERPROFILE, [StringComparison]::OrdinalIgnoreCase)) { throw 'CargoHome must be outside the user profile.' }
    $work = (New-Item -ItemType Directory -Force target\package).FullName
    $stage = Join-Path $work 'stage'
    if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
    $helper = Join-Path $stage 'apple-player'
    $null = New-Item -ItemType Directory $stage
    $Output = (New-Item -ItemType Directory -Force $Output).FullName

    Step 'Fetching the installer compiler and the WebView2 bootstrapper'
    $inno = Join-Path $work 'inno.zip'
    if (!(Test-Path $inno) -or (Get-FileHash $inno).Hash -ne $innoSha256) { Invoke-WebRequest -UseBasicParsing $innoUrl -OutFile $inno }
    if ((Get-FileHash $inno).Hash -ne $innoSha256) { throw 'The Inno Setup package is not the pinned one.' }
    Expand-Archive $inno (Join-Path $work 'inno') -Force
    $iscc = Join-Path $work 'inno\tools\ISCC.exe'
    # Microsoft updates this file in place, so its signature is checked, not a fixed hash.
    $bootstrapper = Join-Path $work 'MicrosoftEdgeWebview2Setup.exe'
    Invoke-WebRequest -UseBasicParsing $bootstrapperUrl -OutFile $bootstrapper
    $signature = Get-AuthenticodeSignature $bootstrapper
    if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch '(^|, )O=Microsoft Corporation(,|$)') { throw 'The WebView2 bootstrapper is not signed by Microsoft.' }

    $rcedit = Join-Path $work 'rcedit-x64.exe'
    Invoke-WebRequest -UseBasicParsing $rceditUrl -OutFile $rcedit

    Step 'Joining the code files of the page'
    $esbuildPackage = Join-Path $work 'esbuild.tgz'
    if (!(Test-Path $esbuildPackage) -or (Get-FileHash $esbuildPackage).Hash -ne $esbuildSha256) { Invoke-WebRequest -UseBasicParsing $esbuildUrl -OutFile $esbuildPackage }
    if ((Get-FileHash $esbuildPackage).Hash -ne $esbuildSha256) { throw 'The esbuild package is not the pinned one.' }
    # Unpacked again each time, so the program that runs is the one in the checked package.
    $esbuildFolder = Join-Path $work 'esbuild'
    $joinedUi = Join-Path $work 'ui'
    foreach ($old in $esbuildFolder, $joinedUi) { if (Test-Path $old) { Remove-Item -Recurse -Force $old } }
    $null = New-Item -ItemType Directory $esbuildFolder
    Invoke-Checked 'Unpacking esbuild' { & "$env:SystemRoot\System32\tar.exe" -xf $esbuildPackage -C $esbuildFolder }
    Invoke-Checked 'Joining the page' { node tools/windows/join-ui.mjs (Join-Path $esbuildFolder 'package\esbuild.exe') $joinedUi }

    Step 'Preparing the Apple Music helper'
    Assert-CleanParents
    # Not through `npm run`, which searches the folders above for programs. No dependency of the helper needs an install script.
    $env:npm_config_ignore_scripts = 'true'
    Push-Location apps\apple-player
    try {
        Invoke-Checked 'Helper setup' { node scripts/setup.mjs }
        Invoke-Checked 'verify-dist' { node scripts/verify-dist.mjs }
        Invoke-Checked 'Copying the helper' { node scripts/stage.mjs copy $helper }
        Invoke-Checked 'Naming the helper' { node scripts/stage.mjs brand $helper $rcedit }
    } finally { Pop-Location }
    # The sign-in window's icon, where the helper looks for it.
    $icon = 'assets\brand\app-icons\png\yellow\icon-yellow-32.png'
    $null = New-Item -ItemType Directory (Split-Path (Join-Path $stage $icon))
    Copy-Item $icon (Join-Path $stage $icon)
    if ($SignCommand) {
        Get-ChildItem $helper -Recurse -File | Where-Object { $_.Extension -in '.exe', '.dll' -and (Get-AuthenticodeSignature $_.FullName).Status -ne 'Valid' } | ForEach-Object { Set-Signature $_.FullName }
    }
    if ($EvsSign) {
        # On Windows this must come after the code signature, which changes BananaMusicPlayer.exe.
        Invoke-Checked 'EVS signing' { python -m castlabs_evs.vmp --no-ask sign-pkg $helper }
        Invoke-Checked 'EVS check' { python -m castlabs_evs.vmp --no-ask verify-pkg $helper }
    }
    if ($VmpSignature) { Copy-Item -LiteralPath $VmpSignature (Join-Path $helper 'BananaMusicPlayer.exe.sig') }
    # From here on the helper must not change: Banana is built with the hash of each of its files.
    $list = Join-Path $work 'helper-files.txt'
    Invoke-Checked 'Listing the helper files' { node apps/apple-player/scripts/stage.mjs list $helper $list }

    Step "Building Banana $version"
    Remove-Item Env:RUSTFLAGS, Env:CARGO_TARGET_DIR, Env:CARGO_BUILD_TARGET -ErrorAction Ignore
    $CargoHome = [IO.Path]::GetFullPath($CargoHome)
    if (!$PSBoundParameters.ContainsKey('CargoHome') -or !(Test-Path -LiteralPath $CargoHome)) { $CargoHome = New-PrivateFolder $CargoHome }
    $removeCargoHome = !$PSBoundParameters.ContainsKey('CargoHome')
    $env:CARGO_HOME = $CargoHome
    # crt-static: a clean Windows does not have Microsoft's C++ runtime files, so they become part of the program.
    $env:CARGO_ENCODED_RUSTFLAGS = @('-Ctarget-feature=+crt-static', "--remap-path-prefix=$env:CARGO_HOME=/cargo", "--remap-path-prefix=$PWD=/banana", '-Clink-arg=/PDBALTPATH:banana.pdb') -join [char]31
    $env:BANANA_APPLE_HELPER_FILES = $list
    $env:BANANA_JOINED_UI = $joinedUi
    Assert-CleanParents
    # Without the old file and with a fixed folder, a Cargo setting elsewhere on this PC can't make an earlier build pass for this one.
    if (Test-Path target\release\banana.exe) { Remove-Item -Force target\release\banana.exe }
    # The features every public build has since 0.2.0: Banana accounts with Friends, and Listen together with Apple Music songs.
    Invoke-Checked 'The build' { cargo build --release --locked --target-dir target -p banana-desktop --bin banana --features $features }
    $exe = Join-Path $stage $program
    Copy-Item target\release\banana.exe $exe

    Step "Checking $program"
    if ((Get-Item $exe).VersionInfo.ProductVersion -ne $version) { throw "$program has another version." }
    $bytes = [IO.File]::ReadAllBytes($exe)
    $plain = [Text.Encoding]::GetEncoding(28591).GetString($bytes)
    $private = @('[a-z]:[\\/]+Users[\\/]', [regex]::Escape($env:USERNAME), [regex]::Escape($PWD.Path))
    foreach ($pattern in $private) {
        foreach ($text in $plain, $plain.Replace("`0", '')) {
            # This address is public and meant to be in there, and its name may contain the account name.
            if ($tokenServer) { $text = $text.Replace($tokenServer, ' ') }
            if ($text -match "(?i)$pattern") { throw "$program contains a path or name from this PC ($pattern)." }
        }
    }
    if ($plain -match '(?i)(vcruntime|msvcp)140') { throw "$program needs $($Matches[0]).dll, which a clean Windows does not have." }
    # Banana accounts and Listen together are in every public build, and PRIVACY.md describes them. Each leaves a name only its
    # own code holds (account.rs, listen.rs and its panel script), so a program built without either is refused here.
    foreach ($marker in 'Banana.Account.v1', 'listenTogether') {
        if (!$plain.Contains($marker) -and !$plain.Replace("`0", '').Contains($marker)) { throw "$program was built without a feature every public build has ($marker)." }
    }
    if ($plain.Contains('rel="modulepreload"')) { throw "$program was built without the joined page." }
    if (!$env:BANANA_DISCORD_CLIENT_ID) { Write-Warning 'BANANA_DISCORD_CLIENT_ID is not set. Discord status will show as unavailable in this build.' }
    if ($tokenServer -and !$plain.Contains($tokenServer)) { throw "$program does not contain the address of the backup token server." }
    Set-Signature $exe

    Step 'Collecting licences'
    $metadata = Join-Path $work 'metadata.json'
    # Again, because the build took minutes, and cargo metadata reads the same settings and starts rustc.
    Assert-CleanParents
    cmd.exe /d /c "cargo metadata --format-version 1 --locked --filter-platform x86_64-pc-windows-msvc --features $features > `"$metadata`""
    if ($LASTEXITCODE) { throw 'cargo metadata failed.' }
    Invoke-Checked 'Collecting licences' { node tools/windows/licenses.mjs $metadata (Join-Path $stage 'THIRD-PARTY-LICENSES.txt') }
    Copy-Item LICENSE, THIRD-PARTY-NOTICES.md, PRIVACY.md, TERMS.md $stage

    Step 'Packing the installer'
    $arguments = @("/DVersion=$version", "/DProgram=$program", "/DAppName=$AppName", "/DStage=$stage", "/DBootstrapper=$bootstrapper", "/O$Output", '/Qp')
    if ($SignCommand) { $arguments += '/DSign', ('/Sbanana=' + $SignCommand.Replace('"', '$q')) }
    Invoke-Checked 'Inno Setup' { & $iscc @arguments "$PSScriptRoot\banana.iss" }

    $installer = Get-Item (Join-Path $Output "$AppName-Setup-$version.exe")
    Write-Host ''
    Write-Host "Installer: $($installer.FullName)"
    Write-Host ('Size:      {0:N1} MB' -f ($installer.Length / 1MB))
    Write-Host "SHA-256:   $((Get-FileHash $installer).Hash)"
    Write-Host "Commit:    $commit"
    Write-Host "Backup token server: $(if ($tokenServer) { $tokenServer } else { 'none' })"
    if (!$SignCommand) { Write-Warning 'Not code signed: Windows SmartScreen will warn about an unknown publisher.' }
    if (!$EvsSign -and !$VmpSignature) { Write-Warning 'The Apple helper is not EVS signed: Apple Music opens but Apple refuses to play full songs.' }
} finally {
    foreach ($name in $savedEnvironment.Keys) { [Environment]::SetEnvironmentVariable($name, $savedEnvironment[$name]) }
    if ($removeCargoHome -and (Test-Path $CargoHome)) { Remove-Item $CargoHome -Recurse -Force -ErrorAction Continue }
    Pop-Location
}
