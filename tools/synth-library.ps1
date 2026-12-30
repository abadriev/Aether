param(
    [int]$Count = 50000,
    [string]$OutPath = ""
)
$ErrorActionPreference = "Stop"
Push-Location (Join-Path $PSScriptRoot "..")
try {
    $argsList = @("run", "--release", "-p", "aether-cli", "--", "bench-db", "--count", "$Count")
    if ($OutPath -ne "") {
        $argsList += @("--path", $OutPath)
    }
    & cargo @argsList
    exit $LASTEXITCODE
} finally {
    Pop-Location
}
