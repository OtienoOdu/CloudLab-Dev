<#
.SYNOPSIS
    Signs CloudLab Windows release binaries with Authenticode and generates SHA256SUMS.txt.

.DESCRIPTION
    Supports four signing modes for Windows 10/11 release builds:
      - azure          : Microsoft Azure Trusted Signing (recommended for public releases; instant SmartScreen trust)
      - pfx            : PKCS#12 (.pfx) OV/EV Code Signing Certificate via signtool.exe
      - store          : Windows Certificate Store / hardware USB token via certificate thumbprint
      - dev-selfsigned : Local self-signed test certificate (for testing signature verification locally ONLY)
      - checksums-only : Generates SHA256SUMS.txt without modifying executable signatures

.EXAMPLE
    # Generate SHA-256 verification manifest only
    .\scripts\sign-release.ps1 -Version 1.0.0 -Mode checksums-only

.EXAMPLE
    # Sign with a CA-issued PFX certificate
    .\scripts\sign-release.ps1 -Version 1.0.0 -Mode pfx -PfxPath C:\certs\cloudlab.pfx -PfxPassword $env:SIGN_PASS

.EXAMPLE
    # Sign with a Windows Certificate Store / EV USB token thumbprint
    .\scripts\sign-release.ps1 -Version 1.0.0 -Mode store -CertThumbprint "ABCDEF1234567890..."

