$ErrorActionPreference = "Stop"
Push-Location (Join-Path $PSScriptRoot "..\app")
try {
    flutter_rust_bridge_codegen generate
} finally {
    Pop-Location
}
