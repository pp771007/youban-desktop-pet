# 開發版柚伴的日常操作：關掉、編、開、看狀態、等 log。
#   scripts\dev.ps1 restart [-Isolated] [-Fresh] [-Release]   整個專案一起編 → 關掉舊的 → 開起來 → 等它能接指令 → 印狀態
#   scripts\dev.ps1 start   [-Isolated] [-Fresh] [-Release]   不編，直接開
#   scripts\dev.ps1 stop                                        關掉開發版（安裝版在跑就停下來，不會去關它）
#   scripts\dev.ps1 status                                      印目前狀態（同 Youban.exe --status）
#   scripts\dev.ps1 log [-Tail 40]                              看 log 最後幾行
#   scripts\dev.ps1 wait-log <文字> [-Timeout 30]               等 log 出現含這段文字的一行（往前算 5 秒，剛觸發的也算）
# 從 Git Bash 叫：powershell -NoProfile -File scripts/dev.ps1 restart -Isolated
#
# 平常（給人玩）用檔案總管開，拿到的是桌面的乾淨環境：從 Claude Code 的工具直接開，柚伴會繼承
# NO_COLOR、CLAUDE_CODE_* 這些變數，牠開出來的 Claude 整個變白、不存對話。
# -Isolated（自己實測）：資料放 .scratch\pet-home，不動使用者真正的設定與狀態，並當作使用者一直在（不睡著、照常講話）。
# 要帶環境變數就不能用檔案總管開，所以照使用者桌面那份重建環境再開。-Fresh 先清空那個資料夾（從沒開過的樣子）。
# 印出來的字一律英文：輸出只會進呼叫端的管線，Windows PowerShell 5.1 會用 cp950 編碼中文。
param(
    [Parameter(Position = 0, Mandatory)]
    [ValidateSet('restart', 'start', 'stop', 'status', 'log', 'wait-log')]
    [string]$Action,
    [Parameter(Position = 1)][string]$Text,
    [switch]$Isolated,
    [switch]$Fresh,
    [switch]$Release,
    [int]$Tail = 40,
    [int]$Timeout = 30
)
$ErrorActionPreference = 'Stop'

$root = Split-Path $PSScriptRoot -Parent
$targetDir = Join-Path $root 'target'
$exe = Join-Path $targetDir $(if ($Release) { 'release\Youban.exe' } else { 'debug\Youban.exe' })
$testHome = Join-Path $root '.scratch\pet-home'
# 同 petkit::paths::HOME_VAR、app.rs 的 USER_PRESENT_VAR。
$homeVar = 'YOUBAN_DESKTOP_PET_HOME'
$presentVar = 'YOUBAN_DESKTOP_PET_USER_PRESENT'
# 編的時候，還在跑的那隻的 exe 暫時改成這個結尾。
$asideSuffix = '.running.exe'
# 開起來到能接指令最多等多久；關掉時等它自己結束多久，之後才強制結束。
$readySecs = 20
$quitSecs = 10
# wait-log 往前多看幾秒：觸發的指令先跑完、才叫 wait-log 時，那一行已經寫出去了。
$logBackSecs = 5
$logStampLength = 'yyyy-MM-dd HH:mm:ss.fff'.Length

function Get-Pets {
    @(Get-CimInstance Win32_Process -Filter "Name='Youban.exe' or Name='YoubanSettings.exe'")
}