.EXAMPLE
    # Sign with Microsoft Azure Trusted Signing (requires TrustedSigning PowerShell module + Azure CLI / env auth)
    .\scripts\sign-release.ps1 -Version 1.0.0 -Mode azure `
      -AzureEndpoint "https://eus.codesigning.azure.net/" `
      -AzureAccountName "cloudlab-signing" `
      -AzureCertProfile "cloudlab-public-trust"
#>

[CmdletBinding()]
param(
    [string]$Version = "1.0.0",

    [ValidateSet("azure", "pfx", "store", "dev-selfsigned", "checksums-only")]
    [string]$Mode = "checksums-only",

    [string]$ReleaseDir = "",
    [string]$OutputChecksums = "",
    [string]$TimestampUrl = "http://timestamp.digicert.com",

    # Mode: pfx
    [string]$PfxPath = "",
    [string]$PfxPassword = "",

    # Mode: store
    [string]$CertThumbprint = "",

    # Mode: azure (Microsoft Azure Trusted Signing)
    [string]$AzureEndpoint = "",
    [string]$AzureAccountName = "",
    [string]$AzureCertProfile = "",

    # Optional: sign inner binaries before NSIS bundling (-PreBundle) or sign installer + all artifacts
    [switch]$PreBundle
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
if ([string]::IsNullOrWhiteSpace($ReleaseDir)) {
    $ReleaseDir = Join-Path $RepoRoot "src-tauri\target\release"
}
if ([string]::IsNullOrWhiteSpace($OutputChecksums)) {
    $OutputChecksums = Join-Path $ReleaseDir "bundle\nsis\SHA256SUMS.txt"
}

function Find-SignTool {
    $cmd = Get-Command signtool.exe -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }

    $kitsRoot = "${env:ProgramFiles(x86)}\Windows Kits\10\bin"
    if (Test-Path $kitsRoot) {
        $found = Get-ChildItem -Path $kitsRoot -Recurse -Filter "signtool.exe" -ErrorAction SilentlyContinue |
            Where-Object { $_.FullName -match "\\x64\\signtool\.exe$" } |
            Sort-Object FullName -Descending |
            Select-Object -First 1
        if ($found) { return $found.FullName }
    }
    throw "signtool.exe not found. Install the Windows 10/11 SDK (Signing Tools for Desktop Apps) or use -Mode azure / -Mode checksums-only."
}

function Get-TargetBinaries {
    $list = @()
    $core = @(
        (Join-Path $ReleaseDir "cloudlab.exe"),
        (Join-Path $ReleaseDir "cloudlab-cli.exe"),
        (Join-Path $ReleaseDir "cloudlab-mcp.exe")
    )
    foreach ($p in $core) {
        if (Test-Path $p) { $list += (Resolve-Path $p).Path }
    }

    if (-not $PreBundle) {
        $setupExe = Join-Path $ReleaseDir ("bundle\nsis\CloudLab_{0}_x64-setup.exe" -f $Version)
        if (Test-Path $setupExe) {
            $list += (Resolve-Path $setupExe).Path
        }
        $msiDir = Join-Path $ReleaseDir "bundle\msi"
        if (Test-Path $msiDir) {
            Get-ChildItem -Path $msiDir -Filter "CloudLab_${Version}_*.msi" -ErrorAction SilentlyContinue | ForEach-Object {
                $list += $_.FullName
            }
        }
    }

    if ($list.Count -eq 0) {
        throw "No CloudLab release binaries found under $ReleaseDir. Run 'cargo build --release' / 'npx tauri build' first."
    }
    return $list
}

function Sign-WithSignTool {
    param([string]$SignToolPath, [string[]]$Files, [string[]]$CertArgs)
    foreach ($file in $Files) {
        Write-Host "[sign] Signing $file ..." -ForegroundColor Cyan
        $argsList = @("sign", "/fd", "SHA256", "/td", "SHA256", "/tr", $TimestampUrl) + $CertArgs + @($file)
        & $SignToolPath @argsList
        if ($LASTEXITCODE -ne 0) {
            throw "signtool.exe failed (exit $LASTEXITCODE) while signing $file"
        }
    }
}

$targets = Get-TargetBinaries
Write-Host "[sign-release] Mode: $Mode | Version: $Version | Targets: $($targets.Count)" -ForegroundColor Green

switch ($Mode) {
    "pfx" {
        if ([string]::IsNullOrWhiteSpace($PfxPath) -or -not (Test-Path $PfxPath)) {
            throw "Provide a valid -PfxPath to your .pfx certificate file."
        }
        $signTool = Find-SignTool
        $certArgs = @("/f", $PfxPath)
        if (-not [string]::IsNullOrWhiteSpace($PfxPassword)) {
            $certArgs += @("/p", $PfxPassword)
        }
        Sign-WithSignTool -SignToolPath $signTool -Files $targets -CertArgs $certArgs
    }

    "store" {
        if ([string]::IsNullOrWhiteSpace($CertThumbprint)) {
            throw "Provide -CertThumbprint (SHA-1 thumbprint of certificate in CurrentUser\My or LocalMachine\My)."
        }
        $signTool = Find-SignTool
        $cleanThumb = ($CertThumbprint -replace "\s", "").ToUpperInvariant()
        Sign-WithSignTool -SignToolPath $signTool -Files $targets -CertArgs @("/sha1", $cleanThumb)
    }

    "azure" {
        if ([string]::IsNullOrWhiteSpace($AzureEndpoint) -or
            [string]::IsNullOrWhiteSpace($AzureAccountName) -or
            [string]::IsNullOrWhiteSpace($AzureCertProfile)) {
            throw "Azure Trusted Signing requires -AzureEndpoint, -AzureAccountName, and -AzureCertProfile."
        }
        if (-not (Get-Command Invoke-TrustedSigning -ErrorAction SilentlyContinue)) {
            throw "PowerShell module 'TrustedSigning' is not installed. Run: Install-Module -Name TrustedSigning -Scope CurrentUser"
        }
        Write-Host "[sign] Submitting $($targets.Count) file(s) to Microsoft Azure Trusted Signing..." -ForegroundColor Cyan
        Invoke-TrustedSigning `
            -Endpoint $AzureEndpoint `
            -CodeSigningAccountName $AzureAccountName `
            -CertificateProfileName $AzureCertProfile `
            -Files $targets `
            -FileDigest "SHA256" `
            -TimestampRfc3161 "http://timestamp.acs.microsoft.com" `
            -TimestampDigest "SHA256"
    }

    "dev-selfsigned" {
        Write-Warning "Using a local SELF-SIGNED certificate. Windows SmartScreen will NOT trust this on other PCs; use -Mode azure, pfx, or store for public releases."
        $subject = "CN=CloudLab Local Dev Signing (DO NOT DISTRIBUTE)"
        $cert = Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert |
            Where-Object { $_.Subject -eq $subject -and $_.NotAfter -gt (Get-Date).AddDays(7) } |
            Select-Object -First 1
        if (-not $cert) {
            $cert = New-SelfSignedCertificate `
                -Type CodeSigningCert `
                -Subject $subject `
                -CertStoreLocation "Cert:\CurrentUser\My" `
                -KeyAlgorithm RSA `
                -KeyLength 3072 `
                -HashAlgorithm SHA256 `
                -NotAfter (Get-Date).AddYears(1)
            Write-Host "[sign] Created local dev cert thumbprint: $($cert.Thumbprint)" -ForegroundColor Yellow
        }
        foreach ($file in $targets) {
            Write-Host "[sign] Self-signing $file ..." -ForegroundColor Yellow
            $sig = Set-AuthenticodeSignature -FilePath $file -Certificate $cert -HashAlgorithm SHA256
            if ($sig.Status -eq "HashMismatch" -or $sig.Status -eq "NotSigned") {
                throw "Failed to sign $file ($($sig.StatusMessage))"
            }
        }
    }

    "checksums-only" {
        Write-Host "[sign] Skipping Authenticode signing (-Mode checksums-only)." -ForegroundColor Yellow
    }
}

# Verify signatures when a signing mode was requested
if ($Mode -ne "checksums-only") {
    Write-Host "`n[verify] Checking Authenticode signatures:" -ForegroundColor Cyan
    foreach ($file in $targets) {
        $sig = Get-AuthenticodeSignature -FilePath $file
        $signer = if ($sig.SignerCertificate) { $sig.SignerCertificate.Subject } else { "None" }
        Write-Host ("  {0,-36} | Status: {1,-16} | Signer: {2}" -f (Split-Path $file -Leaf), $sig.Status, $signer)
        if ($Mode -ne "dev-selfsigned" -and $sig.Status -ne "Valid") {
            throw "Signature verification failed for ${file}: $($sig.Status) ($($sig.StatusMessage))"
        }
    }
}

# Generate SHA256SUMS.txt
if (-not $PreBundle) {
    $checksumDir = Split-Path $OutputChecksums -Parent
    if (-not (Test-Path $checksumDir)) {
        New-Item -ItemType Directory -Path $checksumDir -Force | Out-Null
    }

    $lines = @()
    foreach ($file in $targets) {
        $hash = (Get-FileHash -Path $file -Algorithm SHA256).Hash.ToLowerInvariant()
        $leaf = Split-Path $file -Leaf
        $lines += ("{0}  {1}" -f $hash, $leaf)
    }
    [System.IO.File]::WriteAllLines($OutputChecksums, $lines, [System.Text.UTF8Encoding]::new($false))
    Write-Host "`n[checksums] Wrote $OutputChecksums" -ForegroundColor Green
    $lines | ForEach-Object { Write-Host "  $_" }
}
