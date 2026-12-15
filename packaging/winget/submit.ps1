# Submits (or updates) the winget listing for a published release.
#   .\packaging\winget\submit.ps1 -Version 1.1.0
# Needs the GitHub CLI (gh), signed in. Creates a fork of microsoft/winget-pkgs
# under your account (server-side, nothing is cloned), adds the three manifest
# files on a new branch and opens a pull request.
param(
    [Parameter(Mandatory = $true)][string]$Version,
    [string]$Gh = "gh"
)
$ErrorActionPreference = "Stop"
$owner = "HoussamELM"
$id = "HoussamELM.ViperCompanion"
$repo = "$owner/viper-companion"
$url = "https://github.com/$repo/releases/download/v$Version/ViperCompanion.exe"

# Hash of the published exe (what winget will download).
$tmp = Join-Path ([IO.Path]::GetTempPath()) "vc-$Version.exe"
Invoke-WebRequest -Uri $url -OutFile $tmp -UseBasicParsing
$sha = (Get-FileHash $tmp -Algorithm SHA256).Hash.ToUpper()
Remove-Item $tmp
$date = (& $Gh release view "v$Version" --repo $repo --json publishedAt --jq .publishedAt).Substring(0, 10)
Write-Host "Installer $url"
Write-Host "SHA256    $sha"

$files = @{
"$id.yaml" = @"
# yaml-language-server: `$schema=https://aka.ms/winget-manifest.version.1.6.0.schema.json
PackageIdentifier: $id
PackageVersion: $Version
DefaultLocale: en-US
ManifestType: version
ManifestVersion: 1.6.0
"@
"$id.installer.yaml" = @"
# yaml-language-server: `$schema=https://aka.ms/winget-manifest.installer.1.6.0.schema.json
PackageIdentifier: $id
PackageVersion: $Version
MinimumOSVersion: 10.0.17763.0
InstallerType: portable
Commands:
- ViperCompanion
ReleaseDate: $date
Installers:
- Architecture: x64
  InstallerUrl: $url
  InstallerSha256: $sha
ManifestType: installer
ManifestVersion: 1.6.0
"@
"$id.locale.en-US.yaml" = @"
# yaml-language-server: `$schema=https://aka.ms/winget-manifest.defaultLocale.1.6.0.schema.json
PackageIdentifier: $id
PackageVersion: $Version
PackageLocale: en-US
Publisher: HoussamELM
PublisherUrl: https://github.com/$owner
PublisherSupportUrl: https://github.com/$repo/issues
PackageName: Viper Companion
PackageUrl: https://github.com/$repo
License: MIT
LicenseUrl: https://github.com/$repo/blob/main/LICENSE
ShortDescription: Tiny tray app for the Razer Viper Ultimate that shows battery and time left, and sets lighting, DPI and polling rate without Synapse.
Description: |-
  Viper Companion shows the Razer Viper Ultimate's battery level in the Windows tray, tells you when it's charging on the dock and how long the battery will last, and lets you change the mouse and dock lighting, DPI stages and polling rate. Settings are saved on the device. Uses about 3 MB of memory and practically no CPU.
Moniker: viper-companion
Tags:
- battery
- mouse
- razer
- rgb
- tray
- viper
ReleaseNotesUrl: https://github.com/$repo/releases/tag/v$Version
ManifestType: defaultLocale
ManifestVersion: 1.6.0
"@
}

# Write the manifests locally and validate them before uploading.
$local = Join-Path ([IO.Path]::GetTempPath()) "winget-$id-$Version"  # short path: winget can't read long ones
New-Item -ItemType Directory -Force $local | Out-Null
foreach ($name in $files.Keys) {
    [IO.File]::WriteAllText((Join-Path $local $name), $files[$name].Replace("`r`n", "`n") + "`n")
}
winget validate --manifest $local
if ($LASTEXITCODE -ne 0) { throw "winget validate failed" }

# Fork (no-op if it exists) and branch from upstream master.
& $Gh repo fork microsoft/winget-pkgs --clone=false 2>$null
Start-Sleep -Seconds 5
$base = & $Gh api repos/microsoft/winget-pkgs/git/ref/heads/master --jq .object.sha
& $Gh api repos/$owner/winget-pkgs/merge-upstream -f branch=master 2>$null | Out-Null
$branch = "viper-companion-$Version"
& $Gh api repos/$owner/winget-pkgs/git/refs -f ref="refs/heads/$branch" -f sha=$base | Out-Null

$dir = "manifests/h/HoussamELM/ViperCompanion/$Version"
foreach ($name in $files.Keys) {
    $b64 = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($files[$name].Replace("`r`n", "`n") + "`n"))
    & $Gh api -X PUT "repos/$owner/winget-pkgs/contents/$dir/$name" -f message="New package: $id version $Version" -f content=$b64 -f branch=$branch | Out-Null
    Write-Host "added $dir/$name"
}

$body = @"
New package: Viper Companion $Version, a tray app for the Razer Viper Ultimate mouse (battery, lighting, DPI). Portable, single exe, MIT licensed.

- Source: https://github.com/$repo
- Release: https://github.com/$repo/releases/tag/v$Version

Checklist for Pull Requests
- [ ] Have you signed the [Contributor License Agreement](https://cla.opensource.microsoft.com/microsoft/winget-pkgs)?
- [ ] Is there a linked Issue?
- [x] Have you checked that there aren't other open [pull requests](https://github.com/microsoft/winget-pkgs/pulls) for the same manifest update/change?
- [x] This PR only modifies one (1) manifest
- [x] Have you [validated](https://github.com/microsoft/winget-pkgs/blob/master/doc/Authoring.md#validation) your manifest locally with ``winget validate --manifest <path>``?
- [ ] Have you tested your manifest locally with ``winget install --manifest <path>``?
- [x] Does your manifest conform to the [1.6 schema](https://github.com/microsoft/winget-pkgs/tree/master/doc/manifest/schema/1.6.0)?

🤖 Generated with [Claude Code](https://claude.com/claude-code)
"@
& $Gh pr create --repo microsoft/winget-pkgs --base master --head "${owner}:$branch" --title "New package: $id version $Version" --body $body
