# SPDX-License-Identifier: GPL-3.0-or-later
# Keys for signed update releases (ECDSA P-256). Two keys:
#
# Signing key   signs SHA256SUMS.txt of every release. Kept on the release PC in
#               %USERPROFILE%\.steamplay-release-key\signing-key.dpapi (Windows DPAPI,
#               bound to the account), plus a password-protected backup (-Export).
# Root key      emergency key. Never stored on the PC, only as a password-protected
#               file kept offline. Its only job: authorise a new signing key
#               (release-keys\SIGNING-KEY.txt + .sig). The app then trusts the new key
#               and stops trusting the old one.
#
# Public halves are compiled into the app (src/update_key.rs). Private keys never go
# into the repository; build-release.ps1 checks that with -CheckLeak.
#
#   -New                       create the signing key (first time only)
#   -NewRoot <file>            create the root key, written only as a password-protected file
#   -Rotate <root key file>    new signing key, authorised by the root key (lost or stolen key,
#                              or planned change)
#   -Sign <file>               write <file>.sig with the signing key
#   -Export <file>             password-protected backup of the signing key
#   -Import <file>             restore the signing key from that backup (any PC, any account)
#   -Public                    show the public signing key
#   -CheckLeak <files>         fail if private key material is in any of them
#
# Changing a backup password changes nothing for users: just -Export again and delete
# the old backup file.

param(
    [switch]$New, [string]$NewRoot, [string]$Rotate, [string]$Sign, [string]$Export, [string]$Import,
    [switch]$Public, [Security.SecureString]$Password, [string[]]$CheckLeak
)

$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Security
$keyDir = Join-Path $env:USERPROFILE ".steamplay-release-key"
$keyFile = Join-Path $keyDir "signing-key.dpapi"
$root = Split-Path -Parent $PSScriptRoot
$sourceFile = Join-Path $root "src\update_key.rs"
$statementFile = Join-Path $root "release-keys\SIGNING-KEY.txt"

# First lines of backup files. Built from two parts so this script itself does not
# trip the leak check, which looks for these lines in every file.
$Marker = "SPSC-RELEASE-KEY-" + "BACKUP v1"
$RootMarker = "SPSC-ROOT-KEY-" + "BACKUP v1"
$Rounds = 600000

function Hex([byte[]]$b) { -join ($b | ForEach-Object { $_.ToString("x2") }) }
function Unhex([string]$h) { [byte[]]$(for ($i = 0; $i -lt $h.Length; $i += 2) { [Convert]::ToByte($h.Substring($i, 2), 16) }) }

function Read-Key {
    if (-not (Test-Path $keyFile)) { throw "No signing key at $keyFile. Create it with -New, -Rotate or restore it with -Import." }
    $raw = [Security.Cryptography.ProtectedData]::Unprotect([IO.File]::ReadAllBytes($keyFile), $null, 'CurrentUser')
    if ($raw.Length -ne 96) { throw "Key file is damaged" }
    $raw
}

function Save-Key([byte[]]$raw) {
    New-Item -ItemType Directory $keyDir -Force | Out-Null
    [IO.File]::WriteAllBytes($keyFile, [Security.Cryptography.ProtectedData]::Protect($raw, $null, 'CurrentUser'))
}

function New-RawKey {
    $k = [Security.Cryptography.ECDsa]::Create([Security.Cryptography.ECCurve+NamedCurves]::nistP256)
    $p = $k.ExportParameters($true)
    [byte[]]($p.D + $p.Q.X + $p.Q.Y)
}

function New-Ecdsa([byte[]]$raw) {
    $q = New-Object Security.Cryptography.ECPoint
    $q.X = $raw[32..63]
    $q.Y = $raw[64..95]
    $p = New-Object Security.Cryptography.ECParameters
    $p.Curve = [Security.Cryptography.ECCurve+NamedCurves]::nistP256
    $p.D = $raw[0..31]
    $p.Q = $q
    [Security.Cryptography.ECDsa]::Create($p)
}

