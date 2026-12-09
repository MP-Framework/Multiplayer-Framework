param(
    [Parameter(Mandatory=$true)][string]$ClientExe,
    [Parameter(Mandatory=$true)][string]$OutputDir,
    [int]$WaitSeconds = 600
)
$ErrorActionPreference = 'Stop'
$clientPath = (Resolve-Path -LiteralPath $ClientExe).Path
$cdbPath = 'C:\Program Files (x86)\Windows Kits\10\Debuggers\x64\cdb.exe'
if (!(Test-Path -LiteralPath $cdbPath -PathType Leaf)) { throw 'Windows SDK cdb.exe is required' }
if ([IO.Path]::GetFileName($clientPath) -ine 'larp.exe') { throw 'Expected the explicitly selected LARP client' }
$outputPath = [IO.Path]::GetFullPath($OutputDir)
New-Item -ItemType Directory -Path $outputPath -Force | Out-Null
$statusPath = Join-Path $outputPath 'status.json'
function Status($state, $details) {
    @{ state=$state; utc=[DateTime]::UtcNow.ToString('o'); details=$details } |
        ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $statusPath -Encoding utf8
}
Status 'waiting-for-client' $clientPath
$deadline = [DateTime]::UtcNow.AddSeconds($WaitSeconds)
while ([DateTime]::UtcNow -lt $deadline) {
    $clients = @(Get-Process -Name larp -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -ieq $clientPath } | Sort-Object StartTime -Descending)
    foreach ($client in $clients) {
        try {
            $image = $client.Modules | Where-Object ModuleName -eq 'larp-image-b99f876b74d4a77f.dll' | Select-Object -First 1
            if (!$image) { continue }
            $targetProcessId = $client.Id
            $imageBase = $image.BaseAddress.ToInt64()
            $casePath = Join-Path $outputPath ('client-'+$targetProcessId+'-'+(Get-Date -Format 'yyyyMMdd-HHmmssfff'))
            New-Item -ItemType Directory -Path $casePath -ErrorAction Stop | Out-Null
            $commandPath = Join-Path $casePath 'capture.dbg'
            $logPath = Join-Path $casePath 'debugger.txt'
            $allocatorAt = '{0:x}' -f ($imageBase + 0x55AA57A)
            $watchdogAt = '{0:x}' -f ($imageBase + 0x2215C35)
            $registryAt = '{0:x}' -f ($imageBase + 0x7612D90)
            $allocator = '.echo SIXM_ALLOCATOR_COOKIE; r; db @rcx-40 L100; dq @rdi L20; ~*k 20; .dump /m allocator.dmp; .detach; q'
            $watchdog = '.echo SIXM_WATCHDOG; r; dq '+$registryAt+' L6; ~*k 20; .dump /m watchdog.dmp; .detach; q'
            $other = '.echo SIXM_OTHER_FATAL; r; ~*k 20; .dump /m other-fatal.dmp; .detach; q'
            @(
                ('sxd -c2 "'+$other+'" av'),
                ('sxd -c2 "'+$other+'" bpe'),
                ('bp '+$allocatorAt+' "'+$allocator+'"'),
                ('bp '+$watchdogAt+' "'+$watchdog+'"'),
                '.echo SIXM_CAPTURE_ARMED',
                'g'
            ) | Set-Content -LiteralPath $commandPath -Encoding ascii
            $arguments = '-p '+$targetProcessId+' -G -y "'+$env:windir+'\System32" -logo "'+$logPath+'" -cf "'+$commandPath+'"'
            $debugger = Start-Process -FilePath $cdbPath -ArgumentList $arguments -WorkingDirectory $casePath -WindowStyle Hidden -PassThru
            Status 'debugger-started' @{ target_pid=$targetProcessId; debugger_pid=$debugger.Id; directory=$casePath; image_base=$imageBase }
            $debugger.WaitForExit()
            $dumps = @(Get-ChildItem -LiteralPath $casePath -Filter '*.dmp' -File | Select-Object -ExpandProperty FullName)
            Status 'finished' @{ target_pid=$targetProcessId; directory=$casePath; dumps=$dumps; exit_code=$debugger.ExitCode }
            exit 0
        } catch {
            if ($client.HasExited) { continue }
            Status 'failed' $_.Exception.Message
            throw
        }
    }
    Start-Sleep -Milliseconds 500
}
Status 'timed-out' 'No matching client image appeared before the deadline.'
