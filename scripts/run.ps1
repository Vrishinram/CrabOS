param(
    [switch]$Vga,
    [switch]$BuildOnly
)

$ErrorActionPreference = "Stop"

# Ensure shell scripts are executable inside WSL
wsl -d Ubuntu -- bash -lc "cd /mnt/d/Crab && chmod +x scripts/build.sh scripts/run.sh && ./scripts/build.sh"

if (-not $BuildOnly) {
    $flag = if ($Vga) { "--vga" } else { "--headless" }
    wsl -d Ubuntu -- bash -lc "cd /mnt/d/Crab && ./scripts/run.sh $flag"
}