function Get-Signature([byte[]]$raw, [byte[]]$data) {
    $k = New-Ecdsa $raw
    $sig = $k.SignData($data, [Security.Cryptography.HashAlgorithmName]::SHA256)
    if ($sig.Length -ne 64) { throw "Unexpected signature length $($sig.Length)" }
    if (-not $k.VerifyData($data, $sig, [Security.Cryptography.HashAlgorithmName]::SHA256)) { throw "Signature check failed" }
    $sig
}

# --- src/update_key.rs -------------------------------------------------------------

function Get-SourceKey([string]$name) {
    $src = [IO.File]::ReadAllText($sourceFile)
    if ($src -notmatch "pub const $name\: \[u8; 64\] = \[([^\]]*)\];") { throw "$name not found in $sourceFile" }
    Unhex ($Matches[1] -replace '0x|,|\s', '')
}

function Get-SourceSerial {
    $src = [IO.File]::ReadAllText($sourceFile)
    if ($src -notmatch 'pub const UPDATE_KEY_SERIAL: u32 = (\d+);') { throw "UPDATE_KEY_SERIAL not found" }
    [int]$Matches[1]
}

function Set-SourceKey([string]$name, [byte[]]$pub) {
    $src = [IO.File]::ReadAllText($sourceFile)
    $rust = ($pub | ForEach-Object { "0x{0:x2}" -f $_ }) -join ", "
    $new = [regex]::Replace($src, "pub const $name\: \[u8; 64\] = \[[^\]]*\];", "pub const $name`: [u8; 64] = [$rust];")
    if ($new -eq $src -and -not $src.Contains($rust)) { throw "Couldn't update $name" }
    [IO.File]::WriteAllText($sourceFile, $new)
}

function Set-SourceSerial([int]$serial) {
    $src = [IO.File]::ReadAllText($sourceFile)
    [IO.File]::WriteAllText($sourceFile, ($src -replace 'pub const UPDATE_KEY_SERIAL: u32 = \d+;', "pub const UPDATE_KEY_SERIAL: u32 = $serial;"))
}

function Test-Zero([byte[]]$b) { -not ($b | Where-Object { $_ -ne 0 }) }

# --- password-protected backup files ---------------------------------------------
# PBKDF2-HMAC-SHA256 (600 000 rounds) -> 32-byte AES-256-CBC key + 32-byte HMAC-SHA256 key.
# Encrypt-then-MAC; the MAC covers format, salt, rounds, IV and ciphertext.

