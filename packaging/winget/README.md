# winget manifests

Manifests for the Windows Package Manager, in the folder layout of
[microsoft/winget-pkgs](https://github.com/microsoft/winget-pkgs).

Check: `winget validate --manifest packaging/winget/manifests/s/Sok00/SteamPlayScreenChanger/<version>`

For a new release, copy the version folder, update `PackageVersion`, the URLs,
`InstallerSha256` (from `SHA256SUMS.txt`) and `ReleaseDate`, then open a pull
request against winget-pkgs with the new folder.
