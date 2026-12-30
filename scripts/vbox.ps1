param(
    [switch]$Setup,
    [switch]$StartGui,
    [switch]$TestHeadless,
    [switch]$ResetDisk,
    [switch]$Clean
)

$ErrorActionPreference = "Stop"
$VBoxManage = "C:\Program Files\Oracle\VirtualBox\VBoxManage.exe"
$VmName = "CrabOS"
$IsoPath = "d:\Crab\build\crabos.iso"
$RawDiskPath = "d:\Crab\build\disk.img"
$VdiPath = "d:\Crab\build\crabos-disk.vdi"
$ScreenshotPath = "d:\Crab\build\vbox-vga.png"
$SerialPort = 4444

if (-not (Test-Path $VBoxManage)) {
    throw "Oracle VM VirtualBox not found at $VBoxManage"
}

function Invoke-VBox {
    param([Parameter(ValueFromRemainingArguments = $true)][string[]]$Args)
    & $VBoxManage @Args
    if ($LASTEXITCODE -ne 0) {
        throw "VBoxManage failed ($LASTEXITCODE): $($Args -join ' ')"
    }
}

function Get-VmState {
    $line = & $VBoxManage showvminfo $VmName --machinereadable 2>$null | Select-String "^VMState="
    if ($line -and $line.Line -match '^VMState="([^"]+)"') {
        return $Matches[1]
    }
    return "missing"
}

function Remove-CrabVm {
    $existing = & $VBoxManage list vms | Select-String -SimpleMatch "`"$VmName`""
    if ($existing) {
        $st = Get-VmState
        if ($st -in @("running", "paused", "saved")) {
            & $VBoxManage controlvm $VmName poweroff 2>$null | Out-Null
            Start-Sleep -Seconds 2
        }
        # Detach VDI before unregister --delete so persistent disk isn't accidentally removed
        $prevEap = $ErrorActionPreference
        $ErrorActionPreference = "Continue"
        & $VBoxManage storageattach $VmName --storagectl "IDE" --port 1 --device 0 --medium none 2>&1 | Out-Null
        $ErrorActionPreference = $prevEap
        Invoke-VBox unregistervm $VmName --delete | Out-Null
        Write-Host "Removed existing VM '$VmName'."
    }
}

function Ensure-Vdi {
    if ($ResetDisk) {
        $prevEap = $ErrorActionPreference
        $ErrorActionPreference = "Continue"
        & $VBoxManage closemedium disk $VdiPath --delete 2>&1 | Out-Null
        $ErrorActionPreference = $prevEap
        if (Test-Path $VdiPath) { Remove-Item -Force $VdiPath }
        Write-Host "Removed old VDI for fresh reset."
    }
    if (-not (Test-Path $VdiPath) -and (Test-Path $RawDiskPath)) {
        Invoke-VBox convertfromraw $RawDiskPath $VdiPath --format VDI | Out-Null
        Write-Host "Created persistent VirtualBox VDI: $VdiPath"
    }
}

if ($Clean) {
    Remove-CrabVm
    exit 0
}

if ($Setup -or $TestHeadless -or $ResetDisk -or -not (& $VBoxManage list vms | Select-String -SimpleMatch "`"$VmName`"")) {
    if (-not (Test-Path $IsoPath)) {
        throw "Bootable ISO not found at $IsoPath. Run scripts/build.sh in WSL first."
    }
    Remove-CrabVm
    Ensure-Vdi
    Invoke-VBox createvm --name $VmName --ostype Other_64 --register | Out-Null
    Invoke-VBox modifyvm $VmName `
        --memory 128 `
        --cpus 1 `
        --vram 16 `
        --graphicscontroller vboxvga `
        --mouse ps2 `
        --keyboard ps2 `
        --x86-pae on `
        --x86-long-mode on `
        --acpi on `
        --ioapic on `
        --audio-enabled off `
        --usb-ohci off `
        --nic1 nat `
        --nictype1 82540EM `
        --boot1 dvd `
        --boot2 disk `
        --boot3 none `
        --boot4 none | Out-Null
    Invoke-VBox storagectl $VmName --name "IDE" --add ide | Out-Null
    Invoke-VBox storageattach $VmName --storagectl "IDE" --port 0 --device 0 --type dvddrive --medium $IsoPath | Out-Null
    if (Test-Path $VdiPath) {
        Invoke-VBox storageattach $VmName --storagectl "IDE" --port 1 --device 0 --type hdd --medium $VdiPath | Out-Null
    }
    Write-Host "Created VM '$VmName' (128 MB, e1000 NAT, IDE DVD + persistent FAT32 VDI)"
}