function Test-DevBuild($process) {
    $process.ExecutablePath -and $process.ExecutablePath.StartsWith("$targetDir\", 'OrdinalIgnoreCase')
}

function Get-DevPets {
    $running = Get-Pets
    $other = $running | Where-Object { -not (Test-DevBuild $_) } | Select-Object -First 1
    if ($other) {
        # 看不到路徑多半是用系統管理員身分開的。
        throw "Another Youban is running ($($other.ExecutablePath)); quit it from its menu first."
    }
    $running
}

function Stop-DevPet {
    $running = @(Get-DevPets)
    if (-not $running) { return }
    $ErrorActionPreference = 'Continue'
    & $running[0].ExecutablePath --quit 2>$null | Out-Null
    $deadline = (Get-Date).AddSeconds($quitSecs)
    while ((Get-Pets) -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 200 }
    foreach ($p in Get-Pets) {
        Write-Output "Youban did not quit in $quitSecs s; killing pid $($p.ProcessId)"
        Stop-Process -Id $p.ProcessId -Force
    }
}

# 編的時候讓柚伴繼續跑（編一次要一兩分鐘），編好才換。執行中的 exe 不能覆蓋，但可以改名：先把檔名讓出來。
function Update-DevPet {
    $folder = Split-Path $exe
    $moved = @{}
    foreach ($path in @(Get-DevPets).ExecutablePath | Sort-Object -Unique) {
        if ((Split-Path $path) -ne $folder -or $path.EndsWith($asideSuffix)) { continue }
        $aside = $path -replace '\.exe$', $asideSuffix
        Move-Item -LiteralPath $path $aside -Force
        $moved[$path] = $aside
    }
    try {
        Invoke-Build
    } catch {
        # 沒編成：檔名還回去，舊的照樣開得起來。
        foreach ($path in $moved.Keys) {
            if (-not (Test-Path -LiteralPath $path)) { Move-Item -LiteralPath $moved[$path] $path }
        }
        throw
    }
    Stop-DevPet
    Get-ChildItem $folder -Filter "*$asideSuffix" | Remove-Item -Force
}

function Invoke-Build {
    # cargo 把進度寫在 stderr，Windows PowerShell 遇到 Stop 會把它當成錯誤。
    $ErrorActionPreference = 'Continue'
    Push-Location $root
    try {
        if ($Release) { cargo build --release } else { cargo build }
        if ($LASTEXITCODE) { throw "cargo build failed ($LASTEXITCODE)" }
    } finally {
        Pop-Location
    }
}

# 這支腳本自己的環境變數照使用者桌面那份重建（之後開的柚伴繼承它）：登錄裡的系統、使用者變數，
# 登入時給的那幾個（Volatile Environment），加上 Windows 自己設、登錄裡沒有的。呼叫端多加的一律拿掉。
function Reset-DesktopEnvironment {
    $machine = [Environment]::GetEnvironmentVariables('Machine')
    $user = [Environment]::GetEnvironmentVariables('User')
    $volatile = @{}
    $key = Get-Item 'HKCU:\Volatile Environment'
    foreach ($k in @($key) + @(Get-ChildItem $key.PSPath)) {
        foreach ($name in $k.GetValueNames()) { $volatile[$name] = $k.GetValue($name) }
    }
    $want = @{}
    $fromWindows = 'ALLUSERSPROFILE', 'CommonProgramFiles', 'CommonProgramFiles(x86)', 'CommonProgramW6432',
        'COMPUTERNAME', 'ProgramData', 'ProgramFiles', 'ProgramFiles(x86)', 'ProgramW6432', 'PUBLIC',
        'SystemDrive', 'SystemRoot', 'USERDOMAIN_ROAMINGPROFILE'
    foreach ($name in $fromWindows) {
        $v = [Environment]::GetEnvironmentVariable($name, 'Process')
        if ($v) { $want[$name] = $v }
    }
    # 同名的：使用者的蓋過系統的；Path 例外，是系統的接使用者的。
    foreach ($source in $machine, $volatile, $user) {
        foreach ($name in $source.Keys) { $want[$name] = $source[$name] }
    }
    $want['Path'] = (@($machine['Path'], $user['Path']) | Where-Object { $_ }) -join ';'
    foreach ($name in @([Environment]::GetEnvironmentVariables('Process').Keys)) {
        if (-not $want.ContainsKey($name)) { [Environment]::SetEnvironmentVariable($name, $null, 'Process') }
    }
    foreach ($name in $want.Keys) { [Environment]::SetEnvironmentVariable($name, $want[$name], 'Process') }
}

function Get-Status {
    # 沒在跑時它會寫 stderr，Windows PowerShell 遇到 Stop 會當成錯誤（加了 2>$null 也一樣）。
    $ErrorActionPreference = 'Continue'
    $json = & $exe --status 2>$null | Out-String
    if ($LASTEXITCODE) { return $null }
    $json.Trim()
}

function Start-Pet {
    if (-not (Test-Path $exe)) { throw "Not built yet: $exe" }
    if ($Isolated) {
        if ($Fresh -and (Test-Path $testHome)) { Remove-Item -Recurse -Force $testHome }
        Reset-DesktopEnvironment
        [Environment]::SetEnvironmentVariable($homeVar, $testHome, 'Process')
        [Environment]::SetEnvironmentVariable($presentVar, '1', 'Process')
        Start-Process $exe
    } else {
        if ($Fresh) { throw '-Fresh only goes with -Isolated (it never wipes the real data).' }
        & explorer.exe $exe
    }
    $deadline = (Get-Date).AddSeconds($readySecs)
    while ((Get-Date) -lt $deadline) {
        $status = Get-Status
        if ($status) { return $status }
        Start-Sleep -Milliseconds 300
    }
    throw "Youban did not answer within $readySecs s; see its petcore.log."
}

function Get-LogPath {
    $status = Get-Status
    $dir = if ($status) { ($status | ConvertFrom-Json).dataDir }
           elseif ($Isolated) { Join-Path $testHome 'LOCALAPPDATA\youban-desktop-pet' }
           else { Join-Path $env:LOCALAPPDATA 'youban-desktop-pet' }
    Join-Path $dir 'logs\petcore.log'
}

# 柚伴開著 log 在寫，要讓它繼續寫（ReadWrite 共用）才打得開。
function Read-Log($path) {
    $stream = [IO.FileStream]::new($path, 'Open', 'Read', 'ReadWrite, Delete')
    $reader = [IO.StreamReader]::new($stream, [Text.Encoding]::UTF8)
    try { $reader.ReadToEnd() -split "`r?`n" | Where-Object { $_ } } finally { $reader.Dispose() }
}

function Write-Ascii($lines) {
    # 非 ASCII 換成 \uXXXX（理由見檔頭）。
    foreach ($line in $lines) {
        Write-Output ([regex]::Replace($line, '[^\x00-\x7F]', { param($m) '\u{0:x4}' -f [int][char]$m.Value }))
    }
}

switch ($Action) {
    'restart' { Update-DevPet; Start-Pet }
    'start' { Start-Pet }
    'stop' { Stop-DevPet }
    'status' {
        $status = Get-Status
        if (-not $status) { Write-Output 'Youban is not running'; exit 1 }
        $status
    }
    'log' { Write-Ascii (Read-Log (Get-LogPath) | Select-Object -Last $Tail) }
    'wait-log' {
        if (-not $Text) { throw 'usage: dev.ps1 wait-log <text> [-Timeout secs]' }
        $path = Get-LogPath
        $since = (Get-Date).AddSeconds(-$logBackSecs).ToString('yyyy-MM-dd HH:mm:ss.fff')
        $deadline = (Get-Date).AddSeconds($Timeout)
        do {
            $hit = Read-Log $path | Where-Object {
                $_.Length -gt $logStampLength -and $_.Substring(0, $logStampLength) -ge $since -and $_.Contains($Text)
            } | Select-Object -First 1
            if ($hit) { Write-Ascii $hit; exit 0 }
            Start-Sleep -Milliseconds 300
        } while ((Get-Date) -lt $deadline)
        Write-Output "No log line with that text within $Timeout s ($path)"
        exit 1
    }
}
