# Складывает готовые exe и словари в out\SmartKeys и делает из них архив для выпуска.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$version = (Select-String -Path "$root\Cargo.toml" -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$app = "$root\out\SmartKeys"
$zip = "$root\out\SmartKeys-v$version-windows-x64.zip"
if (Test-Path "$root\out") { Remove-Item "$root\out" -Recurse }
New-Item -ItemType Directory "$app\dictionaries" | Out-Null
Copy-Item "$root\target\release\smart_keys.exe", "$root\target\release\smart_keys_settings.exe" $app
Copy-Item "$root\LICENSE", "$root\README.md" $app
Copy-Item "$root\ui\onest-license.txt" "$app\LICENSE-Onest.txt"
Copy-Item "$root\dictionaries\ru.skd", "$root\dictionaries\en.skd" "$app\dictionaries"
Compress-Archive "$app\*" $zip
Get-ChildItem $app -Recurse -File | Format-Table Length, Name
"$((Get-FileHash $zip).Hash.ToLower())  $(Split-Path $zip -Leaf)"