if ($TestHeadless) {
    Invoke-VBox modifyvm $VmName --uart1 0x3F8 4 --uart-type1 16550A --uart-mode1 tcpserver $SerialPort | Out-Null
    if (Test-Path $ScreenshotPath) { Remove-Item -Force $ScreenshotPath }

    Write-Host "Starting '$VmName' headless with COM1 TCP server on 127.0.0.1:$SerialPort..."
    Invoke-VBox startvm $VmName --type headless | Out-Null

    $client = $null
    try {
        $deadline = (Get-Date).AddSeconds(20)
        while ((Get-Date) -lt $deadline) {
            try {
                $client = New-Object System.Net.Sockets.TcpClient
                $client.Connect("127.0.0.1", $SerialPort)
                break
            } catch {
                if ($client) { $client.Dispose(); $client = $null }
                Start-Sleep -Milliseconds 250
            }
        }
        if (-not $client -or -not $client.Connected) {
            throw "Failed to connect to VirtualBox COM1 TCP server on 127.0.0.1:$SerialPort"
        }
        $stream = $client.GetStream()
        $accum = New-Object System.Text.StringBuilder

        function Read-Prompt([int]$sec) {
            $start = $accum.Length
            $dl = (Get-Date).AddSeconds($sec)
            $buf = New-Object byte[] 4096
            while ((Get-Date) -lt $dl) {
                if ($stream.DataAvailable) {
                    $n = $stream.Read($buf, 0, $buf.Length)
                    if ($n -le 0) { break }
                    [void]$accum.Append([System.Text.Encoding]::UTF8.GetString($buf, 0, $n))
                    if ($accum.ToString().Substring($start).Contains("crabos:/> ")) { return $true }
                } else { Start-Sleep -Milliseconds 30 }
            }
            return $false
        }

        function Send-Cmd([string]$c) {
            foreach ($b in [System.Text.Encoding]::ASCII.GetBytes($c + "`n")) {
                $stream.WriteByte($b); Start-Sleep -Milliseconds 4
            }
            $stream.Flush()
        }

        if (-not (Read-Prompt 25)) {
            Write-Host $accum.ToString()
            throw "Did not reach initial prompt"
        }

        foreach ($item in @(
            @{ Cmd = "selftest"; T = 18 },
            @{ Cmd = "date"; T = 6 },
            @{ Cmd = "disk"; T = 6 },
            @{ Cmd = "lspci"; T = 6 },
            @{ Cmd = "ifconfig"; T = 6 },
            @{ Cmd = "ping 10.0.2.2 2"; T = 10 },
            @{ Cmd = "exec /bin/hello"; T = 6 },
            @{ Cmd = "exec /bin/fib"; T = 6 },
            @{ Cmd = "exec /bin/sysinfo"; T = 6 }
        )) {
            Send-Cmd $item.Cmd
            if (-not (Read-Prompt $item.T)) {
                Write-Host $accum.ToString()
                throw "Timed out waiting for prompt after: $($item.Cmd)"
            }
        }

        Start-Sleep -Milliseconds 900
        Invoke-VBox controlvm $VmName screenshotpng $ScreenshotPath | Out-Null

        Send-Cmd "halt"
        Start-Sleep -Seconds 2
        $fullText = $accum.ToString()
        Write-Host $fullText
        $postState = Get-VmState
        Write-Host "[VBOX TEST] Post-halt VMState: $postState"

        foreach ($req in @(
            "CrabOS v1.0.0",
            "FAT32",
            "Intel e1000",
            "SELFTEST: ALL PASSED",
            "Hello from Ring 3 User Space!",
            "Ring3 fib(20) = 6765",
            "Ring3 sysinfo:",
            "2 received"
        )) {
            if (-not $fullText.Contains($req)) {
                throw "VirtualBox check failed! Missing: $req"
            }
        }
        Write-Host "[VBOX VERIFICATION] ALL CHECKS PASSED"
    } finally {
        if ($client) { $client.Dispose() }
        $st = Get-VmState
        if ($st -in @("running", "paused", "saved")) {
            & $VBoxManage controlvm $VmName poweroff 2>$null | Out-Null
            Start-Sleep -Seconds 2
        }
        & $VBoxManage modifyvm $VmName --uart1 0x3F8 4 --uart-mode1 disconnected 2>$null | Out-Null
    }
    exit 0
}

if ($StartGui) {
    Invoke-VBox modifyvm $VmName --uart1 0x3F8 4 --uart-mode1 disconnected | Out-Null
    Invoke-VBox startvm $VmName --type gui
}