function Get-PasswordBytes([Security.SecureString]$pw) {
    $b = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($pw)
    try { [Text.Encoding]::UTF8.GetBytes([Runtime.InteropServices.Marshal]::PtrToStringBSTR($b)) }
    finally { [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($b) }
}

function Get-Keys([byte[]]$pwBytes, [byte[]]$salt, [int]$rounds) {
    $kdf = New-Object Security.Cryptography.Rfc2898DeriveBytes($pwBytes, $salt, $rounds, [Security.Cryptography.HashAlgorithmName]::SHA256)
    try { $kdf.GetBytes(64) } finally { $kdf.Dispose() }
}

function Get-Mac([byte[]]$macKey, [string]$text) {
    $h = New-Object Security.Cryptography.HMACSHA256(,$macKey)
    try { $h.ComputeHash([Text.Encoding]::ASCII.GetBytes($text)) } finally { $h.Dispose() }
}

function Read-NewPassword([string]$what) {
    if ($Password) { return $Password }
    $a = Read-Host "Password for the $what (at least 12 characters)" -AsSecureString
    $b = Read-Host "Repeat the password" -AsSecureString
    $pa = Get-PasswordBytes $a; $pb = Get-PasswordBytes $b
    if ($pa.Length -lt 12) { throw "Password too short (at least 12 characters)" }
    if ((Hex $pa) -ne (Hex $pb)) { throw "Passwords don't match" }
    $a
}

function New-Aes([byte[]]$key) {
    $aes = [Security.Cryptography.Aes]::Create()
    $aes.KeySize = 256; $aes.Mode = 'CBC'; $aes.Padding = 'PKCS7'; $aes.Key = $key
    $aes
}

function Write-Backup([byte[]]$raw, [string]$path, [string]$marker, [string]$what) {
    if (Test-Path $path) { throw "$path exists already. Refusing to overwrite it." }
    $pwSecure = Read-NewPassword $what
    $pw = Get-PasswordBytes $pwSecure
    $salt = New-Object byte[] 32
    [Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($salt)
    $keys = Get-Keys $pw $salt $Rounds
    $aes = New-Aes $keys[0..31]; $aes.GenerateIV()
    $ct = $aes.CreateEncryptor().TransformFinalBlock($raw, 0, $raw.Length)
    $body = "$marker`nrounds:$Rounds`nsalt:$(Hex $salt)`niv:$(Hex $aes.IV)`ndata:$(Hex $ct)`n"
    [IO.File]::WriteAllText($path, $body + "mac:$(Hex (Get-Mac $keys[32..63] $body))`n")
    # Read it back with the same password before relying on it.
    $back = Read-Backup $path $marker $pwSecure
    if ((Hex $back) -ne (Hex $raw)) { Remove-Item $path; throw "Backup check failed" }
}

function Read-Backup([string]$path, [string]$marker, [Security.SecureString]$pwGiven) {
    if ((Get-Content $path -TotalCount 1) -ne $marker) { throw "$path is not the right kind of key backup" }
    $lines = @{}
    foreach ($l in (Get-Content $path)) { if ($l -match '^(\w+):(.*)$') { $lines[$Matches[1]] = $Matches[2].Trim() } }
    $pw = if ($pwGiven) { Get-PasswordBytes $pwGiven } elseif ($Password) { Get-PasswordBytes $Password } else { Get-PasswordBytes (Read-Host "Password of $path" -AsSecureString) }
    $rounds = [int]$lines.rounds
    if ($rounds -lt 100000) { throw "Backup uses too few rounds" }
    $keys = Get-Keys $pw (Unhex $lines.salt) $rounds
    $body = "$marker`nrounds:$rounds`nsalt:$($lines.salt)`niv:$($lines.iv)`ndata:$($lines.data)`n"
    $mac = Get-Mac $keys[32..63] $body
    $expected = Unhex $lines.mac
    $diff = $mac.Length -bxor $expected.Length
    for ($i = 0; $i -lt [Math]::Min($mac.Length, $expected.Length); $i++) { $diff = $diff -bor ($mac[$i] -bxor $expected[$i]) }
    if ($diff -ne 0) { throw "Wrong password or the file was changed" }
    $aes = New-Aes $keys[0..31]; $aes.IV = Unhex $lines.iv
    $ct = Unhex $lines.data
    [byte[]]$raw = $aes.CreateDecryptor().TransformFinalBlock($ct, 0, $ct.Length)
    if ($raw.Length -ne 96) { throw "Backup content has the wrong length" }
    $raw
}

# --- commands ------------------------------------------------------------------------

if ($New) {
    if (Test-Path $keyFile) { throw "A key already exists at $keyFile. Refusing to overwrite it." }
    $raw = New-RawKey
    Save-Key $raw
    Set-SourceKey "UPDATE_PUBLIC_KEY" $raw[32..95]
    Write-Host "Signing key created: $keyFile"
    Write-Host "Make a backup now: -Export <file on a USB stick>"
}
elseif ($NewRoot) {
    if (-not (Test-Zero (Get-SourceKey "ROOT_PUBLIC_KEY"))) {
        throw "src\update_key.rs already has a root key. Installed copies trust it; replacing it needs a manual update by every user."
    }
    $raw = New-RawKey
    Write-Backup $raw $NewRoot $RootMarker "root key"
    Set-SourceKey "ROOT_PUBLIC_KEY" $raw[32..95]
    Write-Host "Root key written to $NewRoot (password-protected). It is not stored anywhere else."
    Write-Host "Keep it offline (USB stick, password manager). Don't leave it on this PC."
}
elseif ($Rotate) {
    $rootRaw = Read-Backup $Rotate $RootMarker $null
    if ((Hex $rootRaw[32..95]) -ne (Hex (Get-SourceKey "ROOT_PUBLIC_KEY"))) { throw "This root key doesn't match ROOT_PUBLIC_KEY in src\update_key.rs" }
    $serial = (Get-SourceSerial) + 1
    if (Test-Path $keyFile) {
        $retired = Join-Path $keyDir ("signing-key.retired-{0}.dpapi" -f (Get-Date -Format yyyyMMdd-HHmmss))
        Move-Item $keyFile $retired
        Write-Host "Old signing key moved to $retired (no longer trusted after the next release)."
    }
    $raw = New-RawKey
    Save-Key $raw
    $text = "SteamPlay Screen Changer signing key`nserial: $serial`nkey: $(Hex $raw[32..95])`n"
    $data = [Text.Encoding]::ASCII.GetBytes($text)
    New-Item -ItemType Directory (Split-Path $statementFile) -Force | Out-Null
    [IO.File]::WriteAllBytes($statementFile, $data)
    [IO.File]::WriteAllText("$statementFile.sig", (Hex (Get-Signature $rootRaw $data)) + "`n")
    Set-SourceKey "UPDATE_PUBLIC_KEY" $raw[32..95]
    Set-SourceSerial $serial
    Write-Host "New signing key (serial $serial) saved to $keyFile"
    Write-Host "Authorisation written to release-keys\SIGNING-KEY.txt(.sig); every release from now on carries it."
    Write-Host "Make a backup of the new signing key now: -Export <file on a USB stick>"
}
elseif ($Sign) {
    $raw = Read-Key
    if ((Hex $raw[32..95]) -ne (Hex (Get-SourceKey "UPDATE_PUBLIC_KEY"))) { throw "Signing key doesn't match UPDATE_PUBLIC_KEY in src\update_key.rs" }
    if (Test-Zero (Get-SourceKey "ROOT_PUBLIC_KEY")) { throw "No root key in src\update_key.rs yet. Create it with -NewRoot <file>." }
    if ((Get-SourceSerial) -gt 1) {
        if (-not (Test-Path $statementFile)) { throw "Serial > 1 but release-keys\SIGNING-KEY.txt is missing" }
        if (-not ([IO.File]::ReadAllText($statementFile).Contains("key: $(Hex $raw[32..95])"))) { throw "release-keys\SIGNING-KEY.txt is for another key" }
    }
    $data = [IO.File]::ReadAllBytes((Resolve-Path $Sign))
    [IO.File]::WriteAllText("$Sign.sig", (Hex (Get-Signature $raw $data)) + "`n")
    Write-Host "Signed: $Sign.sig"
}
elseif ($Export) {
    $raw = Read-Key
    Write-Backup $raw $Export $Marker "backup"
    Write-Host "Password-protected backup written to $Export"
}
elseif ($Import) {
    $raw = Read-Backup $Import $Marker $null
    if (Test-Path $keyFile) {
        if ((Hex (Read-Key)) -eq (Hex $raw)) { Write-Host "Backup OK: it holds the same key as $keyFile"; return }
        throw "A different key already exists at $keyFile. Refusing to overwrite it."
    }
    Save-Key $raw
    Write-Host "Key restored to $keyFile"
}
elseif ($CheckLeak) {
    # Looks for the signing key as raw bytes, hex and base64, and for backup files,
    # without printing anything secret. (The root key is never on this PC.)
    [byte[]]$d = (Read-Key)[0..31]
    $hexLower = Hex $d
    $needles = @([Text.Encoding]::GetEncoding(28591).GetString($d), $hexLower, $hexLower.ToUpper(), [Convert]::ToBase64String($d), $Marker, $RootMarker)
    $found = @()
    foreach ($f in $CheckLeak) {
        if (-not (Test-Path $f -PathType Leaf)) { continue }
        $bytes = [IO.File]::ReadAllBytes((Resolve-Path $f))
        $latin = [Text.Encoding]::GetEncoding(28591).GetString($bytes)
        $utf16 = [Text.Encoding]::Unicode.GetString($bytes)
        foreach ($n in $needles) { if ($latin.Contains($n) -or $utf16.Contains($n)) { $found += $f; break } }
    }
    if ($found) { throw "PRIVATE KEY MATERIAL FOUND in: $($found -join ', ')" }
    Write-Host "No private key material in $($CheckLeak.Count) files."
}
elseif ($Public) {
    Write-Host (Hex (Read-Key)[32..95])
}
else {
    Get-Help $MyInvocation.MyCommand.Path
}
